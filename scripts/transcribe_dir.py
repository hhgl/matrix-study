#!/usr/bin/env python3
"""Transcribe the videos of one course directory into transcripts/pNN_result.json.

Used by the app for courses whose videos ship no subtitles at all (for example
NYCU OCW): `mlx-whisper` runs locally on Apple silicon, one episode at a time.

Prints one JSON object per line so the caller can follow along:
    {"skip": "p01"}                  already transcribed
    {"done": "p01", "segments": 812}
    {"error": "p02", "detail": "…"}
"""
import argparse
import json
import os
import sys
from pathlib import Path

VIDEO_SUFFIXES = {".mp4", ".mkv", ".mov", ".webm", ".m4v"}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("directory")
    parser.add_argument("--model", default="mlx-community/whisper-large-v3-turbo")
    parser.add_argument("--language", default="")
    parser.add_argument("--only", default="", help="comma separated pNN prefixes")
    args = parser.parse_args()

    os.environ.setdefault("HF_ENDPOINT", "https://hf-mirror.com")
    try:
        import mlx_whisper
    except ImportError as error:  # pragma: no cover - environment problem
        print(json.dumps({"error": "import", "detail": str(error)}), flush=True)
        return 2

    root = Path(args.directory).expanduser()
    if not root.is_dir():
        print(json.dumps({"error": "directory", "detail": str(root)}), flush=True)
        return 2
    out_dir = root / "transcripts"
    out_dir.mkdir(parents=True, exist_ok=True)
    only = {part.strip() for part in args.only.split(",") if part.strip()}
    language = args.language or None

    videos = sorted(
        path for path in root.iterdir() if path.is_file() and path.suffix.lower() in VIDEO_SUFFIXES
    )
    for video in videos:
        prefix = video.name.split(" - ")[0].strip()
        if not prefix.startswith("p"):
            continue
        if only and prefix not in only:
            continue
        target = out_dir / f"{prefix}_result.json"
        if target.exists() and target.stat().st_size > 0:
            print(json.dumps({"skip": prefix}), flush=True)
            continue
        try:
            result = mlx_whisper.transcribe(
                str(video), path_or_hf_repo=args.model, language=language
            )
        except Exception as error:  # noqa: BLE001 - report and keep going
            print(json.dumps({"error": prefix, "detail": str(error)}), flush=True)
            continue
        segments = [
            {
                "start": float(segment.get("start", 0.0)),
                "end": float(segment.get("end", 0.0)),
                "text": str(segment.get("text", "")).strip(),
            }
            for segment in result.get("segments", [])
        ]
        segments = [segment for segment in segments if segment["text"]]
        target.write_text(
            json.dumps({"segments": segments}, ensure_ascii=False, indent=1), encoding="utf-8"
        )
        print(json.dumps({"done": prefix, "segments": len(segments)}), flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
