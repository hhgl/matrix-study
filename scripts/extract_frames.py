#!/usr/bin/env python3
"""Frame extraction for the MatrixTheory lecture videos.

Three modes, all writing a manifest CSV so downstream tools never have to
guess a frame's timestamp:

  key   --keyframe only (ffmpeg -skip_frame nokey). ~5s grid on these files,
          20x faster than full decode. Best for coarse page/scene tracking.
  every --fixed interval via `fps=1/N`. Full decode, exact grid.
  at    --explicit timestamps, one ffmpeg seek per stamp. Use for spot checks.

Optional `--crop WxH+X+Y` (source pixels) and `--width N` (scale after crop)
keep the output tiny when you only care about a UI strip or a slide region.

Timestamps come from ffprobe (key/every: pts_time list in output order) so the
manifest is exact even when filters drop frames.

Usage:
  python3 scripts/extract_frames.py --video "…p01….mp4" --out work_dir/frames_p01 --mode key \
      --crop 150x35+520+115 --width 600
  python3 scripts/extract_frames.py --video "…p01….mp4" --out work_dir/slides_p01 --mode every \
      --interval 60 --width 1280
  python3 scripts/extract_frames.py --video "…p01….mp4" --out work_dir/spot --mode at \
      --at 300,1800,5400
"""
from __future__ import annotations

import argparse
import csv
import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

FFMPEG = shutil.which("ffmpeg") or "ffmpeg"
FFPROBE = shutil.which("ffprobe") or "ffprobe"


def run(cmd: list[str], **kw) -> subprocess.CompletedProcess:
    return subprocess.run(cmd, capture_output=True, text=True, **kw)


PTS_RE = re.compile(rb"pts_time:([0-9]+(?:\.[0-9]+)?)")


def parse_showinfo_times(stderr: bytes) -> list[float]:
    """Timestamps of the frames ffmpeg actually wrote, in output order.

    `showinfo` prints one `pts_time:` per emitted frame; nothing else in the
    info-level log contains that token. This is the only way to stay aligned
    when filters (select/fps) drop or synthesize frames.
    """
    return [float(m.group(1)) for m in PTS_RE.finditer(stderr)]


def build_filter(args: argparse.Namespace, mode: str) -> str:
    parts = []
    if args.crop:
        x, y, w, h = args.crop
        parts.append(f"crop={w}:{h}:{x}:{y}")
    if args.width:
        parts.append(f"scale={args.width}:-2")
    if mode == "every":
        parts.append(f"fps=1/{args.interval}")
    if mode == "scene":
        parts.append(f"select='gt(scene,{args.scene})'")
    return ",".join(parts) if parts else "null"


def extract_pass(args: argparse.Namespace, mode: str) -> tuple[int, list[float]]:
    """One ffmpeg pass. Returns (frame_count, timestamps)."""
    out_dir = args.out / "frames"
    out_dir.mkdir(parents=True, exist_ok=True)
    ext = "png" if args.png else "jpg"
    pattern = str(out_dir / f"f_%05d.{ext}")
    vf = build_filter(args, mode)
    chain = (vf + ",") if vf != "null" else ""
    chain += "showinfo"

    cmd = [FFMPEG, "-v", "info", "-hide_banner"]
    if args.start:
        cmd += ["-ss", str(args.start)]
    if args.duration:
        cmd += ["-t", str(args.duration)]
    if mode == "key":
        cmd += ["-skip_frame", "nokey"]
    cmd += ["-i", str(args.video), "-vf", chain]
    if not args.png:
        cmd += ["-q:v", str(args.quality), "-pix_fmt", "yuvj420p"]
    cmd += ["-fps_mode", "vfr", "-y", pattern]
    p = subprocess.run(cmd, capture_output=True)
    if p.returncode != 0:
        raise SystemExit(f"ffmpeg failed: {p.stderr.decode('utf-8', 'replace').strip()[-600:]}")

    n = len(list(out_dir.glob(f"f_*.{ext}")))
    # -ss before -i rebases output pts to 0: add the offset back so times are
    # absolute positions in the source video.
    times = [round(t + args.start, 3) for t in parse_showinfo_times(p.stderr)]
    if len(times) != n:
        print(f"[warn] {n} files but {len(times)} timestamps; truncating manifest",
              file=sys.stderr)
    return n, times[:n]


def extract_at(args: argparse.Namespace) -> tuple[int, list[float]]:
    """Explicit timestamps: one fast seek per stamp (accurate enough at 15fps)."""
    out_dir = args.out / "frames"
    out_dir.mkdir(parents=True, exist_ok=True)
    ext = "png" if args.png else "jpg"
    times = []
    for i, t in enumerate(args.at, start=1):
        target = out_dir / f"f_{i:05d}.{ext}"
        vf = build_filter(args, "none")
        cmd = [FFMPEG, "-v", "error", "-ss", f"{t}", "-i", str(args.video)]
        if vf != "null":
            cmd += ["-vf", vf]
        if not args.png:
            cmd += ["-q:v", str(args.quality), "-pix_fmt", "yuvj420p"]
        cmd += ["-frames:v", "1", "-y", str(target)]
        p = run(cmd)
        if p.returncode != 0 or not target.exists():
            print(f"[warn] t={t}: {p.stderr.strip()[:200]}", file=sys.stderr)
            continue
        times.append(t)
    return len(times), times


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--video", required=True, type=Path)
    ap.add_argument("--out", required=True, type=Path)
    ap.add_argument("--mode", choices=["key", "every", "at", "scene"], default="key")
    ap.add_argument("--interval", type=float, default=60.0, help="seconds between frames (mode=every)")
    ap.add_argument("--at", type=str, default="", help="comma separated seconds (mode=at)")
    ap.add_argument("--scene", type=float, default=0.25, help="scene score threshold (mode=scene)")
    ap.add_argument("--crop", type=str, default="", help="WxH+X+Y in source pixels")
    ap.add_argument("--width", type=int, default=0, help="scale output to this width (0=keep)")
    ap.add_argument("--quality", type=int, default=3, help="jpg quality 2..31 (lower=better)")
    ap.add_argument("--png", action="store_true", help="write png instead of jpg")
    ap.add_argument("--start", type=float, default=0.0)
    ap.add_argument("--duration", type=float, default=0.0)
    args = ap.parse_args()

    if not args.video.exists():
        raise SystemExit(f"video not found: {args.video}")
    args.out.mkdir(parents=True, exist_ok=True)

    if args.crop:
        # documented form is WxH+X+Y
        w, h, x, y = (int(v) for v in args.crop.replace("x", " ").replace("+", " ").split())
        args.crop = (x, y, w, h)
    else:
        args.crop = None
    if args.mode == "at":
        args.at = [float(v) for v in args.at.split(",") if v.strip()]
        n, times = extract_at(args)
    else:
        n, times = extract_pass(args, args.mode)

    manifest = args.out / "frames.csv"
    ext = "png" if args.png else "jpg"
    with manifest.open("w", newline="") as f:
        w = csv.writer(f)
        w.writerow(["idx", "t_sec", "file"])
        for i, t in enumerate(times, start=1):
            w.writerow([i, t, f"frames/f_{i:05d}.{ext}"])
    meta = {
        "video": str(args.video), "mode": args.mode, "frames": n,
        "crop": args.crop, "width": args.width, "interval": args.interval,
        "start": args.start, "duration": args.duration,
    }
    (args.out / "manifest.json").write_text(json.dumps(meta, ensure_ascii=False, indent=2))
    print(f"{n} frames -> {args.out}  (manifest: {manifest})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
