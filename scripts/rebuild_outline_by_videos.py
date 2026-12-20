#!/usr/bin/env python3
"""Rebuild a course's index.json outline in video-file order (no textbook).

For courses without a textbook PDF, the auto-chaptering chapters (stale
"未分章" buckets, duplicate numbers) don't reflect anything the user can
navigate. This script regroups every episode's segments into one chapter per
video, in `episodes` array order (which must already be the video file
order), renumbering sections k.1..k.n and rewriting the segments' section
refs to match. Segment timestamps and titles are preserved.

Usage: python3 rebuild_outline_by_videos.py <path/to/index.json>
"""
import json
import re
import shutil
import sys
from pathlib import Path


def video_content_title(video_file: str, ep_id: str) -> str:
    """'p03 - 数学物理方法PowerPack-2-希尔伯特空间-函数是向量.mp4' -> '希尔伯特空间-函数是向量'."""
    stem = Path(video_file).stem
    m = re.search(r"PowerPack-\d+-(.+)$", stem)
    if m:
        return m.group(1)
    # generic fallback: strip a leading "pNN - " marker
    m = re.match(r"^(?:p|ep)?\d+\s*[-.\s]*(.+)$", stem, re.I)
    return m.group(1) if m else ep_id


def main(path: str) -> None:
    p = Path(path).expanduser().resolve()
    d = json.loads(p.read_text())
    episodes = d.get("episodes", [])
    if not episodes:
        sys.exit("no episodes — nothing to rebuild")

    backup = p.with_name(p.name + ".bak-before-video-order")
    if not backup.exists():
        shutil.copy(p, backup)

    # old section number -> title (registry kept from previous chapters)
    titles: dict[str, str] = {}
    for ch in d.get("chapters", []):
        for s in ch.get("sections", []):
            titles.setdefault(s["number"], s.get("title", ""))

    chapters = []
    for idx, ep in enumerate(episodes, start=1):
        segs = sorted(ep.get("segments", []), key=lambda s: s["videoStart"])
        sections = []
        for si, seg in enumerate(segs, start=1):
            new_no = f"{idx}.{si}"
            sections.append({
                "number": new_no,
                "title": titles.get(seg.get("section", ""), "") or f"{new_no} 未命名",
                "bookPage": seg.get("bookPage", 0),
                "pdfPage": seg.get("pdfPage", 0),
            })
            seg["section"] = new_no
        chapters.append({
            "number": str(idx),
            "title": video_content_title(ep.get("videoFile", ""), ep["id"]),
            "sections": sections,
        })
        ep["segments"] = segs

    d["chapters"] = chapters
    p.write_text(json.dumps(d, ensure_ascii=False, indent=2) + "\n")

    n_secs = sum(len(c["sections"]) for c in chapters)
    print(f"rebuilt {len(chapters)} chapters / {n_secs} sections in video order (backup: {backup.name})")
    for c in chapters[:3] + chapters[-1:]:
        first = c["sections"][0]["title"] if c["sections"] else "-"
        print(f"  {c['number']}. {c['title'][:36]} ({len(c['sections'])} 节, 首节: {first[:20]})")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
