#!/usr/bin/env python3
"""Assemble a new app/src/data/index.json from ref' vision-based section maps.

Inputs:
  work_dir/section_map/<ep>.json   [{section, t_start}, ...]   (from classify_sections.py)
  work_dir/vision_timelines/<ep>/blocks.csv   (topic text, used as evidence)
  app/src/data/index.json          (textbook/TOC/episode metadata to keep)

Every generated segment carries:
  videoStart / videoEnd   from the section map (last one runs to the episode end)
  bookPage / pdfPage      copied from the TOC entry
  confidence              "medium" — model-derived from on-screen topics, not hand-verified
  evidence                the on-screen topic observed at the segment start

    python3 scripts/write_index.py --check-only
    python3 scripts/write_index.py --apply
"""
from __future__ import annotations

import argparse
import csv
import json
import re
import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
INDEX = ROOT / "app/src/data/index.json"
SMAP = ROOT / "work_dir/section_map"
VTL = ROOT / "work_dir/vision_timelines"


OVERRIDES_FILE = ROOT / "scripts/section_overrides.json"  # committed: hand fixes must survive re-runs
OVERRIDES = json.loads(OVERRIDES_FILE.read_text()) if OVERRIDES_FILE.exists() else {}


def load_toc(index: dict) -> dict:
    toc = {}
    for ch in index["chapters"]:
        for s in ch["sections"]:
            toc[s["number"]] = {"title": s["title"], "bookPage": s.get("bookPage"),
                                "pdfPage": s.get("pdfPage")}
    return toc


def topic_at(ep: str, t: float) -> str:
    f = VTL / ep / "blocks.csv"
    if not f.exists():
        return ""
    best, bt = "", None
    for r in csv.DictReader(f.open()):
        ts = float(r["t_start"])
        if ts <= t + 1 and (bt is None or ts > bt):
            best, bt = r["topic"], ts
    return best


def prev_section(toc: dict, section: str) -> str:
    keys = list(toc)
    i = keys.index(section) if section in keys else 0
    return keys[max(0, i - 1)]


def prune_duplicates(index: dict, log: list[str]) -> list[str]:
    """One section should be taught in one, at most two, lectures.

    Auto-mapping produced sections with four entries: review sessions mapped to
    "chapter N.1" plus short recap segments at the start of later lectures. This
    keeps the longest span and (only if lecture-sized, >= 10 min) one more, so
    a genuinely split section survives while recaps disappear.
    """
    by_section: dict[str, list[tuple[dict, dict]]] = {}
    for ep in index["episodes"]:
        for seg in ep["segments"]:
            by_section.setdefault(seg["section"], []).append((ep, seg))
    notes = []
    for section, items in by_section.items():
        if len(items) < 2:
            continue
        items.sort(key=lambda it: it[1]["videoEnd"] - it[1]["videoStart"], reverse=True)
        keep = [items[0]]
        second = items[1]
        if second[1]["videoEnd"] - second[1]["videoStart"] >= 600:
            keep.append(second)
        keep_ids = {id(seg) for _ep, seg in keep}
        dropped = 0
        for ep, seg in items:
            if id(seg) in keep_ids:
                continue
            ep["segments"].remove(seg)
            dropped += 1
        if dropped:
            notes.append(f"§{section}: dropped {dropped} short/duplicate entr"
                         + ("y" if dropped == 1 else "ies") + f", kept {len(keep)}")
    return notes


def build(apply: bool) -> int:
    index = json.loads(INDEX.read_text())
    toc = load_toc(index)
    problems, changed = [], []
    for ep in index["episodes"]:
        ep_id = ep["id"]
        dur = float(ep.get("durationSec") or 0)
        if re.search(r"习题课|复习课", ep.get("title", "")):
            problems.append(f"{ep_id}: review session, listed by episode (kind=review)")
            ep["segments"] = []
            ep["kind"] = "review"
            continue
        ep.pop("kind", None)
        sm = SMAP / f"{ep_id}.json"
        if not sm.exists():
            problems.append(f"{ep_id}: no section map, keeping old segments")
            continue
        segs = json.loads(sm.read_text())
        # hand corrections survive re-classification (see _overrides.json)
        drop = OVERRIDES.get(ep_id, {}).get("drop", [])
        if drop:
            segs = [sg for sg in segs if sg["section"] not in drop]
        if not segs:
            problems.append(f"{ep_id}: empty section map, keeping old segments")
            continue
        new = []
        for i, s in enumerate(segs):
            sec = s["section"]
            if sec not in toc:
                problems.append(f"{ep_id}: unknown section {sec}")
                continue
            start = float(s["t_start"])
            end = float(segs[i + 1]["t_start"]) if i + 1 < len(segs) else dur
            if end <= start:
                problems.append(f"{ep_id}: non-positive span at {sec}")
                continue
            ev = topic_at(ep_id, start) or ""
            new.append({
                "section": sec,
                "videoStart": round(start, 1),
                "videoEnd": round(end, 1),
                "bookPage": toc[sec]["bookPage"],
                "pdfPage": toc[sec]["pdfPage"],
                "summary": (toc[sec]["title"] + (f"：{ev}" if ev else ""))[:80],
                "confidence": "medium",
                "evidence": (ev or "画面主题标识")[:60],
            })
        if not new:
            problems.append(f"{ep_id}: nothing valid, keeping old segments")
            continue
        if new[0]["videoStart"] > 60:
            # 习题课/复习课 start by reviewing earlier chapters; ordinary lectures just
            # start late in their own first section.
            is_review = bool(re.search(r"习题课|复习课", ep.get("title", "")))
            prev = prev_section(toc, new[0]["section"]) if is_review else new[0]["section"]
            new.insert(0, {
                "section": prev,
                "videoStart": 0.0,
                "videoEnd": new[0]["videoStart"],
                "bookPage": toc[prev]["bookPage"],
                "pdfPage": toc[prev]["pdfPage"],
                "summary": (toc[prev]["title"] + "（课前/习题课复习，画面未定位到新节）")[:80],
                "confidence": "low",
                "evidence": "画面主题未与具体节对应，沿用前一节",
            })
        # drop segments shorter than 60 s (model sometimes emits a sliver at the end);
        # merge them into the previous one so coverage stays contiguous
        kept = []
        for seg in new:
            if kept and seg["videoEnd"] - seg["videoStart"] < 60:
                kept[-1]["videoEnd"] = seg["videoEnd"]
                continue
            kept.append(seg)
        new = kept
        if new:
            new[-1]["videoEnd"] = max(new[-1]["videoEnd"], round(dur, 1))

        # merge a low-confidence head segment into the following one of the same section
        merged = []
        for seg in new:
            if merged and merged[-1]["section"] == seg["section"]:
                merged[-1]["videoEnd"] = seg["videoEnd"]
                if seg["confidence"] == "medium":
                    merged[-1]["confidence"] = "medium"
                    merged[-1]["summary"] = seg["summary"]
                continue
            merged.append(seg)
        new = merged
        old_n = len(ep.get("segments", []))
        ep["segments"] = new
        changed.append(f"{ep_id}: {old_n} -> {len(new)} segments")

    changed.extend(prune_duplicates(index, changed))
    print("\n".join(changed) or "(no episodes changed)")
    if problems:
        print("\nproblems:")
        for p in problems:
            print("  -", p)

    if apply:
        shutil.copy2(INDEX, INDEX.with_suffix(".json.bak"))
        INDEX.write_text(json.dumps(index, ensure_ascii=False, indent=2) + "\n")
        print(f"\nwrote {INDEX} (backup: {INDEX.name}.bak)")
    else:
        print("\n(check only; pass --apply to write)")
    return 0


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--apply", action="store_true")
    args = ap.parse_args()
    raise SystemExit(build(args.apply))
