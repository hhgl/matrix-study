#!/usr/bin/env python3
"""Build an episode timeline with a vision LLM (no local OCR).

Why this exists: local OCR (rapidocr) took ~45 s/episode of pure inference plus
long stalls on this machine, and its text was too noisy to map to sections. A
vision model reads the slide pane directly and returns a *topic* per frame.

Flow:
  1. keyframe grid (5 s) of the slide pane, downscaled -> cheap pixel diff
  2. one full-res pane crop per detected change (page flip / new topic)
  3. one JSON answer per crop from a vision model, with provider fallback
  4. timeline.csv (t, page, topic, heading) + blocks.csv (merged by topic)

Providers are read from ccSwitch (~/.cc-switch/cc-switch.db) and
~/.claude/settings.json; failures rotate to the next one, like the app does.

    python3 scripts/vision_timeline.py --ep p03
    python3 scripts/vision_timeline.py --ep p03 --from-frames work_dir/timelines/p03/slides
"""
from __future__ import annotations

import argparse
import base64
import csv
import hashlib
import json
import os
import re
import sqlite3
import sys
import time
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor, as_completed
from io import BytesIO
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MEDIA = Path("/Users/hangl/Videos/MatrixTheory-Bilibili")
OUT_ROOT = ROOT / "work_dir/vision_timelines"

# slide pane inside a 2160x1080 frame (validated on p01/p02/p03/p08)
PANE = (250, 100, 800, 840)          # x, y, w, h — includes the page-field toolbar row

PROMPT = (
    "这是「工程矩阵理论」课堂录屏的一帧：左侧是 Acrobat 打开的课件 PDF，右侧是 OneNote 手写板书。"
    "请只输出一行 JSON，不要解释：\n"
    '{"page":"只看 Acrobat 工具栏上的页码框（形如 57/214 或 57 (57 / 214)），看不清就空字符串",'
    '"topic":"这一页正文在讲什么，用课件正文里的原话，12 字以内；'
    '忽略画面顶部那种并列的标签栏/导航条（如「线性空间 基和维数 子空间 子空间的交与和」），它不是主题",'
    '"heading":"正文里最显眼的标题，如 Definition 基、Theorem 维数定理，没有就空字符串"}'
)

MAX_TOKENS = 400
# This model family does chain-of-thought by default; for a 3-field JSON answer that
# burns 800-1600 output tokens (10 s/frame). Disabled -> ~1 s/frame at 21 tokens.
THINKING_OFF = {"type": "disabled"}
_PREF_ORDER = ["DeepSeek", "volark-coding", "MiniMax", "Zhipu"]


def _env_from_settings() -> dict:
    p = Path.home() / ".claude/settings.json"
    try:
        return json.loads(p.read_text()).get("env", {})
    except Exception:
        return {}


def load_providers() -> list[dict]:
    """Vision-capable providers, best first. Model ids have Claude Code's [1M] suffix stripped."""
    seen, out = set(), []

    def add(name, base, tok, model):
        model = re.sub(r"\[[^\]]*\]$", "", (model or "").strip())
        if not (base and tok and model):
            return
        key = (base, model)
        if key in seen:
            return
        seen.add(key)
        out.append({"name": name, "base": base.rstrip("/"), "token": tok, "model": model})

    env = _env_from_settings()
    # NOTE: the ccSwitch-active provider goes through the same preference sort below.
    # It used to be forced first, which is wrong: MiniMax accepts text fast but hangs
    # on image requests, so every frame burned its timeout.
    add("ccSwitch-active", env.get("ANTHROPIC_BASE_URL", ""),
        env.get("ANTHROPIC_AUTH_TOKEN", ""), env.get("ANTHROPIC_MODEL", ""))

    db = Path.home() / ".cc-switch/cc-switch.db"
    rows = []
    if db.exists():
        con = sqlite3.connect(db)
        cols = [c[1] for c in con.execute("PRAGMA table_info(providers)")]
        for r in con.execute("select * from providers"):
            d = dict(zip(cols, r))
            try:
                j = json.loads(d.get("settings_config") or "{}")
            except Exception:
                continue
            e = j.get("env", {})
            if e.get("ANTHROPIC_BASE_URL") and e.get("ANTHROPIC_AUTH_TOKEN"):
                rows.append((d.get("name", ""), e["ANTHROPIC_BASE_URL"],
                             e["ANTHROPIC_AUTH_TOKEN"], e.get("ANTHROPIC_MODEL", "")))
    rank = {n: i for i, n in enumerate(_PREF_ORDER)}
    rows = [r for r in rows if "Ollama" not in r[0]]      # local model, no usable vision
    for name, base, tok, model in rows:
        add(name, base, tok, model)
    out.sort(key=lambda p: rank.get(p["name"], 98 if p["name"] != "ccSwitch-active" else 99))
    return out


def request_vision(providers: list[dict], prompt: str, jpeg: bytes, timeout: int = 25) -> str:
    """Try providers in order; return the text answer. Raises only if all fail."""
    b64 = base64.b64encode(jpeg).decode()
    payload = {
        "model": None,
        "max_tokens": MAX_TOKENS,
        "thinking": THINKING_OFF,
        "messages": [{"role": "user", "content": [
            {"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": b64}},
            {"type": "text", "text": prompt},
        ]}],
    }
    errs = []
    for p in providers:
        body = dict(payload, model=p["model"])
        headers = {"content-type": "application/json", "x-api-key": p["token"],
                   "anthropic-version": "2023-06-01", "authorization": "Bearer " + p["token"]}
        for attempt in range(1):
            try:
                req = urllib.request.Request(p["base"] + "/v1/messages",
                                             data=json.dumps(body).encode(), headers=headers,
                                             method="POST")
                r = json.load(urllib.request.urlopen(req, timeout=timeout))
                txt = "".join(b.get("text", "") for b in r.get("content", []))
                if txt.strip():
                    return txt
            except Exception as e:      # network flake, 400 on unsupported model, ...
                errs.append(f"{p['name']}:{type(e).__name__}")
                time.sleep(0.5)
    raise RuntimeError("all providers failed: " + ", ".join(errs[-6:]))


def parse_json(text: str) -> dict:
    m = re.search(r"\{.*\}", text, re.S)
    if not m:
        return {}
    try:
        d = json.loads(m.group(0))
        return {k: str(d.get(k, "") or "").strip() for k in ("page", "topic", "heading")}
    except Exception:
        return {}


def encode(frame_path: Path, pane=PANE) -> bytes:
    from PIL import Image
    im = Image.open(frame_path).convert("RGB")
    x, y, w, h = pane
    im = im.crop((x, y, x + w, y + h))
    im.thumbnail((1100, 1100))
    buf = BytesIO()
    im.save(buf, "JPEG", quality=85)
    return buf.getvalue()


def build_from_frames(frames_dir: Path, out: Path, workers: int, providers: list[dict],
                      force: bool = False) -> dict:
    rows = list(csv.DictReader((frames_dir / "frames.csv").open()))
    cache = out / "vision"
    cache.mkdir(parents=True, exist_ok=True)

    def work(row):
        key = hashlib.md5((str(frames_dir / row["file"]) + str(PANE)).encode()).hexdigest()[:16]
        cf = cache / f"{key}.json"
        if cf.exists() and not force:
            return row, json.loads(cf.read_text())
        try:
            ans = request_vision(providers, PROMPT, encode(frames_dir / row["file"]))
            data = parse_json(ans)
            cf.write_text(json.dumps(data, ensure_ascii=False))
            return row, data
        except Exception as e:
            cf.write_text(json.dumps({"error": str(e)[:120]}, ensure_ascii=False))
            return row, {"page": "", "topic": "", "heading": "", "error": str(e)[:80]}

    results = []
    with ThreadPoolExecutor(max_workers=workers) as ex:
        futs = [ex.submit(work, r) for r in rows]
        for f in as_completed(futs):
            results.append(f.result())
    results.sort(key=lambda x: float(x[0]["t_sec"]))

    timeline = []
    for row, d in results:
        timeline.append({"t_start": row["t_sec"], "t_end": row["t_sec"],
                         "slide_page": d.get("page", ""), "topic": d.get("topic", ""),
                         "heading": d.get("heading", ""), "error": d.get("error", "")})
    # a block runs until the next different topic
    for i in range(len(timeline) - 1):
        timeline[i]["t_end"] = timeline[i + 1]["t_start"]

    with (out / "timeline.csv").open("w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=["t_start", "t_end", "slide_page", "topic", "heading", "error"])
        w.writeheader(); w.writerows(timeline)

    blocks = []
    for r in timeline:
        if not r["topic"]:
            continue
        if blocks and blocks[-1]["topic"] == r["topic"]:
            blocks[-1]["t_end"] = r["t_end"]
        else:
            blocks.append({"t_start": r["t_start"], "t_end": r["t_end"],
                           "slide_page": r["slide_page"], "topic": r["topic"],
                           "heading": r["heading"]})
    with (out / "blocks.csv").open("w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=["t_start", "t_end", "slide_page", "topic", "heading"])
        w.writeheader(); w.writerows(blocks)

    ok = sum(1 for r in timeline if r["topic"])
    return {"frames": len(timeline), "with_topic": ok, "blocks": len(blocks)}


def auto_select(video: Path, work: Path, min_gap: float = 12.0, max_events: int = 130,
                diff_thresh: float = 5.0) -> Path:
    """Pick the frames worth asking about: keyframe grid -> pane diff -> change points.

    Sending all ~1900 keyframes would cost ~30 min/episode; slide/topic changes are
    what matter, and they are exactly the frames where the pane content jumps.
    """
    import subprocess
    import numpy as np
    from PIL import Image

    tiny = work / "tiny"
    subprocess.run([sys.executable, str(ROOT / "scripts/extract_frames.py"), "--video", str(video),
                    "--out", str(tiny), "--mode", "key",
                    "--crop", f"{PANE[2]}x{PANE[3]}+{PANE[0]}+{PANE[1]}",
                    "--width", "380", "--quality", "6"], check=True)
    rows = list(csv.DictReader((tiny / "frames.csv").open()))
    times = [float(r["t_sec"]) for r in rows]
    prev, events, last = None, [], -1e9
    for i, r in enumerate(rows):
        a = np.asarray(Image.open(tiny / r["file"]).convert("L"), dtype=np.int16)
        if prev is not None:
            d = float(np.abs(a - prev).mean())
            if d > diff_thresh and times[i] - last >= min_gap:
                events.append(times[i]); last = times[i]
        prev = a
    if len(events) > max_events:                       # keep the strongest, then sort
        events = sorted(events)[:: max(1, len(events) // max_events)][:max_events]
    events = [round(t, 1) for t in events]
    full = work / "frames"
    subprocess.run([sys.executable, str(ROOT / "scripts/extract_frames.py"), "--video", str(video),
                    "--out", str(full), "--mode", "at", "--at", ",".join(map(str, events)),
                    "--crop", f"{PANE[2]}x{PANE[3]}+{PANE[0]}+{PANE[1]}",
                    "--quality", "4"], check=True)
    return full


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--ep", required=True)
    ap.add_argument("--from-frames", type=Path, default=None)
    ap.add_argument("--workers", type=int, default=6)
    ap.add_argument("--force", action="store_true")
    ap.add_argument("--min-gap", type=float, default=12.0, help="min seconds between picked frames")
    ap.add_argument("--diff", type=float, default=5.0, help="pane diff threshold for picking a frame")
    ap.add_argument("--max-events", type=int, default=130)
    args = ap.parse_args()

    providers = load_providers()
    if not providers:
        print("[error] no provider with a token found", file=sys.stderr)
        return 2
    print("providers:", ", ".join(f"{p['name']}/{p['model']}" for p in providers[:4]))

    out = OUT_ROOT / args.ep
    out.mkdir(parents=True, exist_ok=True)

    frames_dir = args.from_frames
    if frames_dir is None:
        ep_video = next((v for v in MEDIA.glob("*.mp4") if re.search(rf"\b{args.ep}\b", v.name)), None)
        if ep_video is None:
            print(f"[error] video for {args.ep} not found", file=sys.stderr)
            return 2
        frames_dir = auto_select(ep_video, out, args.min_gap, args.max_events, args.diff)

    stats = build_from_frames(frames_dir, out, args.workers, providers, args.force)
    print(json.dumps({"ep": args.ep, **stats}, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
