#!/usr/bin/env python3
"""Ask a vision model's *text* sibling to map an episode's topic blocks onto TOC sections.

Input : work_dir/vision_timelines/<ep>/blocks.csv  (t_start, t_end, slide_page, topic, heading)
        app/src/data/index.json                    (TOC)
Output: work_dir/section_map/<ep>.json             ({section: [[t_start, t_end], ...]})

Why an LLM instead of keyword matching: the block topics are short model-written
phrases ("维数", "判断向量组是否线性相关"), and keyword scoring on them produced
absurd results (§4.1/§5.3 for chapter-0 content). With the whole TOC plus the
ordered topic sequence in one prompt, the model can reason about order and
context, which is exactly the judgment a human reviewer would apply.
"""
from __future__ import annotations

import argparse
import csv
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))

from vision_timeline import load_providers  # noqa: E402

VDIR = ROOT / "work_dir/vision_timelines"
INDEX = ROOT / "app/src/data/index.json"
OUT = ROOT / "work_dir/section_map"


def toc_text() -> str:
    d = json.loads(INDEX.read_text())
    lines = []
    for ch in d["chapters"]:
        for s in ch["sections"]:
            lines.append(f"{s['number']} {s['title']}")
    return "\n".join(lines)


def allowed_chapters(ep: str) -> set[str]:
    """Chapters an episode covers, taken from its filename (第N章...).

    习题课/复习课 carry no chapter and are left unconstrained.
    """
    vid = next((v for v in (ROOT.parent if False else ROOT).glob("nope")), None)  # keep signature
    name = ""
    for v in Path("/Users/hangl/Videos/MatrixTheory-Bilibili").glob("*.mp4"):
        if re.search(rf"\b{ep}\b", v.name):
            name = v.name
            break
    chs = set(re.findall(r"第([0-6])章", name))
    # 习题课/复习课 review earlier chapters too, so the filename's chapter is not a bound
    if re.search(r"习题课|复习课", name):
        return set()
    return chs


def episode_title(ep: str) -> str:
    try:
        d = json.loads(INDEX.read_text())
        for e in d["episodes"]:
            if e["id"] == ep:
                return e.get("title", "")
    except Exception:
        pass
    return ""


def is_review(ep: str) -> bool:
    return bool(re.search(r"习题课|复习课", episode_title(ep)))


def scoped_toc(toc: str, chs: set[str]) -> str:
    if not chs:
        return toc
    lines = [ln for ln in toc.splitlines() if ln.split(".")[0] in chs]
    return "\n".join(lines) or toc


def build_prompt(ep: str, rows: list[dict], toc: str) -> str:
    seq = "\n".join(
        f"{float(r['t_start']):.0f}s | {r['topic']}" + (f" | {r['heading']}" if r.get("heading") else "")
        for r in rows
    )
    chs = allowed_chapters(ep)
    scope = (f"本集只涉及第 {', '.join(sorted(chs))} 章，节号必须落在这些章内。\n" if chs else "")
    review = is_review(ep)
    toc_body = scoped_toc(toc, chs)
    mode = (
        "本集是**习题课/复习课**，内容跨越多个章节。请按「章」给边界：每章复习对应节号用该章第一节"
        "（第3章 → 3.1），不要试图精确到节。\n"
        if review else ""
    )
    detail = (
        "5. 复习课里相邻章节可能只隔几分钟，也要给出边界；\n"
        if review else
        "5. 只要画面主题明显换了一个节，就输出边界，宁可边界多一些；列表里出现的主题都要被某一段覆盖；\n"
    )
    return (
        "你在整理一门课的视频索引。下面是教材目录（节号 + 节标题），"
        "以及从课堂录屏里自动抽取的「时间点 → 画面主题」序列。\n\n"
        f"教材目录：\n{toc_body}\n\n"
        f"本集（{ep}）的主题序列：\n{seq}\n\n"
        + mode +
        "请判断这些主题分别对应目录里的哪一节，并给出每节的起始时间。要求：\n"
        + scope
        + "1. 只能使用目录里出现过的节号；\n"
        "2. 按时间升序，同一个节最多输出一次（若中间跳回，取第一次出现的位置，并把跳回的部分合并到前一节）；\n"
        "3. 只输出节切换点，第一项从序列的第一行开始；\n"
        "4. 主题与目录没有明显对应时，延续上一节，不要硬塞；\n"
        "4b. 集开头如果只是快速回顾上一集的内容（通常不足 10 分钟），不要为它单独标节，"
        "把这段并入本集第一次标出的节；\n"
        "4c. 例外：如果某一节在上集结尾出现、本集开头接着讲（跨集续讲），可以在本集开头再标一次该节；\n"
        + detail
        + '6. 只输出一行 JSON 数组，形如 [{"section":"1.1","t_start":247},{"section":"1.2","t_start":1453}]'
    )


def parse_sections(text: str) -> list[dict]:
    m = re.search(r"\[.*\]", text, re.S)
    if not m:
        return []
    try:
        arr = json.loads(m.group(0))
    except Exception:
        return []
    out = []
    for item in arr:
        if not isinstance(item, dict):
            continue
        sec = str(item.get("section", "")).strip()
        try:
            t = float(item.get("t_start"))
        except Exception:
            continue
        if re.fullmatch(r"\d+\.\d+", sec):
            out.append({"section": sec, "t_start": t})
    return out


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--episodes", default="")
    ap.add_argument("--dry-run", action="store_true")
    args = ap.parse_args()

    toc = toc_text()
    valid = {line.split()[0] for line in toc.splitlines()}
    order = {line.split()[0]: i for i, line in enumerate(toc.splitlines())}
    OUT.mkdir(parents=True, exist_ok=True)
    providers = load_providers()

    eps = sorted(d.name for d in VDIR.glob("p*") if (d / "blocks.csv").exists())
    if args.episodes:
        want = {e.strip() for e in args.episodes.split(",")}
        eps = [e for e in eps if e in want]

    for ep in eps:
        rows = list(csv.DictReader((VDIR / ep / "blocks.csv").open()))
        if not rows:
            continue
        prompt = build_prompt(ep, rows, toc)
        try:
            ans = _ask_text(providers, prompt)
        except Exception as e:
            print(f"{ep}: FAILED {e}", file=sys.stderr)
            continue
        segs = parse_sections(ans)
        segs = [s for s in segs if s["section"] in valid]
        segs.sort(key=lambda s: s["t_start"])
        # monotone in course order: drop backwards jumps (model sometimes ping-pongs)
        chs = allowed_chapters(ep)
        if is_review(ep):
            # a review session cannot be pinned to a section; keep it at chapter granularity
            for sg in segs:
                sg["section"] = sg["section"].split(".")[0] + ".1"
        clean, last_rank, seen = [], -1, set()
        for s in segs:
            if chs and s["section"].split(".")[0] not in chs:
                continue
            if s["section"] in seen:
                continue
            r = order[s["section"]]
            if r >= last_rank:
                clean.append(s)
                seen.add(s["section"])
                last_rank = r
        (OUT / f"{ep}.json").write_text(json.dumps(clean, ensure_ascii=False, indent=2))
        if args.dry_run:
            print(f"\n{ep}: {len(clean)} segments")
            for s in clean:
                print(f"  §{s['section']:<4} {s['t_start']:7.0f}s")
        else:
            print(f"{ep}: {len(clean)} segments -> {OUT / (ep + '.json')}")
    return 0


def _ask_text(providers: list[dict], prompt: str) -> str:
    """Text-only completion (the image slot is left empty) using the same providers."""
    import urllib.request

    payload = {
        "model": None,
        "max_tokens": 2000,
        "thinking": {"type": "disabled"},
        "messages": [{"role": "user", "content": prompt}],
    }
    errs = []
    for p in providers:
        body = dict(payload, model=p["model"])
        headers = {"content-type": "application/json", "x-api-key": p["token"],
                   "anthropic-version": "2023-06-01", "authorization": "Bearer " + p["token"]}
        try:
            req = urllib.request.Request(p["base"] + "/v1/messages",
                                         data=json.dumps(body).encode(), headers=headers,
                                         method="POST")
            r = json.load(urllib.request.urlopen(req, timeout=120))
            txt = "".join(b.get("text", "") for b in r.get("content", []))
            if txt.strip():
                return txt
        except Exception as e:
            errs.append(f"{p['name']}:{type(e).__name__}")
    raise RuntimeError("all providers failed: " + ", ".join(errs[-4:]))


if __name__ == "__main__":
    raise SystemExit(main())
