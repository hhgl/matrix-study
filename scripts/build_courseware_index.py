#!/usr/bin/env python3
"""Build a course's video→courseware index from the PDF's own table of contents.

For courses whose "textbook" is a lecture slide deck (网盘课件) rather than a
book, the deck's TOC page already lists section numbers and page numbers. This
script:
  1. parses the TOC (handling dotted leaders that wrap across lines),
  2. maps each episode (pNN) onto a TOC section via its title's 19.x.y number,
  3. writes chapter sections + per-episode segments (section/pdfPage) into the
     course's data/index.json.

Usage:
  python3 scripts/build_courseware_index.py <course_dir> [--pdf <name.pdf>]

The course dir must already contain data/index.json with episodes (p01...)
and a textbook.pdfFile pointing at the deck.
"""
from __future__ import annotations

import collections
import json
import re
import subprocess
import sys
from pathlib import Path

try:
    from pypdf import PdfReader
except ImportError:
    from PyPDF2 import PdfReader


def parse_toc(pdf_path: Path, toc_pages: int = 3):
    reader = PdfReader(str(pdf_path))
    text = "\n".join((reader.pages[i].extract_text() or "") for i in range(toc_pages))
    toc: dict[str, int] = {}
    titles: dict[str, str] = {}
    pending: str | None = None
    pending_title = ""
    for line in text.splitlines():
        m = re.match(r"^([\d.]+)\s*(.*)", line)
        if m:
            pending = m.group(1)
            pending_title = m.group(2)
        pm = re.search(r"(\d+)\s*$", line)
        if pending and pm:
            pg = int(pm.group(1))
            if pg > 0:
                toc.setdefault(pending, pg)
                titles.setdefault(pending, re.sub(r"\s*\.+\s*$", "", pending_title).strip())
            pending, pending_title = None, ""
    return toc, titles


def clean_title(s: str) -> str:
    s = re.sub(r"[. ]{3,}.*$", "", s)
    return s.replace(".", "").strip()


def duration_of(video: Path) -> float:
    out = subprocess.run(
        ["ffprobe", "-v", "quiet", "-show_entries", "format=duration", "-of", "csv=p=0", str(video)],
        capture_output=True, text=True,
    )
    try:
        return float(out.stdout.strip() or 0)
    except ValueError:
        return 0.0


def main() -> int:
    if len(sys.argv) < 2:
        print(__doc__)
        return 2
    base = Path(sys.argv[1])
    pdf = base / (sys.argv[sys.argv.index("--pdf") + 1]) if "--pdf" in sys.argv else None
    index_path = base / "data/index.json"
    d = json.loads(index_path.read_text())
    pdf = pdf or base / d["textbook"]["pdfFile"]
    if not pdf.is_file():
        print(f"PDF not found: {pdf}")
        return 1

    toc, titles = parse_toc(pdf)
    if not toc:
        print("TOC parse produced nothing; aborting")
        return 1

    # Map each episode to a TOC number: from its title (pNN - k - 19.x.y ...).
    ep_num: dict[str, str] = {}
    for ep in d["episodes"]:
        m = re.search(r"(\d+\.\d+(?:\.\d+)*)", ep["title"])
        if m:
            num = m.group(1)
            # Prefer the longest prefix that exists in the deck TOC.
            while num and num not in toc:
                num = num.rsplit(".", 1)[0]
            ep_num[ep["id"]] = num or m.group(1)
        else:
            ep_num[ep["id"]] = ""

    # Chapter sections: three-level numbers grouped under 19.x roots.
    roots = sorted({n.rsplit(".", 1)[0] if n.count(".") >= 2 else n for n in ep_num.values() if n})
    roots = sorted({n for n in roots}, key=lambda x: [int(i) for i in x.split(".")])
    top_roots = sorted({n.split(".")[0] + "." + n.split(".")[1] for n in roots if n.count(".") >= 1})
    sections = []
    for root in top_roots:
        if root in toc:
            sections.append({"number": root, "title": clean_title(titles.get(root, root)), "bookPage": 0, "pdfPage": toc[root]})
        subs = sorted(
            (k for k in toc if k.startswith(root + ".") and len(k.split(".")) == 3),
            key=lambda x: [int(i) for i in x.split(".")],
        )
        for n in subs:
            sections.append({"number": n, "title": clean_title(titles.get(n, n)), "bookPage": 0, "pdfPage": toc[n]})
    ch_num = top_roots[0].split(".")[0] if top_roots else "0"
    d["chapters"] = [{"number": ch_num, "title": d["textbook"]["title"], "sections": sections}]

    # Segments: one per episode, full duration, at the mapped PDF page.
    for ep in sorted(d["episodes"], key=lambda e: int(e["id"][1:])):
        eid = ep["id"]
        video = next(iter(base.glob(f"{eid}*.mp4")), None)
        dur = duration_of(video) if video else 0.0
        num = ep_num.get(eid, "")
        pg = toc.get(num, 0)
        ep["durationSec"] = dur
        ep["segments"] = [{
            "section": num or eid,
            "videoStart": 0.0,
            "videoEnd": round(dur, 1),
            "bookPage": 0,
            "pdfPage": pg,
            "summary": "",
            "confidence": "medium",
            "evidence": f"课件目录编号 {num} 第{pg}页（视频标题匹配）" if num else "视频标题无编号",
        }]

    index_path.write_text(json.dumps(d, ensure_ascii=False, indent=2))
    print(f"sections: {len(sections)}; episodes mapped: {sum(1 for v in ep_num.values() if v)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
