#!/usr/bin/env python3
"""
Batch transcription using MLX Whisper (Apple GPU acceleration)
Processes all mp4 files in the given directory
"""
import json
import os
import sys
from pathlib import Path
import fcntl, select

# Force unbuffered output
sys.stdout = os.fdopen(sys.stdout.fileno(), 'w', buffering=1)

# Add venv to path
import sys as _sys
_sys.path.insert(0, '/Users/hangl/.venvs/whisper/lib/python3.12/site-packages')

import mlx_whisper

VIDEO_DIR = Path.home() / "Videos" / "MatrixTheory-Bilibili"
TRANSCRIPT_DIR = VIDEO_DIR / "transcripts"
TRANSCRIPT_DIR.mkdir(exist_ok=True)

# Find all mp4 files
video_files = sorted(VIDEO_DIR.glob("*.mp4"))
print(f"Found {len(video_files)} video files")

for i, video_path in enumerate(video_files, 1):
    print(f"\n{'='*60}")
    print(f"[{i}/{len(video_files)}] Processing: {video_path.name}")
    print(f"{'='*60}")

    # Output files
    base_name = video_path.stem  # filename without extension
    txt_file = TRANSCRIPT_DIR / f"{base_name}.txt"
    json_file = TRANSCRIPT_DIR / f"{base_name}_result.json"

    # Skip if already done
    if txt_file.exists() and json_file.exists():
        print(f"  ✓ Already transcribed, skipping")
        continue

    try:
        # Transcribe
        result = mlx_whisper.transcribe(
            str(video_path),
            path_or_hf_repo='mlx-community/whisper-large-mlx',
            language='zh'
        )

        # Save results
        with open(json_file, 'w', encoding='utf-8') as f:
            json.dump(result, f, ensure_ascii=False, indent=2)

        with open(txt_file, 'w', encoding='utf-8') as f:
            f.write(result['text'])

        print(f"  ✓ Done! Text: {len(result['text'])} chars")

    except Exception as e:
        print(f"  ✗ Error: {e}")
        continue

print(f"\n{'='*60}")
print("All done!")
print(f"{'='*60}")
