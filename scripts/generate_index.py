#!/usr/bin/env python3
"""Generate app/src/data/index.json (chapter-level draft).

This is the PHASE 1 data foundation for the three-pane linkage. The scanned
PDF has no text layer and the lecturer does not read the printed section
titles verbatim, so reliable *section*-level timestamps require an LLM pass
over the transcripts. This generator instead produces accurate, evidence-
backed **chapter-level** segments:

  * textbook chapters/sections and page numbers come from OCR of the PDF's
    table of contents (see scripts/ocr_toc.swift);
  * per-episode chapter ranges come from the episode filenames;
  * chapter-boundary timestamps come from explicit announcements in the
    transcript ("我们就开始讲第三章了" etc.), quoted in each segment's
    `evidence` field with a `confidence` reflecting how certain the match is.

A later LLM refinement pass can split each chapter segment into per-section
segments; until then, clicking an index entry jumps to the chapter start.

Usage:
    python3 scripts/generate_index.py [--media-dir DIR] [--out PATH]
"""

from __future__ import annotations

import argparse
import json
import re
from pathlib import Path

# book page -> PDF page offset. Verified by OCR: PDF page 11 prints "•3•",
# PDF page 12 prints "•4•", i.e. pdfPage = bookPage + 8.
PAGE_OFFSET = 8

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_MEDIA = Path("/Users/hangl/Videos/MatrixTheory-Bilibili")
DEFAULT_OUT = REPO_ROOT / "app" / "src" / "data" / "index.json"

# ---------------------------------------------------------------------------
# Table of contents (from OCR of the PDF's 目录 pages). bookPage is the page
# number printed in the book; pdfPage = bookPage + PAGE_OFFSET is the 0-based
# PDF page index consumed by pdf.js.
# ---------------------------------------------------------------------------
TOC: list[tuple[str, str, list[tuple[str, str, int]]]] = [
    ("0", "复习与引申", [
        ("0.1", "矩阵的分块", 1),
        ("0.2", "矩阵的秩、线性方程组及矩阵的满秩分解", 5),
        ("0.3", "应用举例", 9),
    ]),
    ("1", "线性空间与线性变换", [
        ("1.1", "线性空间的基本概念", 19),
        ("1.2", "基、维数与坐标变换", 23),
        ("1.3", "子空间的和与交", 30),
        ("1.4", "线性映射", 37),
        ("1.5", "线性映射的矩阵", 40),
        ("1.6", "线性映射的值域与核", 46),
        ("1.7", "几何空间线性变换的例子", 50),
        ("1.8", "线性空间的同构", 52),
    ]),
    ("2", "内积空间与等距变换", [
        ("2.1", "内积空间基本概念", 59),
        ("2.2", "正交补、向量到子空间的最短距离", 66),
        ("2.3", "等距变换", 71),
    ]),
    ("3", "矩阵的相似标准形", [
        ("3.1", "特征值、特征向量", 79),
        ("3.2", "Schur引理、Hamilton-Cayley定理", 85),
        ("3.3", "相似对角化的充要条件", 91),
        ("3.4", "Jordan标准形", 100),
        ("3.5", "特征值的分布", 113),
    ]),
    ("4", "Hermite二次型", [
        ("4.1", "Hermite阵、正规阵", 126),
        ("4.2", "Hermite二次型", 128),
        ("4.3", "Rayleigh商", 138),
    ]),
    ("5", "范数及矩阵函数", [
        ("5.1", "范数的基本概念", 146),
        ("5.2", "矩阵的范数", 155),
        ("5.3", "两个收敛定理", 161),
        ("5.4", "矩阵函数", 166),
        ("5.5", "矩阵函数e^A与线性微分方程组", 173),
        ("5.6", "矩阵对矩阵的导数", 178),
    ]),
    ("6", "矩阵的广义逆", [
        ("6.1", "广义逆及其性质", 187),
        ("6.2", "A^+的求法", 192),
        ("6.3", "广义逆的一个应用", 196),
    ]),
]

# ---------------------------------------------------------------------------
# Episode structure. Each segment marks a continuous chapter range inside one
# video. `section` is the chapter's opening section number (a valid entry in
# TOC). videoStart/videoEnd are seconds. `confidence` is high when backed by an
# explicit announcement, medium/low when inferred; `evidence` quotes why.
#
# Chapter-start timestamps were located by scanning transcripts for phrases
# like "我们就开始讲第X章" and reading the surrounding context.
# ---------------------------------------------------------------------------

def seg(section, start, end, summary, confidence, evidence):
    chapter_num = section.split(".")[0]
    book_page = next(
        s[2] for s in dict_chapters()[chapter_num] if s[0] == section
    )
    return {
        "section": section,
        "videoStart": round(start, 1),
        "videoEnd": round(end, 1),
        "bookPage": book_page,
        "pdfPage": book_page + PAGE_OFFSET,
        "summary": summary,
        "confidence": confidence,
        "evidence": evidence,
    }

_DICT_CHAPTERS_CACHE = None
def dict_chapters():
    global _DICT_CHAPTERS_CACHE
    if _DICT_CHAPTERS_CACHE is None:
        _DICT_CHAPTERS_CACHE = {num: sections for num, _, sections in TOC}
    return _DICT_CHAPTERS_CACHE

# Episode id -> list of segment builder kwargs (end filled in from duration).
# Boundary timestamps are in seconds. The final segment's end is the episode
# duration (patched in after reading the transcript json).
CHAPTER_SEGMENTS = {
    "p01": [
        ("0.1", 0.0, "第0章 复习与引申(课程介绍与预备知识)", "medium",
         "文件名标注第0章;片头为课程介绍,随后复习矩阵分块等第0章内容"),
    ],
    "p02": [
        ("0.1", 0.0, "第0章 复习与引申(续)", "high",
         "4078.9s处明确说“回来之后呢我们就开始讲第1章”,故前段为第0章"),
        ("1.1", 4078.9, "第1章 线性空间与线性变换(开始)", "high",
         "4078.9s:“回来之后呢我们就开始讲第1章”"),
    ],
    "p03": [
        ("1.1", 0.0, "第1章 线性空间与线性变换", "high",
         "文件名标注第1章;内容为线性空间基本概念等"),
    ],
    "p04": [
        ("1.1", 0.0, "第1章 线性空间与线性变换(子空间等)", "high",
         "文件名标注第1章"),
    ],
    "p05": [
        ("1.4", 0.0, "第1章 线性映射及其矩阵、值域与核", "high",
         "文件名标注第1章;转写中较早出现“线性映射”主题(1005s起)"),
    ],
    "p06": [
        ("1.4", 0.0, "第1章 线性映射(同构等,收尾)", "medium",
         "5798.7s仍说“但是我们在第一章里面呢”,故前半为第1章收尾"),
        ("2.1", 5850.0, "第2章 内积空间与等距变换(开始)", "medium",
         "约5900s起多次提及“第二章/眼下的第二章”,章节过渡点取约5850s,需LLM精修"),
    ],
    "p07": [
        ("0.1", 0.0, "第0、1章习题课(近似挂载到0.1)", "medium",
         "107s处说明本课第一部分为“把第零章和第一章的一些习题说明一下”;为跨章习题课,不严格对应0.1节,近似挂载"),
        ("2.1", 4889.0, "第2章 内积空间与等距变换(续讲)", "high",
         "4889s处“下面我们说第二件事情…继续…内积空间和等距变换”"),
    ],
    "p08": [
        ("2.1", 0.0, "第2章 内积空间与等距变换", "high",
         "文件名标注第2章"),
    ],
    "p09": [
        ("3.1", 247.0, "第3章 矩阵的相似标准形(开始)", "high",
         "247.6s:“我们就开始讲第三章了”(片头247s前为课前组织)"),
    ],
    "p10": [
        ("3.1", 0.0, "第3章 矩阵的相似标准形(Jordan标准形等)", "high",
         "文件名标注第3章"),
    ],
    "p11": [
        ("3.1", 0.0, "第3章 相似标准形(收尾,特征值分布等)", "high",
         "5471.7s处明确“我们就开始讲第四章了”,故前段为第3章收尾"),
        ("4.1", 5471.7, "第4章 Hermite二次型(开始)", "high",
         "5471.7s:“我们就开始讲第四章了”"),
    ],
    "p12": [
        ("4.1", 0.0, "第4章 Hermite二次型", "high",
         "文件名标注第4章"),
    ],
    "p13": [
        ("5.1", 514.0, "第5章 范数及矩阵函数(开始)", "high",
         "514.7s:“下面我就讲这个第五章”(片头为课前组织)"),
    ],
    "p14": [
        ("5.1", 0.0, "第5章 范数及矩阵函数(收尾,矩阵函数等)", "low",
         "文件名标注第5、6章;第5→第6章切换点未能从明确宣告定位,约在后半段,需LLM精修"),
        ("6.1", 5000.0, "第6章 矩阵的广义逆(开始)", "low",
         "5499s已在讨论“广义逆矩阵的情形”,章节起点取约5000s,需LLM精修"),
    ],
    "p15": [
        ("3.1", 0.0, "习题课/复习课(含第3、5章题目)", "low",
         "文件名标注习题课、复习课;转写中分别提及第三章、第五章题目,未按教材顺序成段讲解"),
    ],
    "p16": [
        ("3.1", 0.0, "习题课/复习课(总复习)", "low",
         "文件名标注习题课、复习课,为综合复习,无明确章节切分"),
    ],
}


def find_episode_files(media_dir: Path):
    """Return {episode_id: (video_filename, transcript_filename)} by scanning."""
    videos = {}
    for p in media_dir.glob("p*.mp4"):
        m = re.match(r"(p\d+)", p.name)
        if m:
            videos[m.group(1)] = p.name
    transcripts = {}
    tdir = media_dir / "transcripts"
    for p in tdir.glob("p*_result.json"):
        m = re.match(r"(p\d+)", p.name)
        if m:
            # prefer the short-name file when it exists (p01_result.json)
            if m.group(1) not in transcripts or len(p.name) < len(transcripts[m.group(1)]):
                transcripts[m.group(1)] = p.name
    return videos, transcripts


def load_duration(media_dir: Path, transcript_file: str) -> float:
    path = media_dir / "transcripts" / transcript_file
    with path.open(encoding="utf-8") as f:
        data = json.load(f)
    segs = data.get("segments", [])
    if not segs:
        return 0.0
    return max(float(s.get("end", 0.0)) for s in segs)


def build_index(media_dir: Path) -> dict:
    videos, transcripts = find_episode_files(media_dir)

    chapters = []
    for num, title, sections in TOC:
        chapters.append({
            "number": num,
            "title": title,
            "sections": [
                {
                    "number": snum,
                    "title": stitle,
                    "bookPage": bp,
                    "pdfPage": bp + PAGE_OFFSET,
                }
                for snum, stitle, bp in sections
            ],
        })

    # Find the PDF filename.
    pdf_files = list(media_dir.glob("*.pdf"))
    pdf_file = pdf_files[0].name if pdf_files else "工程矩阵理论第二版.pdf"

    episodes = []
    for eid in sorted(videos.keys()):
        tfile = transcripts.get(eid)
        if tfile is None:
            raise SystemExit(f"no transcript found for {eid}")
        duration = load_duration(media_dir, tfile)

        raw = CHAPTER_SEGMENTS.get(eid, [])
        segments = []
        for i, (section, start, summary, conf, ev) in enumerate(raw):
            end = raw[i + 1][1] if i + 1 < len(raw) else duration
            segments.append(seg(section, start, end, summary, conf, ev))

        episodes.append({
            "id": eid,
            "title": videos[eid],
            "videoFile": videos[eid],
            "transcriptFile": f"transcripts/{tfile}",
            "durationSec": round(duration, 1),
            "segments": segments,
        })

    return {
        "textbook": {
            "title": "工程矩阵理论（第2版）",
            "author": "张明淳",
            "pdfFile": pdf_file,
            "pageOffset": PAGE_OFFSET,
        },
        "chapters": chapters,
        "episodes": episodes,
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--media-dir", type=Path, default=DEFAULT_MEDIA)
    ap.add_argument("--out", type=Path, default=DEFAULT_OUT)
    args = ap.parse_args()

    index = build_index(args.media_dir)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open("w", encoding="utf-8") as f:
        json.dump(index, f, ensure_ascii=False, indent=2)
        f.write("\n")

    n_seg = sum(len(e["segments"]) for e in index["episodes"])
    hi = sum(1 for e in index["episodes"] for s in e["segments"]
             if s["confidence"] == "high")
    print(f"wrote {args.out}")
    print(f"  chapters={len(index['chapters'])} "
          f"sections={sum(len(c['sections']) for c in index['chapters'])} "
          f"episodes={len(index['episodes'])} segments={n_seg} "
          f"(high-confidence={hi})")


if __name__ == "__main__":
    main()
