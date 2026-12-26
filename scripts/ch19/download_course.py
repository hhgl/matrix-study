#!/usr/bin/env python3
"""Download the purchased Bilibili cheese course (season 62830, 第19章用户数据加扰调制多天线处理流程详解（上）)
into the app's course-package layout:

  <out>/pNN - 标题.mp4
  <out>/transcripts/pNN_result.json   (ai-zh CC subs → app transcript format)

Usage: python3 download_course.py [start_index]   (1-based, for resume)
"""
import json
import os
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

HERE = Path(__file__).parent
OUT = Path.home() / "Movies" / "第19章用户数据加扰调制多天线处理流程详解（上）"
SEASON_ID = 62830
UA = ("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 "
      "(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
PLAYURL = ("https://api.bilibili.com/pugv/player/web/playurl?avid={aid}&cid={cid}"
           "&ep_id={ep}&season_id=62830&qn=80&type=json&otype=json&fnver=0&fnval=16&fourk=1")
PLAYERV2 = "https://api.bilibili.com/x/player/v2?cid={cid}&aid={aid}"

cookies = json.loads((HERE / "cookies.json").read_text())
COOKIE = "; ".join(f'{c["name"]}={c["value"]}' for c in cookies if "bilibili" in c["domain"])


def curl(url: str, *, referer: str = "https://www.bilibili.com/") -> bytes:
    r = subprocess.run(
        ["curl", "-sS", "-L", "--fail", "--max-time", "900",
         "-H", f"Cookie: {COOKIE}", "-H", f"Referer: {referer}", "-H", f"User-Agent: {UA}", url],
        capture_output=True)
    if r.returncode != 0:
        raise RuntimeError(f"curl {url[:80]}…: {r.stderr.decode(errors='replace')[:200]}")
    return r.stdout


def get_json(url: str) -> dict:
    return json.loads(curl(url))


def safe_name(title: str) -> str:
    bad = '/\\:*?"<>|'
    cleaned = "".join(" " if ch in bad or ord(ch) < 32 else ch for ch in title)
    return cleaned.strip()[:80].strip()


def fetch_season() -> list[dict]:
    d = get_json(f"https://api.bilibili.com/pugv/view/web/season?season_id={SEASON_ID}")
    eps = d["data"]["episodes"]
    return sorted(eps, key=lambda e: e.get("index") or 0)


def pick_streams(dash: dict):
    videos = dash.get("video", [])
    chosen = None
    for q in (80, 64, 32, 16):
        for v in videos:
            if v.get("id") == q and str(v.get("codecs", "")).startswith("avc1"):
                chosen = v
                break
        if chosen:
            break
    if chosen is None:
        chosen = videos[0]
    audios = dash.get("audio", [])
    audio = next((a for a in audios if a.get("id") == 30280), audios[0] if audios else None)
    return chosen, audio


def download_stream(entry: dict, target: Path) -> None:
    urls = [entry["base_url"]] + list(entry.get("backup_url") or [])
    # mirror14b consistently returns 400: keep the signed path, swap the host
    # (bilibili CDN signatures are not host-bound — same trick as yutto).
    swapped = [re.sub(r"upos-sz-[^/.]+\.bilivideo\.com", alt, u)
               for u in urls for alt in ("upos-sz-mirrorcos.bilivideo.com",
                                         "upos-sz-estgoss.bilivideo.com",
                                         "upos-sz-estghw.bilivideo.com")]
    candidates = urls + [u for u in swapped if u not in urls]
    last = None
    for url in candidates:
        try:
            data = curl(url)
            if len(data) > 1024:
                target.write_bytes(data)
                return
        except RuntimeError as e:
            last = e
    raise RuntimeError(f"all mirrors failed for {target.name}: {last}")


def https(url: str) -> str:
    if url.startswith("//"):
        return "https:" + url
    return url.replace("http://", "https://")


def fetch_transcript(aid: str, cid: str, idx: int, pdir: Path) -> bool:
    try:
        d = get_json(PLAYERV2.format(cid=cid, aid=aid))
        subs = (d.get("data", {}).get("subtitle", {}) or {}).get("subtitles", []) or []
        if not subs:
            return False
        subs.sort(key=lambda s: 0 if s.get("lan") == "ai-zh" else (1 if str(s.get("lan", "")).startswith("zh") else 2))
        body = json.loads(curl(https(subs[0]["subtitle_url"])))
    except (RuntimeError, ValueError, KeyError):
        return False
    segs = [{"start": float(b["from"]), "end": float(b["to"]), "text": b["content"]}
            for b in body.get("body", [])]
    if not segs:
        return False
    (pdir / "transcripts").mkdir(exist_ok=True)
    (pdir / "transcripts" / f"p{idx:02d}_result.json").write_text(
        json.dumps({"segments": segs}, ensure_ascii=False, indent=2))
    return True


def process(ep: dict) -> str:
    idx = ep.get("index") or 0
    title = safe_name(ep.get("title") or f"第{idx}讲")
    target = OUT / f"p{idx:02d} - {title}.mp4"
    if target.exists() and target.stat().st_size > 1_000_000:
        return f"p{idx:02d} skip (exists)"
    aid, cid, epid = str(ep["aid"]), str(ep["cid"]), str(ep["id"])
    d = get_json(PLAYURL.format(aid=aid, cid=cid, ep=epid))
    if d.get("code") != 0:
        return f"p{idx:02d} FAIL playurl code={d.get('code')} {d.get('message')}"
    data = d["data"]
    if data.get("is_preview"):
        return f"p{idx:02d} FAIL preview only"
    video, audio = pick_streams(data["dash"])
    tmp_v, tmp_a = OUT / f".p{idx:02d}.v.m4s", OUT / f".p{idx:02d}.a.m4s"
    download_stream(video, tmp_v)
    if audio:
        download_stream(audio, tmp_a)
    if target.exists():
        target.unlink()
    cmd = ["ffmpeg", "-y", "-loglevel", "error", "-i", str(tmp_v)]
    if audio:
        cmd += ["-i", str(tmp_a)]
    cmd += ["-c", "copy", "-movflags", "+faststart", str(target) + ".part.mp4"]
    r = subprocess.run(cmd, capture_output=True, text=True)
    if r.returncode != 0:
        return f"p{idx:02d} FAIL ffmpeg: {r.stderr[:200]}"
    os.replace(str(target) + ".part.mp4", target)
    tmp_v.unlink(missing_ok=True)
    tmp_a.unlink(missing_ok=True)
    got_sub = fetch_transcript(aid, cid, idx, OUT)
    size = target.stat().st_size // 1_000_000
    return f"p{idx:02d} ok {size}MB subs={'y' if got_sub else 'n'} {title}"


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    eps = fetch_season()
    print(f"season has {len(eps)} episodes → {OUT}", flush=True)
    if len(sys.argv) > 1 and sys.argv[1] == "--subs":
        got = 0
        for ep in eps:
            idx = ep.get("index") or 0
            if (OUT / "transcripts" / f"p{idx:02d}_result.json").exists():
                continue
            ok = fetch_transcript(str(ep["aid"]), str(ep["cid"]), idx, OUT)
            got += ok
            print(f"p{idx:02d} subs {'ok' if ok else 'MISSING'}", flush=True)
        print(f"DONE subs got={got}", flush=True)
        sys.exit(0)
    start = int(sys.argv[1]) if len(sys.argv) > 1 else 1
    todo = [e for e in eps if (e.get("index") or 0) >= start]
    done = fail = 0
    with ThreadPoolExecutor(max_workers=3) as pool:
        futs = {pool.submit(process, ep): ep for ep in todo}
        for fut in as_completed(futs):
            try:
                line = fut.result()
            except Exception as e:  # noqa: BLE001
                ep = futs[fut]
                line = f"p{ep.get('index')} EXC {e}"
            print(line, flush=True)
            if "FAIL" in line or "EXC" in line:
                fail += 1
            else:
                done += 1
    print(f"DONE ok={done} fail={fail}", flush=True)
