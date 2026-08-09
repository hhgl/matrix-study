#!/usr/bin/env python3
"""Merge per-episode section segmentation JSON files into index.json.

Each subagent writes `work_dir/seg_outputs/<eid>.json` shaped like:
    {
      "episodeId": "p05",
      "transcriptFile": "transcripts/p05 ..._result.json",
      "durationSec": 9261.92,
      "segments": [
        {"section": "1.4", "videoStart": 0.0, "videoEnd": 1500.0,
         "bookPage": 37, "pdfPage": 45,
         "summary": "...", "confidence": "high", "evidence": "..."},
        ...
      ]
    }

This script:
  * validates each per-episode file against the canonical TOC
  * enforces videoStart ascending, no overlaps, contiguous, last ends at duration
  * falls back to the chapter-1 placeholder segment when an episode has no
    per-section output yet (so partial runs are still usable)
  * writes `app/src/data/index.json` with the merged `episodes[i].segments`

Usage:
    python3 scripts/merge_section_segments.py \
        --inputs work_dir/seg_outputs \
        --media-dir /Users/hangl/Videos/MatrixTheory-Bilibili \
        --out app/src/data/index.json
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

# Keep these in sync with scripts/generate_index.py
PAGE_OFFSET = 8
TOC = [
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

VALID_SECTIONS = {s[0] for num, _, sections in TOC for s in sections}

# Chapter-1 placeholders used when a per-episode file is missing. These mirror
# the original generate_index.py defaults so partial merges remain usable.
PLACEHOLDER_BY_EPISODE: dict[str, list[tuple[str, float, str, str, str]]] = {
    "p01": [("0.1", 0.0, "第0章 复习与引申(课程介绍与预备知识)", "medium",
             "文件名标注第0章;片头为课程介绍,随后复习矩阵分块等第0章内容")],
    "p02": [("0.1", 0.0, "第0章 复习与引申(续)", "high",
             "4078.9s处明确说“回来之后呢我们就开始讲第1章”,故前段为第0章"),
            ("1.1", 4078.9, "第1章 线性空间与线性变换(开始)", "high",
             "4078.9s:“回来之后呢我们就开始讲第1章”")],
    "p03": [("1.1", 0.0, "第1章 线性空间与线性变换", "high",
             "文件名标注第1章;内容为线性空间基本概念等")],
    "p04": [("1.1", 0.0, "第1章 线性空间与线性变换(子空间等)", "high",
             "文件名标注第1章")],
    "p05": [("1.4", 0.0, "第1章 线性映射及其矩阵、值域与核", "high",
             "文件名标注第1章;转写中较早出现“线性映射”主题(1005s起)")],
    "p06": [("1.4", 0.0, "第1章 线性映射(同构等,收尾)", "medium",
             "5798.7s仍说“但是我们在第一章里面呢”,故前半为第1章收尾"),
            ("2.1", 5850.0, "第2章 内积空间与等距变换(开始)", "medium",
             "约5900s起多次提及“第二章/眼下的第二章”,章节过渡点取约5850s,需LLM精修")],
    "p07": [("0.1", 0.0, "第0、1章习题课(近似挂载到0.1)", "medium",
             "107s处说明本课第一部分为“把第零章和第一章的一些习题说明一下”;为跨章习题课,不严格对应0.1节,近似挂载"),
            ("2.1", 4889.0, "第2章 内积空间与等距变换(续讲)", "high",
             "4889s处“下面我们说第二件事情…继续…内积空间和等距变换”")],
    "p08": [("2.1", 0.0, "第2章 内积空间与等距变换", "high",
             "文件名标注第2章")],
    "p09": [("3.1", 247.0, "第3章 矩阵的相似标准形(开始)", "high",
             "247.6s:“我们就开始讲第三章了”(片头247s前为课前组织)")],
    "p10": [("3.1", 0.0, "第3章 矩阵的相似标准形(Jordan标准形等)", "high",
             "文件名标注第3章")],
    "p11": [("3.1", 0.0, "第3章 相似标准形(收尾,特征值分布等)", "high",
             "5471.7s处明确“我们就开始讲第四章了”,故前段为第3章收尾"),
            ("4.1", 5471.7, "第4章 Hermite二次型(开始)", "high",
             "5471.7s:“我们就开始讲第四章了”")],
    "p12": [("4.1", 0.0, "第4章 Hermite二次型", "high",
             "文件名标注第4章")],
    "p13": [("5.1", 514.0, "第5章 范数及矩阵函数(开始)", "high",
             "514.7s:“下面我就讲这个第五章”(片头为课前组织)")],
    "p14": [("5.1", 0.0, "第5章 范数及矩阵函数(收尾,矩阵函数等)", "low",
             "文件名标注第5、6章;第5→第6章切换点未能从明确宣告定位,约在后半段,需LLM精修"),
            ("6.1", 5000.0, "第6章 矩阵的广义逆(开始)", "low",
             "5499s已在讨论“广义逆矩阵的情形”,章节起点取约5000s,需LLM精修")],
    "p15": [("3.1", 0.0, "习题课/复习课(含第3、5章题目)", "low",
             "文件名标注习题课、复习课;转写中分别提及第三章、第五章题目,未按教材顺序成段讲解")],
    "p16": [("3.1", 0.0, "习题课/复习课(总复习)", "low",
             "文件名标注习题课、复习课,为综合复习,无明确章节切分")],
}


def book_page_for(section_number: str) -> int | None:
    for _, _, sections in TOC:
        for num, _, bp in sections:
            if num == section_number:
                return bp
    return None


def load_duration(media_dir: Path, transcript_file: str) -> float:
    path = media_dir / transcript_file
    if not path.name.startswith("transcripts"):
        path = media_dir / "transcripts" / path.name
    with path.open(encoding="utf-8") as f:
        data = json.load(f)
    segs = data.get("segments", [])
    if not segs:
        return 0.0
    return max(float(s.get("end", 0.0)) for s in segs)


def normalize_segments(raw_segments: list[dict], duration: float) -> list[dict]:
    """Validate, sort, and make a per-episode segment list contiguous.

    Drops entries whose section isn't in TOC, clamps videoEnd to duration,
    and makes each videoEnd == next videoStart (last ends at duration).
    Also rejects degenerate outputs: empty, all zero-length, or single
    segment covering the entire episode (signals of a broken segmenter).
    Caller should fall back to placeholder_segments when this returns [].
    """
    out: list[dict] = []
    for seg in raw_segments:
        section = seg.get("section")
        if section not in VALID_SECTIONS:
            continue
        book_page = book_page_for(section)
        if book_page is None:
            continue
        video_start = max(0.0, float(seg.get("videoStart", 0.0)))
        video_end_raw = seg.get("videoEnd")
        try:
            video_end = float(video_end_raw) if video_end_raw is not None else duration
        except (TypeError, ValueError):
            video_end = duration
        out.append({
            "section": section,
            "videoStart": round(video_start, 1),
            "videoEnd": round(min(video_end, duration), 1),
            "bookPage": book_page,
            "pdfPage": book_page + PAGE_OFFSET,
            "summary": str(seg.get("summary", ""))[:120],
            "confidence": seg.get("confidence", "medium"),
            "evidence": str(seg.get("evidence", ""))[:200],
        })
    out.sort(key=lambda s: (s["videoStart"], s["section"]))
    # make contiguous
    for i in range(len(out) - 1):
        out[i]["videoEnd"] = out[i + 1]["videoStart"]
    if out:
        out[-1]["videoEnd"] = round(duration, 1)
    # Reject degenerate outputs:
    #  - empty
    #  - single segment covering >= 95% of the duration (likely a fallback
    #    or a segmenter that only matched the chapter heading phrase)
    #  - any zero-length segment
    if not out:
        return []
    if len(out) == 1 and (out[0]["videoEnd"] - out[0]["videoStart"]) >= 0.95 * duration:
        return []
    if any(s["videoEnd"] - s["videoStart"] <= 0 for s in out):
        return []
    return out


def placeholder_segments(episode_id: str, duration: float) -> list[dict]:
    rows = PLACEHOLDER_BY_EPISODE.get(episode_id, [])
    out: list[dict] = []
    for i, (section, start, summary, conf, ev) in enumerate(rows):
        end = rows[i + 1][1] if i + 1 < len(rows) else duration
        out.append({
            "section": section,
            "videoStart": round(start, 1),
            "videoEnd": round(end, 1),
            "bookPage": book_page_for(section) or 0,
            "pdfPage": (book_page_for(section) or 0) + PAGE_OFFSET,
            "summary": summary,
            "confidence": conf,
            "evidence": ev,
        })
    return out


def find_episode_files(media_dir: Path):
    videos = {}
    for p in media_dir.glob("p*.mp4"):
        import re
        m = re.match(r"(p\d+)", p.name)
        if m:
            videos[m.group(1)] = p.name
    transcripts = {}
    tdir = media_dir / "transcripts"
    for p in tdir.glob("p*_result.json"):
        import re
        m = re.match(r"(p\d+)", p.name)
        if m:
            # Prefer the long-name file (matches generate_index.py behavior).
            if m.group(1) not in transcripts or len(p.name) > len(transcripts[m.group(1)]):
                transcripts[m.group(1)] = p.name
    return videos, transcripts


def build_index(media_dir: Path, inputs_dir: Path) -> tuple[dict, dict]:
    """Returns (index, stats: per-episode {source: 'merged'|'placeholder', n})."""
    videos, transcripts = find_episode_files(media_dir)

    chapters = [{
        "number": num,
        "title": title,
        "sections": [
            {"number": snum, "title": stitle,
             "bookPage": bp, "pdfPage": bp + PAGE_OFFSET}
            for snum, stitle, bp in sections
        ],
    } for num, title, sections in TOC]

    pdf_files = list(media_dir.glob("*.pdf"))
    pdf_file = pdf_files[0].name if pdf_files else "工程矩阵理论第二版.pdf"

    stats: dict[str, dict] = {}
    episodes = []
    for eid in sorted(videos.keys()):
        tfile = transcripts.get(eid)
        if tfile is None:
            raise SystemExit(f"no transcript found for {eid}")
        duration = load_duration(media_dir, tfile)

        per_episode = inputs_dir / f"{eid}.json"
        source = "placeholder"
        segments: list[dict] = []
        if per_episode.exists():
            try:
                raw = json.loads(per_episode.read_text(encoding="utf-8"))
                raw_segments = raw.get("segments", [])
                segments = normalize_segments(raw_segments, duration)
                if segments:
                    source = "merged"
            except Exception as e:
                print(f"[{eid}] failed to read {per_episode}: {e}", file=sys.stderr)
        if not segments:
            segments = placeholder_segments(eid, duration)
            source = "placeholder"

        episodes.append({
            "id": eid,
            "title": videos[eid],
            "videoFile": videos[eid],
            "transcriptFile": f"transcripts/{tfile}",
            "durationSec": round(duration, 1),
            "segments": segments,
        })
        stats[eid] = {
            "source": source,
            "n": len(segments),
            "high": sum(1 for s in segments if s["confidence"] == "high"),
            "medium": sum(1 for s in segments if s["confidence"] == "medium"),
            "low": sum(1 for s in segments if s["confidence"] == "low"),
        }

    return {
        "textbook": {
            "title": "工程矩阵理论（第2版）",
            "author": "张明淳",
            "pdfFile": pdf_file,
            "pageOffset": PAGE_OFFSET,
        },
        "chapters": chapters,
        "episodes": episodes,
    }, stats


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--inputs", type=Path,
                    default=Path("work_dir/seg_outputs"))
    ap.add_argument("--media-dir", type=Path,
                    default=Path("/Users/hangl/Videos/MatrixTheory-Bilibili"))
    ap.add_argument("--out", type=Path,
                    default=Path("app/src/data/index.json"))
    args = ap.parse_args()

    if not args.inputs.exists():
        print(f"inputs dir not found: {args.inputs}", file=sys.stderr)
        raise SystemExit(1)

    index, stats = build_index(args.media_dir, args.inputs)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open("w", encoding="utf-8") as f:
        json.dump(index, f, ensure_ascii=False, indent=2)
        f.write("\n")

    total = sum(s["n"] for s in stats.values())
    hi = sum(s["high"] for s in stats.values())
    med = sum(s["medium"] for s in stats.values())
    lo = sum(s["low"] for s in stats.values())
    print(f"wrote {args.out}")
    print(f"  segments={total} (high={hi} medium={med} low={lo})")
    for eid in sorted(stats):
        s = stats[eid]
        print(f"  {eid}: {s['source']} segments={s['n']} "
              f"(h={s['high']}/m={s['medium']}/l={s['low']})")


if __name__ == "__main__":
    main()