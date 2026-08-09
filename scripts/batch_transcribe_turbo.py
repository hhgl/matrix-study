#!/usr/bin/env python3
"""
Batch transcription using MLX Whisper turbo + hf-mirror
Processes all mp4 files in the given directory automatically
"""
import json
import os
import sys
from pathlib import Path

# Set hf-mirror before importing mlx_whisper
os.environ['HF_ENDPOINT'] = 'https://hf-mirror.com'

from pathlib import Path

TRANSCRIPT_DIR = Path.home() / "Videos" / "MatrixTheory-Bilibili" / "transcripts"
TRANSCRIPT_DIR.mkdir(exist_ok=True)

# Find all mp4 files
video_files = sorted(Path.home().glob("Videos/MatrixTheory-Bilibili/*.mp4"))
print(f"Found {len(video_files)} video files")

for i, video_path in enumerate(video_files, 1):
    base_name = video_path.stem
    txt_file = TRANSCRIPT_DIR / f"{base_name}.txt"
    json_file = TRANSCRIPT_DIR / f"{base_name}_result.json"

    # Skip if already done
    if txt_file.exists() and json_file.exists():
        print(f"[{i}/{len(video_files)}] SKIP: {base_name[:50]} (already done)")
        continue

    print(f"[{i}/{len(video_files)}] Processing: {base_name[:60]}")

    try:
        import mlx_whisper
        result = mlx_whisper.transcribe(
            str(video_path),
            path_or_hf_repo='mlx-community/whisper-large-v3-turbo',
            language='zh'
        )

        with open(json_file, 'w', encoding='utf-8') as f:
            json.dump(result, f, ensure_ascii=False, indent=2)

        with open(txt_file, 'w', encoding='utf-8') as f:
            f.write(result['text'])

        print(f"  ✓ Done! {len(result['text'])} chars")
    except Exception as e:
        print(f"  ✗ Error: {e}")
        continue

print(f"\nAll done! Check {TRANSCRIPT_DIR}")
