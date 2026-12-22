#!/usr/bin/env python3
"""Register the downloaded MIMO cheese course into the app's library.json.

Run AFTER download_course.py finishes. Kills the running app, appends the
course entry (idempotent), writes course.json, and relaunches the app.
"""
import json
import re
import subprocess
import sys
import time
from pathlib import Path

APP_DIR = Path.home() / "Library" / "Application Support" / "com.matrixstudy.app"
COURSE_DIR = Path.home() / "Videos" / "MIMO相关-Bilibili"
COURSE_ID = "MIMO相关-c31f"
TITLE = "MIMO 相关"
INSTRUCTOR = "乐吧的数学"
SOURCE = "https://www.bilibili.com/cheese/play/ss31594"
GROUP = "通信"

lib_path = APP_DIR / "library.json"
lib = json.loads(lib_path.read_text())
if not any(c.get("path") == str(COURSE_DIR) or c.get("id") == COURSE_ID for c in lib["courses"]):
    lib["courses"].append({
        "id": COURSE_ID,
        "title": TITLE,
        "instructor": INSTRUCTOR,
        "path": str(COURSE_DIR),
        "dataDir": None,
        "transcriptDir": None,
        "pageOffset": 0,
        "kind": "",
        "group": GROUP,
    })

videos = sorted(COURSE_DIR.glob("p*.mp4"))
missing_subs = [v for v in videos
                if not (COURSE_DIR / "transcripts" / f"{v.stem.split(' - ')[0]}_result.json").exists()]
subprocess.run(["cp", str(lib_path), str(lib_path) + ".bak-mimo"], check=True)

subprocess.run(["pkill", "-f", "target/debug/app"], check=False)
time.sleep(1)
lib_path.write_text(json.dumps(lib, ensure_ascii=False, indent=2))
(COURSE_DIR / "course.json").write_text(json.dumps({
    "title": TITLE, "instructor": INSTRUCTOR, "source": SOURCE,
}, ensure_ascii=False, indent=2), encoding="utf-8")

subprocess.Popen(
    [str(Path.home() / "Projects/006 MatrixStudy/app/src-tauri/target/debug/app")],
    stdout=open("/tmp/matrixstudy-app.log", "ab"), stderr=subprocess.STDOUT,
    cwd=str(Path.home() / "Projects/006 MatrixStudy/app/src-tauri"))
print(f"registered {TITLE}: {len(videos)} videos, {len(missing_subs)} without subs")
