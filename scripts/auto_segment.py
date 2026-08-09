#!/usr/bin/env python3
"""Keyword-based per-episode section segmentation.

Reads each transcript, slides a window, and for each section in the TOC
detects where its keywords start concentrating. Replaces the failed
LLM-segmenter pipeline with a deterministic, fast local algorithm.

Heuristics:
  * For each section S in the episode's chapter range, look at every segment
    boundary `t` (start of a transcript segment) as a candidate S-start.
  * Score(t) = sum over keywords of (occurrences in [t, t+W]) minus small
    penalty if the keyword also appears strongly earlier in the episode
    (to avoid double-counting the same section).
  * Bonus +1 if an explicit chapter marker is in the same window:
      ["下面", "接下来", "我们讲", "就开始讲", "正式讲", "接着讲",
       "下面我们", "接下来我们", "下面呢", "下面我就讲"]
  * Sections must appear in ascending videoStart order. If two sections
    pick overlapping windows, the second's pick is bumped forward.
  * Confidence:
      high   = explicit marker near the candidate AND >=3 keyword hits
      medium = >=2 keyword hits
      low    = 1 keyword hit
  * Output schema matches merge_section_segments expectations.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

import importlib.util

# Load merge script's TOC + PAGE_OFFSET without running its main().
_SPEC = importlib.util.spec_from_file_location(
    "merge_section_segments", Path(__file__).with_name("merge_section_segments.py"))
_MOD = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(_MOD)  # type: ignore
TOC = _MOD.TOC
PAGE_OFFSET = _MOD.PAGE_OFFSET

SECTION_TO_BOOKPAGE: dict[str, int] = {
    s[0]: s[2] for _, _, sections in TOC for s in sections
}

# Chapter -> list of section numbers
CHAPTER_TO_SECTIONS: dict[str, list[str]] = {
    num: [s[0] for s in sections] for num, _, sections in TOC
}

# Where to look. Pulled from filename + the chapter-1 index.json hints.
# Inferred per episode id below.
EPISODE_CHAPTER_RANGES: dict[str, tuple[str, str]] = {
    "p01": ("0", "0"),
    "p02": ("0", "1"),
    "p03": ("1", "1"),
    "p04": ("1", "1"),
    "p05": ("1", "1"),
    "p06": ("1", "2"),
    "p07": ("0", "2"),  # exercise class + chapter 2 tail; mostly ch2
    "p08": ("2", "2"),
    "p09": ("3", "3"),
    "p10": ("3", "3"),
    "p11": ("3", "4"),
    "p12": ("4", "4"),
    "p13": ("5", "5"),
    "p14": ("5", "6"),
    "p15": ("3", "5"),
    "p16": ("1", "6"),
}

# Explicit chapter / section transition phrases worth a bonus.
MARKERS = [
    "下面我们就讲", "下面我们讲", "下面讲", "下面我就讲", "下面呢", "接下来",
    "下面我们说", "我们就讲", "我们就开始讲", "我们开始讲", "我们接着讲",
    "接着讲", "现在讲", "现在开始讲", "正式讲", "正式给出", "正式定义",
    "现在呢", "我们先讲", "下面我", "下面先", "接下来我们", "接下来呢",
    "首先讲", "首先我们讲", "下面讲讲",
]

# Soft keywords that, alone, indicate a chapter boundary (without explicit
# phrase) — these are phrases the lecturer uses to start a new section even
# when not saying "下面我们".
SOFT_BOUNDARY = [
    "新的一章", "新的一节", "新的一方面",
]

KEYWORDS_PATH = Path(__file__).resolve().parent.parent / \
    "work_dir/seg_prompts/section_keywords.json"


def load_keywords():
    with KEYWORDS_PATH.open(encoding="utf-8") as f:
        return json.load(f)["sections"]


def load_transcript(path: Path) -> list[dict]:
    with path.open(encoding="utf-8") as f:
        d = json.load(f)
    return d.get("segments", [])


def text_in_range(segs: list[dict], t_start: float, t_end: float) -> str:
    parts = []
    for s in segs:
        if s["end"] <= t_start: continue
        if s["start"] >= t_end: break
        parts.append(s["text"])
    return "".join(parts)


def count_kw(text: str, kw_list: list[str]) -> tuple[int, list[str]]:
    hits = []
    for kw in kw_list:
        if kw in text:
            hits.append(kw)
    return len(hits), hits


def has_marker(text: str) -> bool:
    return any(m in text for m in MARKERS) or any(s in text for s in SOFT_BOUNDARY)


def section_candidates(
    segs: list[dict],
    section_kws: list[str],
    window_sec: float = 240.0,
    step_sec: float = 30.0,
) -> list[tuple[float, int, bool]]:
    """Return (t, score, has_marker) tuples for candidate start times.

    Slides a window over the timeline at `step_sec` granularity and scores
    each candidate by counting keyword hits in [t, t+window_sec]. Score is
    number of distinct keyword phrases that appear (length-weighted; we use
    distinct for stability).
    """
    if not segs: return []
    duration = segs[-1]["end"]
    candidates = []
    seen_t = set()
    for seg in segs:
        t = round(seg["start"], 1)
        if t in seen_t: continue
        seen_t.add(t)
        window_text = text_in_range(segs, t, t + window_sec)
        hits, _ = count_kw(window_text, section_kws)
        marker = has_marker(window_text)
        if hits == 0 and not marker:
            continue
        # Only emit if hits > 0 (skip pure-marker windows with no keywords)
        if hits == 0:
            continue
        # Step filter: collapse very close candidates
        if candidates and t - candidates[-1][0] < step_sec:
            prev_t, prev_score, prev_marker = candidates[-1]
            if hits > prev_score:
                candidates[-1] = (t, hits, marker)
            continue
        candidates.append((t, hits, marker))
    return candidates


def section_candidates_in_range(
    segs: list[dict],
    section_kws: list[str],
    t_start: float,
    t_end: float,
    window_sec: float = 240.0,
    step_sec: float = 30.0,
) -> list[tuple[float, int, bool]]:
    """Like section_candidates but only consider segments whose candidate
    start time is in [t_start, t_end)."""
    if not segs: return []
    candidates = []
    seen_t = set()
    for seg in segs:
        t = round(seg["start"], 1)
        if t < t_start or t >= t_end:
            continue
        if t in seen_t: continue
        seen_t.add(t)
        window_text = text_in_range(segs, t, min(t_end, t + window_sec))
        hits, _ = count_kw(window_text, section_kws)
        marker = has_marker(window_text)
        if hits == 0:
            continue
        if candidates and t - candidates[-1][0] < step_sec:
            prev_t, prev_score, prev_marker = candidates[-1]
            if hits > prev_score:
                candidates[-1] = (t, hits, marker)
            continue
        candidates.append((t, hits, marker))
    return candidates


# Phrases that signal a chapter transition.
CHAPTER_PHRASES_TEMPLATES = [
    "下面我们就开始讲第{ch}章",
    "我们就开始讲第{ch}章",
    "我们开始讲第{ch}章",
    "下面呢我们讲第{ch}章",
    "我们讲第{ch}章",
    "下面讲第{ch}章",
    "讲第{ch}章",
    "进入第{ch}章",
    "第{ch}章",
]


def find_chapter_transition(
    segs: list[dict], target_chapter: int, known_prev_chapter: int
) -> float | None:
    """Find the timestamp where the lecturer announces the target chapter.

    Scans the transcript from `start_offset` onward for one of the chapter-
    transition phrases. Returns the timestamp of the first segment whose
    text contains such a phrase. `known_prev_chapter` is used to make sure
    we don't match a *recap* of the previous chapter.
    """
    if not segs:
        return None
    # Build the set of phrases we accept.
    accept = [p.format(ch=target_chapter) for p in CHAPTER_PHRASES_TEMPLATES]
    # Reject phrases mentioning the previous chapter number (e.g. "下面我们
    # 继续讲第一章" should not match ch=2). Only when we are scanning for a
    # strictly LATER chapter than known_prev_chapter; if they are equal, the
    # whole point is to find a "we start chapter N" phrase.
    reject: list[str] = []
    if int(target_chapter) > int(known_prev_chapter):
        reject.append(f"第{int(known_prev_chapter)}章")

    for seg in segs:
        text = seg.get("text", "")
        # Strip whitespace to deal with Whisper punctuation quirks.
        norm = re.sub(r"\s+", "", text)
        if any(r in norm for r in reject):
            continue
        if any(a in norm for a in accept):
            return round(seg["start"], 1)
    return None


def find_chapter_opening_section(
    segs: list[dict],
    chapter_secs: list[str],
    keywords: dict[str, list[str]],
    ch_t: float,
    next_ch_t: float,
) -> tuple[str, float, int, bool] | None:
    """Decide which section a chapter opens with.

    Look at each candidate `t` in the window [ch_t, ch_t+360s]. The chapter
    opening section is the one whose keywords score highest in a window of
    ~2 minutes from that candidate, with the additional bonus that a
    candidate at or very near ch_t is preferred (it IS the chapter
    transition).
    """
    if not chapter_secs:
        return None
    best: tuple[str, float, int, bool] | None = None
    for section in chapter_secs:
        kws = keywords.get(section, [])
        if not kws:
            continue
        cands = section_candidates_in_range(
            segs, kws, ch_t, min(ch_t + 360, next_ch_t)
        )
        if not cands:
            continue
        # Prefer candidates that are close to ch_t (the chapter transition
        # itself usually *is* the section start).
        cand = min(cands, key=lambda c: (abs(c[0] - ch_t), -c[1]))
        if best is None or (cand[1], -abs(cand[0] - ch_t)) > (best[2], -abs(best[1] - ch_t)):
            best = (section, cand[0], cand[1], cand[2])
    return best


def pick_best_for_section(
    candidates: list[tuple[float, int, bool]],
    min_t: float,
) -> tuple[float, int, bool] | None:
    """Pick the highest-scoring candidate whose t >= min_t.

    `min_t` is the start time of the previous (earlier) section we already
    locked in; this enforces the textbook order so section 1.2 always comes
    after 1.1, 4.2 after 4.1, etc.
    """
    if not candidates:
        return None
    eligible = [(t, s, m) for (t, s, m) in candidates if t >= min_t]
    if not eligible:
        return None
    return max(eligible, key=lambda c: (c[1], c[2]))


def summarize_in_window(segs: list[dict], t_start: float, t_end: float) -> str:
    text = text_in_range(segs, t_start, min(t_end, t_start + 60))
    text = re.sub(r"\s+", "", text)
    if not text:
        return ""
    # Try to find the longest noun-like phrase by trimming punctuation and
    # taking the first chunk up to a comma or sentence break.
    snippet = text[:60]
    # drop obvious lecture noise
    for tok in ["嗯", "啊", "呃", "这个", "那么"]:
        snippet = re.sub(rf"({tok})+", "", snippet)
    return snippet[:25] or text[:25]


def first_marker_evidence(segs: list[dict], t_start: float) -> str:
    """Find a short snippet near t_start that contains a marker phrase."""
    text = text_in_range(segs, t_start, t_start + 90)
    text = re.sub(r"\s+", "", text)
    for m in MARKERS + SOFT_BOUNDARY:
        idx = text.find(m)
        if idx >= 0:
            return text[max(0, idx - 8):idx + len(m) + 16][:60]
    return text[:60]


def segment_episode(
    eid: str, segs: list[dict], keywords: dict[str, list[str]]
) -> list[dict]:
    ch_start, ch_end = EPISODE_CHAPTER_RANGES[eid]
    duration = segs[-1]["end"] if segs else 0.0
    is_exercise_class = eid in {"p07", "p15", "p16"}

    # Step 1: find chapter transition timestamps by searching for explicit
    # chapter markers ("第X章" / "进入第X章" / "我们就开始讲第X章").
    chapter_starts: list[tuple[int, float]] = [(int(ch_start), 0.0)]
    for ch in range(int(ch_start) + 1, int(ch_end) + 1):
        t = find_chapter_transition(segs, ch, ch_start)
        if t is None:
            # No explicit marker; skip this chapter in this episode.
            continue
        if t > chapter_starts[-1][1]:
            chapter_starts.append((ch, t))

    # Step 2: for each chapter range, locate its opening section (first one
    # that has a marker / strong evidence near the chapter start).
    picks: list[tuple[str, float, int, bool]] = []
    for i, (ch, ch_t) in enumerate(chapter_starts):
        next_ch_t = chapter_starts[i + 1][1] if i + 1 < len(chapter_starts) else duration
        chapter_secs = CHAPTER_TO_SECTIONS[str(ch)]
        # The chapter opens with a particular section. Find the one whose
        # keywords first concentrate at/near ch_t.
        first_sec = find_chapter_opening_section(
            segs, chapter_secs, keywords, ch_t, next_ch_t
        )
        if first_sec is None:
            continue
        sec_num, sec_t, score, marker = first_sec
        # Lock the chapter opening: it starts at ch_t (rounded to nearest seg).
        score = max(score, 2)
        marker = True  # by definition
        picks.append((sec_num, ch_t, score, marker))
        # Walk remaining sections in this chapter in textbook order.
        first_idx = chapter_secs.index(sec_num)
        remaining_secs = chapter_secs[first_idx + 1:]
        min_t = ch_t
        for section in remaining_secs:
            kws = keywords.get(section, [])
            if not kws:
                continue
            cands = section_candidates_in_range(
                segs, kws, min_t, next_ch_t
            )
            best = pick_best_for_section(cands, min_t)
            if best is None:
                continue
            t, s, m = best
            if is_exercise_class and s < 2 and not m:
                continue
            picks.append((section, t, s, m))
            min_t = t

    # Force the first picked section to start at 0 if it's within opening
    # 30s and episode is not known to have pre-roll padding.
    if picks and picks[0][1] <= 30.0 and eid not in {"p09", "p13"}:
        picks[0] = (picks[0][0], 0.0, picks[0][2], picks[0][3])

    picks.sort(key=lambda p: p[1])

    out: list[dict] = []
    for i, (section, t, score, marker) in enumerate(picks):
        end = picks[i + 1][1] if i + 1 < len(picks) else duration
        bp = SECTION_TO_BOOKPAGE[section]
        if score >= 3 and marker:
            conf = "high"
        elif score >= 2 or marker:
            conf = "medium"
        else:
            conf = "low"
        ev = first_marker_evidence(segs, t) if marker else (
            text_in_range(segs, t, t + 60)[:60]
        )
        out.append({
            "section": section,
            "videoStart": round(t, 1),
            "videoEnd": round(end, 1),
            "bookPage": bp,
            "pdfPage": bp + PAGE_OFFSET,
            "summary": summarize_in_window(segs, t, end),
            "confidence": conf,
            "evidence": ev,
        })
    return out


def find_episode_files(media_dir: Path):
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
            if m.group(1) not in transcripts or len(p.name) > len(transcripts[m.group(1)]):
                transcripts[m.group(1)] = p.name
    return videos, transcripts


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--media-dir", type=Path,
                    default=Path("/Users/hangl/Videos/MatrixTheory-Bilibili"))
    ap.add_argument("--out-dir", type=Path,
                    default=Path("work_dir/seg_outputs"))
    args = ap.parse_args()

    keywords = load_keywords()
    _, transcripts = find_episode_files(args.media_dir)
    args.out_dir.mkdir(parents=True, exist_ok=True)

    for eid in sorted(EPISODE_CHAPTER_RANGES.keys()):
        tfile = transcripts.get(eid)
        if tfile is None:
            print(f"[{eid}] no transcript", file=sys.stderr)
            continue
        path = args.media_dir / "transcripts" / tfile
        segs = load_transcript(path)
        if not segs:
            print(f"[{eid}] empty transcript", file=sys.stderr)
            continue
        out = segment_episode(eid, segs, keywords)
        out_path = args.out_dir / f"{eid}.json"
        payload = {
            "episodeId": eid,
            "transcriptFile": f"transcripts/{tfile}",
            "durationSec": round(segs[-1]["end"], 2),
            "segments": out,
        }
        out_path.write_text(
            json.dumps(payload, ensure_ascii=False, indent=2) + "\n",
            encoding="utf-8")
        hi = sum(1 for s in out if s["confidence"] == "high")
        med = sum(1 for s in out if s["confidence"] == "medium")
        lo = sum(1 for s in out if s["confidence"] == "low")
        print(f"wrote {out_path} segments={len(out)} "
              f"(high={hi} medium={med} low={lo})")


if __name__ == "__main__":
    main()