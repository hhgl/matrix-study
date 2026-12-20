//! Import Bilibili courses: probe the page with `yt-dlp`, download the episodes,
//! then convert the downloaded CC subtitles into the transcript format the rest
//! of the app already understands (so retrieval/auto-chapters work on them).
//!
//! Downloading is delegated to the system `yt-dlp` binary: it handles DASH
//! merging, multivideo playlists and subtitle tracks, and it honours an optional
//! login cookie the user may have configured — we don't want to re-implement the
//! wbi signing dance inside the app.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::transcript::Segment;

pub const YTDLP: &str = "yt-dlp";

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewEpisode {
    pub index: usize,
    pub title: String,
    pub duration_sec: f64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub title: String,
    pub episodes: Vec<PreviewEpisode>,
    /// The video/collection description — authors usually name the textbook here.
    pub description: String,
    /// Lines of the description that look like textbook references.
    pub textbook_hints: Vec<String>,
    /// Links found in the description (cloud drives, publisher pages, …).
    pub links: Vec<String>,
    /// Cloud-drive extraction codes mentioned next to those links.
    pub access_codes: Vec<String>,
    /// How many comments were scanned for textbook clues.
    #[serde(default)]
    pub comments_scanned: usize,
    /// True when the link points at a multi-part series.
    #[serde(default)]
    pub series: bool,
    /// Set when the video belongs to a 合集 with more than one episode:
    /// importing it downloads every episode of the season.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season: Option<SeasonInfo>,
}

/// Parses `yt-dlp -J` output. A single video has no `entries`; a multi-part
/// video or a collection is a playlist with one entry per part.
pub fn parse_preview(json: &str) -> Result<Preview, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("无法解析 yt-dlp 输出：{e}"))?;
    let title = value
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("B 站课程")
        .trim()
        .to_string();
    let entries: Vec<serde_json::Value> = value
        .get("entries")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let mut episodes = Vec::new();
    for (position, entry) in entries.iter().enumerate() {
        episodes.push(PreviewEpisode {
            index: entry
                .get("playlist_index")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize)
                .unwrap_or(position + 1),
            title: entry
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string(),
            duration_sec: entry.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0),
        });
    }
    // `description` may be missing on flat-playlist entries; fall back to the
    // single-video description.
    let description = value
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if episodes.is_empty() {
        episodes.push(PreviewEpisode {
            index: 1,
            title: title.clone(),
            duration_sec: value.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0),
        });
    }
    let series_flag = episodes.len() > 1;
    Ok(Preview {
        title,
        episodes,
        textbook_hints: textbook_hints(&description),
        links: links(&description),
        access_codes: access_codes(&description),
        comments_scanned: 0,
        series: series_flag,
        description,
   
            season: None,
        })
}

/// Picks the description lines that name a textbook / lecture notes.
pub fn textbook_hints(description: &str) -> Vec<String> {
    const KEYWORDS: [&str; 8] = [
        "教材", "课本", "参考书", "讲义", "用书", "书：", "书名", "《",
    ];
    let mut hints: Vec<String> = Vec::new();
    for line in description.lines() {
        let line = line.trim();
        if line.is_empty() || !KEYWORDS.iter().any(|k| line.contains(k)) {
            continue;
        }
        let clipped: String = line.chars().take(120).collect();
        if !hints.iter().any(|existing| existing == &clipped) {
            hints.push(clipped);
        }
        if hints.len() == 5 {
            break;
        }
    }
    hints
}

/// Finds cloud-drive codes such as `提取码：ab12` or `?pwd=ab12`.
pub fn access_codes(description: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for token in description.split(|c: char| c.is_whitespace() || matches!(c, '，' | ',' | '；' | ';' | '）' | ')')) {
        let candidate = token
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_string();
        let code = if let Some(index) = candidate.find("pwd=") {
            Some(&candidate[index + 4..])
        } else if let Some((_, rest)) = candidate.split_once("提取码") {
            Some(rest.trim_start_matches(|c: char| c == ':' || c == '：'))
        } else {
            None
        };
        if let Some(code) = code {
            let code = code.trim_matches(|c: char| !c.is_alphanumeric());
            if code.len() >= 4 && code.len() <= 8 && !found.iter().any(|c| c == code) {
                found.push(code.to_string());
            }
        }
    }
    found
}

/// Extracts bare http(s) links from the description.
pub fn links(description: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for token in description.split_whitespace() {
        let Some(start) = token.find("http") else {
            continue;
        };
        let raw = &token[start..];
        let link: String = raw
            .chars()
            .take_while(|c| !matches!(c, '）' | ')' | '，' | ',' | '。' | '；' | ';' | '"' | '\'' | '<' | '>'))
            .collect();
        if link.len() > 8 && !found.iter().any(|existing| existing == &link) {
            found.push(link);
            if found.len() == 5 {
                break;
            }
        }
    }
    found
}

/// `[download]  42.3% of  123.45MiB at 2.35MiB/s ETA 00:42` → `Some(42.3)`
pub fn parse_progress(line: &str) -> Option<f64> {
    let rest = line.strip_prefix("[download]")?;
    for token in rest.split_whitespace() {
        if let Some(number) = token.strip_suffix('%') {
            return number.trim().parse::<f64>().ok();
        }
    }
    None
}

/// Folder name safe on every filesystem we care about (no separators, no
/// Windows-reserved characters, no runaway length).
pub fn sanitize_folder(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        let mapped = match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        };
        out.push(mapped);
    }
    let trimmed: String = out.trim().trim_start_matches('.').trim().to_string();
    let mut clipped: String = trimmed.chars().take(60).collect();
    while clipped.ends_with(' ') || clipped.ends_with('.') {
        clipped.pop();
    }
    if clipped.is_empty() {
        "bilibili-course".to_string()
    } else {
        clipped
    }
}

fn srt_time(token: &str) -> Option<f64> {
    // 00:01:02,500 or 00:01:02.500
    let cleaned = token.trim().replace(',', ".");
    let mut parts = cleaned.split(':');
    let hours: f64 = parts.next()?.parse().ok()?;
    let minutes: f64 = parts.next()?.parse().ok()?;
    let seconds: f64 = parts.next()?.parse().ok()?;
    Some(hours * 3600.0 + minutes * 60.0 + seconds)
}

fn strip_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for ch in text.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.trim().to_string()
}

/// Converts an SRT file into transcript segments. Bilibili auto-captions repeat
/// the same line over several cues, so consecutive duplicates are folded away.
pub fn srt_to_segments(srt: &str) -> Vec<Segment> {
    let mut segments: Vec<Segment> = Vec::new();
    let mut start: Option<f64> = None;
    let mut end = 0.0;
    let mut body: Vec<String> = Vec::new();
    // YouTube auto captions are rolling: every cue repeats the running line and
    // appends the new words. Remembering the full previous line lets us keep
    // only the new words instead of showing each sentence twice.
    let mut last_full = String::new();

    let flush = |start: Option<f64>, end: f64, body: &mut Vec<String>, out: &mut Vec<Segment>, last_full: &mut String| {
        let text = body
            .iter()
            .map(|line| strip_tags(line))
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        body.clear();
        let Some(start) = start else { return };
        if text.is_empty() {
            return;
        }
        let full = text;
        let mut text = full.clone();
        if !last_full.is_empty() {
            if let Some(rest) = full.strip_prefix(last_full.as_str()) {
                text = rest.trim().to_string();
            }
        }
        *last_full = full;
        if text.is_empty() {
            if let Some(last) = out.last_mut() {
                last.end = end.max(last.end);
            }
            return;
        }
        if let Some(last) = out.last_mut() {
            if last.text == text {
                last.end = end.max(last.end);
                return;
            }
        }
        out.push(Segment { start, end, text });
    };

    for line in srt.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush(start, end, &mut body, &mut segments, &mut last_full);
            start = None;
            continue;
        }
        if let Some((left, right)) = trimmed.split_once("-->") {
            flush(start, end, &mut body, &mut segments, &mut last_full);
            let from = srt_time(left).unwrap_or(0.0);
            let to = right
                .split_whitespace()
                .next()
                .and_then(srt_time)
                .unwrap_or(from);
            start = Some(from);
            end = to;
            continue;
        }
        if start.is_some() {
            body.push(trimmed.to_string());
        }
    }
    flush(start, end, &mut body, &mut segments, &mut last_full);
    segments
}

/// Writes `transcripts/pNN_result.json` for every `pNN - *.srt` next to the
/// videos, which is what `transcript::find_file` looks for on episode `pNN`.
pub fn convert_subtitles(dir: &Path) -> Result<usize, String> {
    let transcripts = dir.join("transcripts");
    let entries = std::fs::read_dir(dir).map_err(|e| format!("无法读取下载目录：{e}"))?;
    // One episode may ship several languages ("p01 - x.zh-Hans.srt", "p01 - x.en.srt");
    // keep the best one per episode: Chinese first, then English, then the rest.
    let mut best: std::collections::BTreeMap<String, (u8, std::path::PathBuf)> =
        std::collections::BTreeMap::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("srt") {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
        // "p01 - 标题.zh-Hans" → "p01" / "zh-Hans"
        let (name, lang) = match stem.split_once('.') {
            Some((name, lang)) => (name, lang.to_string()),
            None => (stem.as_str(), String::new()),
        };
        let Some(prefix) = name.split(" - ").next().map(str::trim) else {
            continue;
        };
        if !prefix.starts_with('p') || prefix.len() < 2 {
            continue;
        }
        let rank = subtitle_rank(&lang);
        let replace = match best.get(prefix) {
            Some((current, _)) => rank < *current,
            None => true,
        };
        if replace {
            best.insert(prefix.to_string(), (rank, path));
        }
    }
    let mut written = 0;
    for (prefix, (_, path)) in best {
        let raw = match std::fs::read_to_string(&path) {
            Ok(raw) => raw,
            Err(_) => continue,
        };
        let segments = srt_to_segments(&raw);
        if segments.is_empty() {
            continue;
        }
        std::fs::create_dir_all(&transcripts).map_err(|e| format!("无法创建 transcripts：{e}"))?;
        let target = transcripts.join(format!("{prefix}_result.json"));
        let body = serde_json::json!({ "segments": segments });
        std::fs::write(&target, serde_json::to_vec_pretty(&body).unwrap_or_default())
            .map_err(|e| format!("无法写入 {}：{e}", target.display()))?;
        written += 1;
    }
    Ok(written)
}

/// Lower is better when an episode has subtitles in several languages.
fn subtitle_rank(lang: &str) -> u8 {
    match lang {
        "zh-Hans" | "zh-CN" => 0,
        "zh" | "zh-Hant" | "zh-TW" => 1,
        "en" | "en-US" | "en-GB" => 2,
        "" => 3,
        _ => 4,
    }
}

fn run_probe(url: &str) -> Result<Preview, String> {
    let output = Command::new(YTDLP)
        .args(["-J", "--flat-playlist", "--no-warnings", url])
        .output()
        .map_err(|e| format!("需要先安装 yt-dlp（brew install yt-dlp）：{e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!("解析失败：{}", err.trim().chars().take(300).collect::<String>()));
    }
    parse_preview(&String::from_utf8_lossy(&output.stdout))
}

pub fn probe(url: &str) -> Result<Preview, String> {
    let url = url.trim();
    if url.is_empty() {
        return Err("请填写 B 站视频地址".to_string());
    }
    run_probe(url)
}

/// One row of the B 站 search result list (the mobile `search/all/v2` API
/// answers without a cookie, which the desktop search endpoints refuse).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub bvid: String,
    pub title: String,
    /// `<em class="keyword">` marks removed.
    pub author: String,
    /// Total length in seconds (the API reports `minutes:seconds`).
    pub duration_sec: u64,
    pub play: u64,
    pub pic: String,
    /// Unix seconds.
    pub pubdate: u64,
    pub description: String,
}

/// `1752:1` means 1752 minutes and 1 second; `1:2:3` is h:m:s.
pub fn duration_secs(text: &str) -> u64 {
    let parts: Vec<u64> = text
        .split(':')
        .map(|p| p.trim().parse::<u64>().unwrap_or(0))
        .collect();
    match parts.as_slice() {
        [m, s] => m * 60 + s,
        [h, m, s] => h * 3600 + m * 60 + s,
        _ => 0,
    }
}

/// Removes the search engine's `<em>` highlights and collapses whitespace.
pub fn plain_title(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let Some(j) = rest[i..].find('>') else { break };
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Picks the video rows out of the mixed `search/all/v2` answer.
pub fn parse_search(json: &str) -> Result<Vec<SearchHit>, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("B 站搜索返回了无法解析的内容：{e}"))?;
    if value.get("code").and_then(|c| c.as_i64()) != Some(0) {
        let message = value
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("请求错误");
        return Err(format!("B 站搜索失败：{message}"));
    }
    let mut hits = Vec::new();
    if let Some(groups) = value.pointer("/data/result").and_then(|r| r.as_array()) {
        for group in groups {
            if group.get("result_type").and_then(|t| t.as_str()) != Some("video") {
                continue;
            }
            for item in group.get("data").and_then(|d| d.as_array()).into_iter().flatten() {
                let bvid = item.get("bvid").and_then(|b| b.as_str()).unwrap_or("");
                if bvid.is_empty() {
                    continue;
                }
                hits.push(SearchHit {
                    bvid: bvid.to_string(),
                    title: plain_title(item.get("title").and_then(|t| t.as_str()).unwrap_or("")),
                    author: item.get("author").and_then(|a| a.as_str()).unwrap_or("").to_string(),
                    duration_sec: duration_secs(item.get("duration").and_then(|d| d.as_str()).unwrap_or("")),
                    play: item.get("play").and_then(|p| p.as_u64()).unwrap_or(0),
                    pic: item.get("pic").and_then(|p| p.as_str()).unwrap_or("").to_string(),
                    pubdate: item.get("pubdate").and_then(|p| p.as_u64()).unwrap_or(0),
                    description: item.get("description").and_then(|d| d.as_str()).unwrap_or("").to_string(),
                });
            }
        }
    }
    Ok(hits)
}

/// Searches B 站 for videos; `order` is the site's own sort (`totalrank`,
/// `click`, `pubdate`, `dm`, `stow` or `scores`).
pub async fn search(keyword: &str, page: u32, order: &str) -> Result<Vec<SearchHit>, String> {
    let keyword = keyword.trim();
    if keyword.is_empty() {
        return Err("请输入要搜索的课程关键词".to_string());
    }
    let url = format!(
        "https://api.bilibili.com/x/web-interface/search/all/v2?keyword={}&page={page}&order={order}",
        crate::paper::urlencode(keyword)
    );
    let response = bili_client()?
        .get(&url)
        .header("Referer", "https://www.bilibili.com/")
        .send()
        .await
        .map_err(|e| format!("请求 B 站搜索失败：{e}"))?;
    parse_search(&response.text().await.map_err(|e| format!("读取 B 站搜索结果失败：{e}"))?)
}

/// Largest thumbnail we accept from the CDN (they are ~100 KB; anything
/// bigger is not a cover picture).
const MAX_THUMB_BYTES: usize = 2 * 1024 * 1024;

/// Turns the CDN's protocol-relative cover URL into a fetchable one.
pub fn thumb_url(pic: &str) -> String {
    if let Some(rest) = pic.strip_prefix("//") {
        format!("https://{rest}")
    } else {
        pic.to_string()
    }
}

/// Only CDN pictures are fetched: the URL comes from B 站's own search
/// response, but we still refuse anything that is not an http(s) image URL.
pub fn is_thumb_url(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://")) && !url.starts_with("data:")
}

/// Sniffs the image type from the first bytes (JPEG / PNG / GIF / WebP) and
/// returns the MIME type to use for a data URL.
pub fn image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("image/png")
    } else if bytes.starts_with(b"GIF8") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// Downloads a cover picture and returns it as a `data:` URL so the webview
/// can show it without depending on the CDN's hotlinking rules or CORS.
pub async fn fetch_thumb_data_url(client: &reqwest::Client, url: &str) -> Result<String, String> {
    if !is_thumb_url(url) {
        return Err("不是可用的缩略图地址".to_string());
    }
    let response = client
        .get(url)
        .header("Referer", "https://www.bilibili.com/")
        .send()
        .await
        .map_err(|e| format!("下载缩略图失败：{e}"))?;
    if !response.status().is_success() {
        return Err(format!("下载缩略图失败：HTTP {}", response.status().as_u16()));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|e| format!("读取缩略图失败：{e}"))?;
    if bytes.is_empty() {
        return Err("缩略图为空".to_string());
    }
    if bytes.len() > MAX_THUMB_BYTES {
        return Err("缩略图过大".to_string());
    }
    let mime = image_mime(&bytes).ok_or_else(|| "缩略图不是图片".to_string())?;
    Ok(format!("data:{mime};base64,{}", crate::autochapters::base64_encode(&bytes)))
}

/// Arguments for `yt-dlp` when downloading a course (without the URL).
///
/// `--no-playlist` must only be used for single videos: keeping it on a
/// multi-part series makes yt-dlp stop after the first part.
/// yt-dlp arguments for one episode of a 合集: the zero-padded index keeps
/// `courses::scan`'s filename sort in episode order.
pub fn indexed_args(dir: &Path, index: usize) -> Vec<String> {
    let mut args = download_args(dir, false);
    let at = args.iter().position(|a| a == "-o").expect("output flag");
    args[at + 1] = format!("{}/p{index:02} - %(title)s.%(ext)s", dir.display());
    args
}

/// The actual yt-dlp run, shared by whole-video and per-episode downloads.
fn run_download(
    args: Vec<String>,
    url: &str,
    cancel: &std::sync::atomic::AtomicBool,
    mut on_progress: impl FnMut(f64),
) -> Result<(), String> {
    let mut child = Command::new(YTDLP)
        .args(args)
        .arg(url)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("需要先安装 yt-dlp（brew install yt-dlp）：{e}"))?;

    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            if let Some(percent) = parse_progress(&line) {
                on_progress(percent);
            }
            if cancel.load(std::sync::atomic::Ordering::SeqCst) {
                let _ = child.kill();
                return Err("已取消".to_string());
            }
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("等待 yt-dlp 失败：{e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "下载失败：{}",
            err.trim().chars().take(400).collect::<String>()
        ));
    }
    Ok(())
}

pub fn download_args(dir: &Path, playlist: bool) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-f".into(),
        "bv*+ba/b".into(),
        "--merge-output-format".into(),
        "mp4".into(),
        "--write-subs".into(),
        "--write-auto-subs".into(),
        "--sub-langs".into(),
        "zh-Hans,zh-CN,zh,ai-zh".into(),
        "--convert-subs".into(),
        "srt".into(),
        "--newline".into(),
        "--no-warnings".into(),
    ];
    if !playlist {
        args.push("--no-playlist".into());
    }
    args.push("-o".into());
    args.push(output_template(dir, playlist));
    args
}

/// One episode of a 合集 (`ugc_season`): a separate BV the importer must
/// download on its own — the season is not a multi-P playlist.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeasonEpisode {
    pub bvid: String,
    pub title: String,
    pub duration_sec: u64,
    /// Upload time. The 合集 API lists episodes in the UP's panel order,
    /// which is not the content order — sorting by this recovers it.
    pub pubdate: i64,
}

/// A 合集 the video belongs to. Its episode list is the download plan.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeasonInfo {
    pub id: u64,
    pub title: String,
    pub episodes: Vec<SeasonEpisode>,
}

/// What the Bilibili web API tells us about a video: its numeric id (needed for
/// the comment endpoint), the full description and the parts of a multi-P video.
/// `season` is set when the video belongs to a 合集.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoView {
    pub aid: u64,
    pub description: String,
    pub pages: Vec<PreviewEpisode>,
    pub season: Option<SeasonInfo>,
}

/// Extracts the `BV…` id from any Bilibili URL.
pub fn bvid_of(url: &str) -> Option<String> {
    let start = url.find("BV")?;
    let id: String = url[start..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    (id.len() >= 12).then_some(id)
}

/// Reads `data.ugc_season` (the 合集 a video belongs to) into the download
/// plan. `None` when the video has no season or the season lists no BVs.
fn parse_season(data: &serde_json::Value) -> Option<SeasonInfo> {
    let season = data.get("ugc_season")?;
    let mut episodes = Vec::new();
    for section in season
        .get("sections")
        .and_then(|v| v.as_array())
        .map(|v| v.as_slice())
        .unwrap_or_default()
    {
        for ep in section
            .get("episodes")
            .and_then(|v| v.as_array())
            .map(|v| v.as_slice())
            .unwrap_or_default()
        {
            let bvid = ep.get("bvid").and_then(|v| v.as_str()).unwrap_or("");
            if bvid.is_empty() {
                continue;
            }
            let title = plain_title(ep.get("title").and_then(|v| v.as_str()).unwrap_or(""));
            let duration_sec = ep
                .pointer("/arc/duration")
                .or_else(|| ep.get("duration"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let pubdate = ep
                .pointer("/arc/pubdate")
                .or_else(|| ep.get("pubdate"))
                .and_then(|v| v.as_i64())
                .unwrap_or(i64::MAX);
            episodes.push(SeasonEpisode {
                bvid: bvid.to_string(),
                title,
                duration_sec,
                pubdate,
            });
        }
    }
    if episodes.is_empty() {
        return None;
    }
    // The panel order is not the content order (e.g. 数学物理方法PowerPack
    // lists 2,1,0,3,…): upload time is the reliable content sequence.
    episodes.sort_by_key(|ep| ep.pubdate);
    Some(SeasonInfo {
        id: season.get("id").and_then(|v| v.as_u64()).unwrap_or(0),
        title: season
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string(),
        episodes,
    })
}

/// Parses `x/web-interface/view` into the parts the importer needs.
pub fn parse_view(json: &str) -> Result<VideoView, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("无法解析 B 站视频信息：{e}"))?;
    if value.get("code").and_then(|c| c.as_i64()) != Some(0) {
        let message = value
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("未知错误");
        return Err(format!("B 站接口返回错误：{message}"));
    }
    let data = value.get("data").ok_or("B 站接口没有返回视频信息")?;
    let aid = data.get("aid").and_then(|v| v.as_u64()).unwrap_or(0);
    let season = parse_season(data);
    let description = data
        .get("desc")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let mut pages = Vec::new();
    for (position, page) in data
        .get("pages")
        .and_then(|v| v.as_array())
        .map(|v| v.as_slice())
        .unwrap_or_default()
        .iter()
        .enumerate()
    {
        let index = page
            .get("page")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize)
            .unwrap_or(position + 1);
        let part = page
            .get("part")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let duration_sec = page.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0);
        pages.push(PreviewEpisode {
            index,
            title: part,
            duration_sec,
        });
    }
    Ok(VideoView {
        aid,
        description,
        pages,
        season,
    })
}

/// Collects comment texts (top level plus the replies Bilibili includes).
pub fn parse_comment_messages(json: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    let mut messages = Vec::new();
    let replies = value
        .get("data")
        .and_then(|d| d.get("replies"))
        .and_then(|r| r.as_array())
        .cloned()
        .unwrap_or_default();
    for reply in replies {
        if let Some(message) = reply
            .get("content")
            .and_then(|c| c.get("message"))
            .and_then(|m| m.as_str())
        {
            messages.push(message.replace('\n', " ").trim().to_string());
        }
        for child in reply
            .get("replies")
            .and_then(|r| r.as_array())
            .cloned()
            .unwrap_or_default()
        {
            if let Some(message) = child
                .get("content")
                .and_then(|c| c.get("message"))
                .and_then(|m| m.as_str())
            {
                messages.push(message.replace('\n', " ").trim().to_string());
            }
        }
    }
    messages.retain(|m| !m.is_empty());
    messages
}

pub(crate) fn bili_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15")
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("无法创建 HTTP 客户端：{e}"))
}

/// Fetches the video info (parts + description) from the public web API.
pub async fn fetch_view(bvid: &str) -> Result<VideoView, String> {
    let url = format!("https://api.bilibili.com/x/web-interface/view?bvid={bvid}");
    let response = bili_client()?
        .get(&url)
        .header("Referer", "https://www.bilibili.com/")
        .send()
        .await
        .map_err(|e| format!("请求 B 站视频信息失败：{e}"))?;
    let body = response
        .text()
        .await
        .map_err(|e| format!("读取 B 站视频信息失败：{e}"))?;
    parse_view(&body)
}

/// Fetches the hottest comments; they often name the textbook or share a PDF.
pub async fn fetch_comments(aid: u64) -> Result<Vec<String>, String> {
    let url = format!(
        "https://api.bilibili.com/x/v2/reply?type=1&oid={aid}&sort=2&ps=20&pn=1"
    );
    let response = bili_client()?
        .get(&url)
        .header("Referer", "https://www.bilibili.com/")
        .send()
        .await
        .map_err(|e| format!("请求 B 站评论失败：{e}"))?;
    let body = response
        .text()
        .await
        .map_err(|e| format!("读取 B 站评论失败：{e}"))?;
    Ok(parse_comment_messages(&body))
}

/// Merges the web API data into a `yt-dlp` preview: real part titles, the full
/// description and textbook clues found in the comments.
pub fn merge_web_info(preview: &mut Preview, view: &VideoView, comments: &[String]) {
    if view.pages.len() > 1 {
        preview.episodes = view.pages.clone();
    }
    preview.series = preview.episodes.len() > 1;
    if preview.description.trim().is_empty() {
        preview.description = view.description.clone();
    }
    if preview.title.trim().is_empty() {
        preview.title = "B 站课程".to_string();
    }
    let mut source = preview.description.clone();
    if !view.description.trim().is_empty() && view.description != preview.description {
        source.push('\n');
        source.push_str(&view.description);
    }
    for comment in comments {
        source.push('\n');
        source.push_str(comment);
    }
    preview.textbook_hints = textbook_hints(&source);
    let mut hint_links = links(&source);
    let mut codes = access_codes(&source);
    preview.textbook_hints.retain(|h| !h.is_empty());
    preview.links.append(&mut hint_links);
    preview.links.dedup();
    preview.access_codes.append(&mut codes);
    preview.access_codes.dedup();
    preview.comments_scanned = comments.len();
}

fn output_template(dir: &Path, playlist: bool) -> String {
    if playlist {
        format!("{}/p%(playlist_index)02d - %(title)s.%(ext)s", dir.display())
    } else {
        format!("{}/p01 - %(title)s.%(ext)s", dir.display())
    }
}

/// Downloads every part of `url` into `dir`, reporting progress in percent.
pub fn download(
    url: &str,
    dir: &Path,
    playlist: bool,
    cancel: &std::sync::atomic::AtomicBool,
    on_progress: impl FnMut(f64),
) -> Result<(), String> {
    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("已取消".to_string());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("无法创建目录 {}：{e}", dir.display()))?;
    run_download(download_args(dir, playlist), url, cancel, on_progress)
}

/// Downloads one episode of a 合集 into `dir` as `pNN - title.ext`.
pub fn download_indexed(
    url: &str,
    dir: &Path,
    index: usize,
    cancel: &std::sync::atomic::AtomicBool,
    on_progress: impl FnMut(f64),
) -> Result<(), String> {
    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("已取消".to_string());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("无法创建目录 {}：{e}", dir.display()))?;
    run_download(indexed_args(dir, index), url, cancel, on_progress)
}

/// Chooses the download folder: `<base>/<sanitized title>`.
pub fn target_dir(base: Option<&Path>, title: &str) -> Result<PathBuf, String> {
    let base = match base {
        Some(base) => base.to_path_buf(),
        None => dirs::video_dir()
            .or_else(dirs::home_dir)
            .ok_or_else(|| "找不到可用的下载目录".to_string())?,
    };
    Ok(base.join(sanitize_folder(title)))
}

#[cfg(test)]
mod thumb_tests {
    use super::*;

    #[test]
    fn cover_urls_become_https() {
        assert_eq!(thumb_url("//i2.hdslb.com/bfs/archive/abc.jpg"), "https://i2.hdslb.com/bfs/archive/abc.jpg");
        assert_eq!(thumb_url("https://i0.hdslb.com/x.png"), "https://i0.hdslb.com/x.png");
        assert!(!is_thumb_url("data:image/png;base64,AAAA"));
        assert!(!is_thumb_url("file:///etc/passwd"));
        assert!(is_thumb_url("https://i2.hdslb.com/bfs/archive/abc.jpg"));
    }

    #[test]
    fn sniffs_the_image_type_from_the_magic_bytes() {
        assert_eq!(image_mime(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(image_mime(&[0x89, b'P', b'N', b'G', 0x0D]), Some("image/png"));
        assert_eq!(image_mime(b"GIF89a"), Some("image/gif"));
        assert_eq!(image_mime(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(image_mime(b"<html>"), None);
    }

    #[test]
    fn rejects_non_picture_urls_without_a_request() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let client = reqwest::Client::new();
        let err = rt.block_on(fetch_thumb_data_url(&client, "data:image/png;base64,AAAA")).unwrap_err();
        assert_eq!(err, "不是可用的缩略图地址");
    }

    #[tokio::test]
    async fn serves_a_cover_as_a_data_url() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut body = vec![0xFF, 0xD8, 0xFF];
            body.extend(std::iter::repeat(0x11).take(64));
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let mut out = response.into_bytes();
            out.extend(body);
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 1024];
                let _ = std::io::Read::read(&mut stream, &mut buf);
                let _ = std::io::Write::write_all(&mut stream, &out);
                break;
            }
        });
        let client = reqwest::Client::new();
        let url = format!("http://{addr}/cover.jpg");
        let data = fetch_thumb_data_url(&client, &url).await.unwrap();
        assert!(data.starts_with("data:image/jpeg;base64,/9j/"), "{data}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn search_durations_are_minutes_and_seconds_not_clock_times() {
        // 宋浩老师's 39-part course is 29.2 h: the API writes 105121 s as "1752:1".
        assert_eq!(duration_secs("1752:1"), 1752 * 60 + 1);
        assert_eq!(duration_secs("1:02:03"), 3723);
        assert_eq!(duration_secs(""), 0);
    }

    #[test]
    fn search_titles_lose_the_keyword_marks() {
        assert_eq!(plain_title("《<em class=\"keyword\">线性代数</em>》4小时速成课"), "《线性代数》4小时速成课");
        assert_eq!(plain_title("a <b>x</b>   b"), "a x b");
    }

    #[test]
    fn parse_view_reads_ugc_season_episodes() {
        // 合集 videos are separate BVs under one season; the view API carries
        // them in data.ugc_season.sections[].episodes[].
        let view = parse_view(&json!({
            "code": 0,
            "data": {
                "aid": 11, "desc": "合集介绍", "pages": [{"page": 1, "part": "p", "duration": 60}],
                "ugc_season": {
                    "id": 8493166, "title": "数学物理方法PowerPack",
                    "sections": [
                        {"episodes": [
                            {"bvid": "BV1CtKQ6qE1G", "title": "1-复数入门",
                             "arc": {"duration": 731, "pubdate": 1782728127}},
                            {"bvid": "BV1QyMt6sEzV", "title": "3-傅立叶级数",
                             "duration": 1024, "pubdate": 1783399531}
                        ]},
                        {"episodes": [
                            {"title": "no bvid here"}
                        ]}
                    ]
                }
            }
        }).to_string()).expect("parses");
        let season = view.season.expect("season detected");
        assert_eq!(season.id, 8493166);
        assert_eq!(season.title, "数学物理方法PowerPack");
        assert_eq!(season.episodes.len(), 2);
        assert_eq!(season.episodes[0].bvid, "BV1CtKQ6qE1G");
        assert_eq!(season.episodes[0].title, "1-复数入门");
        assert_eq!(season.episodes[0].duration_sec, 731);
        // duration may sit directly on the episode, not only in arc
        assert_eq!(season.episodes[1].duration_sec, 1024);
    }

    #[test]
    fn season_episodes_sort_by_pubdate_not_panel_order() {
        // Regression: 数学物理方法PowerPack's panel lists 2,1,0,3,4,… — the
        // content order is the upload order.
        let view = parse_view(&json!({
            "code": 0,
            "data": {
                "aid": 11, "desc": "d", "pages": [{"page": 1, "part": "p"}],
                "ugc_season": {
                    "id": 1, "title": "课程",
                    "sections": [
                        {"episodes": [
                            {"bvid": "BV2", "title": "2-希尔伯特空间", "arc": {"pubdate": 1782811242}},
                            {"bvid": "BV1", "title": "1-复数入门", "arc": {"pubdate": 1782728127}},
                            {"bvid": "BV0", "title": "0-介绍", "arc": {"pubdate": 1782726752}},
                            {"bvid": "BV3", "title": "3-傅立叶级数", "arc": {"pubdate": 1783399531}}
                        ]}
                    ]
                }
            }
        }).to_string()).expect("parses");
        let season = view.season.expect("season");
        let order: Vec<&str> = season
            .episodes
            .iter()
            .map(|ep| ep.bvid.as_str())
            .collect();
        assert_eq!(order, ["BV0", "BV1", "BV2", "BV3"]);
        // episodes without a pubdate sort last, never panic the plan
        let view = parse_view(&json!({
            "code": 0,
            "data": {
                "aid": 11, "desc": "d", "pages": [{"page": 1, "part": "p"}],
                "ugc_season": {
                    "id": 1, "title": "课程",
                    "sections": [{"episodes": [
                        {"bvid": "BVA", "title": "a"},
                        {"bvid": "BVB", "title": "b", "arc": {"pubdate": 100}}
                    ]}]
                }
            }
        }).to_string()).expect("parses");
        let season = view.season.expect("season");
        let order: Vec<&str> = season
            .episodes
            .iter()
            .map(|ep| ep.bvid.as_str())
            .collect();
        assert_eq!(order, ["BVB", "BVA"]);
    }

    #[test]
    fn parse_view_without_season_has_none() {
        let view = parse_view(&json!({
            "code": 0,
            "data": {"aid": 1, "desc": "d", "pages": [{"page": 1, "part": "p"}]}
        }).to_string()).expect("parses");
        assert!(view.season.is_none());
    }

    #[test]
    fn indexed_download_args_name_files_in_episode_order() {
        let dir = Path::new("/tmp/course");
        let args = indexed_args(dir, 3);
        let at = args.iter().position(|a| a == "-o").expect("output flag");
        assert_eq!(args[at + 1], "/tmp/course/p03 - %(title)s.%(ext)s");
    }

    #[test]
    fn search_keeps_video_rows_and_ignores_ads_and_tips() {
        let hits = parse_search(&json!({
            "code": 0,
            "data": {"result": [
                {"result_type": "tips", "data": [{"id": 1}]},
                {"result_type": "brand_ad", "data": [{"bvid": "BVad"}]},
                {"result_type": "video", "data": [
                    {"bvid": "BV1Ey4y147xn", "title": "《<em class=\"keyword\">线性代数</em>》",
                     "author": "框框老师课堂", "duration": "293:4", "play": 28077712,
                     "pic": "//i2.hdslb.com/a.jpg", "pubdate": 1617891782, "description": "d"},
                    {"title": "no bvid"}
                ]}
            ]}
        }).to_string()).expect("parses");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].bvid, "BV1Ey4y147xn");
        assert_eq!(hits[0].title, "《线性代数》");
        assert_eq!(hits[0].duration_sec, 293 * 60 + 4);
        assert_eq!(hits[0].play, 28_077_712);
    }

    #[test]
    fn search_reports_the_site_error_instead_of_an_empty_list() {
        let err = parse_search(r#"{"code":-400,"message":"请求错误"}"#).unwrap_err();
        assert!(err.contains("请求错误"), "{err}");
    }

    #[test]
    fn search_reads_the_saved_mobile_response() {
        let raw = include_str!("../tests/fixtures/bili_search.json");
        let hits = parse_search(raw).expect("fixture parses");
        assert_eq!(hits.len(), 3);
        assert!(hits[0].title.starts_with("《线性代数》4小时速成课"));
        assert_eq!(hits[1].bvid, "BV1d7wAzsE8V");
        assert_eq!(hits[1].duration_sec, 1752 * 60 + 1);
    }

    #[test]
    fn finds_textbook_hints_and_links_in_a_description() {
        let description = "本课程配套教材：《工程矩阵理论》第二版，周建华等编\n\
            参考书：矩阵论（程云鹏）\n\
            讲义下载：https://pan.example.com/s/abc123 ，提取码 1234\n\
            欢迎三连";
        let hints = textbook_hints(description);
        // The "讲义下载" line counts too: it names lecture notes.
        assert_eq!(hints.len(), 3);
        assert!(hints[0].contains("工程矩阵理论"));
        let links = links(description);
        assert_eq!(links, vec!["https://pan.example.com/s/abc123".to_string()]);
    }

    #[test]
    fn preview_carries_the_description_analysis() {
        let json = r#"{"_type":"video","title":"矩阵论","duration":100,
            "description":"教材：《矩阵论》\n资料：https://example.com/a.pdf"}"#;
        let preview = parse_preview(json).unwrap();
        assert!(preview.description.contains("矩阵论"));
        assert_eq!(preview.textbook_hints.len(), 1);
        assert_eq!(preview.links.len(), 1);
    }

    #[test]
    fn finds_cloud_drive_access_codes() {
        assert_eq!(
            access_codes("链接：https://pan.baidu.com/s/1abc 提取码：ab12"),
            vec!["ab12".to_string()]
        );
        assert_eq!(
            access_codes("https://pan.quark.cn/s/xyz?pwd=9k2m"),
            vec!["9k2m".to_string()]
        );
        assert!(access_codes("没有提取码").is_empty());
    }

    #[test]
    fn parses_a_single_video_preview() {
        let json = r#"{"_type":"video","title":"线性空间 第1讲","duration":3725.4}"#;
        let preview = parse_preview(json).unwrap();
        assert_eq!(preview.title, "线性空间 第1讲");
        assert_eq!(preview.episodes.len(), 1);
        assert_eq!(preview.episodes[0].index, 1);
        assert!((preview.episodes[0].duration_sec - 3725.4).abs() < 1e-6);
    }

    #[test]
    fn parses_a_playlist_preview() {
        let json = r#"{"_type":"playlist","title":"矩阵论 2022","entries":[
            {"playlist_index":1,"title":"第1讲","duration":3600},
            {"playlist_index":2,"title":"第2讲","duration":3000}
        ]}"#;
        let preview = parse_preview(json).unwrap();
        assert_eq!(preview.title, "矩阵论 2022");
        assert_eq!(preview.episodes.len(), 2);
        assert_eq!(preview.episodes[1].title, "第2讲");
    }

    #[test]
    fn progress_lines_yield_percentages() {
        assert_eq!(
            parse_progress("[download]  42.3% of  123.45MiB at 2.35MiB/s ETA 00:42"),
            Some(42.3)
        );
        assert_eq!(parse_progress("[download] 100% of 1.2GiB"), Some(100.0));
        assert_eq!(parse_progress("[info] Downloading"), None);
        assert_eq!(parse_progress("[download] Destination: /tmp/x.mp4"), None);
    }

    #[test]
    fn sanitizes_folder_names() {
        assert_eq!(sanitize_folder("矩阵论: 第1讲"), "矩阵论  第1讲");
        assert_eq!(sanitize_folder("  ../etc/passwd  "), "etc passwd");
        assert_eq!(sanitize_folder(""), "bilibili-course");
        assert!(sanitize_folder(&"很".repeat(200)).chars().count() <= 60);
    }

    #[test]
    fn converts_srt_cues_and_folds_repeats() {
        let srt = "1\n00:00:01,000 --> 00:00:03,000\n<i>线性空间</i>\n\n\
                   2\n00:00:03,000 --> 00:00:05,500\n线性空间\n\n\
                   3\n00:00:05,500 --> 00:00:07,000\n的定义\n";
        let segments = srt_to_segments(srt);
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].start, 1.0);
        assert_eq!(segments[0].end, 5.5);
        assert_eq!(segments[0].text, "线性空间");
        assert_eq!(segments[1].text, "的定义");
        assert_eq!(segments[1].end, 7.0);
    }

    #[test]
    fn writes_transcripts_for_each_episode() {
        let dir = tempfile::tempdir().unwrap();
        let srt = "1\n00:00:00,000 --> 00:00:02,000\n第一讲\n";
        std::fs::write(dir.path().join("p01 - 第一讲.zh-Hans.srt"), srt).unwrap();
        std::fs::write(dir.path().join("p02 - 第二讲.srt"), srt).unwrap();
        assert_eq!(convert_subtitles(dir.path()).unwrap(), 2);
        let first = dir.path().join("transcripts/p01_result.json");
        let raw = std::fs::read_to_string(&first).unwrap();
        let parsed: crate::transcript::Transcript = crate::transcript::Transcript::from_json(&raw).unwrap();
        assert_eq!(parsed.segments.len(), 1);
        assert_eq!(parsed.segments[0].text, "第一讲");
    }

    #[test]
    fn prefers_chinese_subtitles_over_english_for_one_episode() {
        let dir = tempfile::tempdir().unwrap();
        let zh = "1\n00:00:00,000 --> 00:00:02,000\n中文一句\n";
        let en = "1\n00:00:00,000 --> 00:00:02,000\nAn English line\n";
        // Write English first: the Chinese file must still win.
        std::fs::write(dir.path().join("p01 - lecture.en.srt"), en).unwrap();
        std::fs::write(dir.path().join("p01 - lecture.zh-Hans.srt"), zh).unwrap();
        assert_eq!(convert_subtitles(dir.path()).unwrap(), 1);
        let raw = std::fs::read_to_string(dir.path().join("transcripts/p01_result.json")).unwrap();
        assert!(raw.contains("中文一句"), "got {raw}");
        assert!(!raw.contains("An English line"));
    }

    #[test]
    fn download_args_keep_every_part_of_a_series() {
        let dir = Path::new("/tmp/course");
        let series = download_args(dir, true);
        assert!(!series.iter().any(|a| a == "--no-playlist"), "{series:?}");
        assert!(series.iter().any(|a| a.contains("p%(playlist_index)02d")));

        let single = download_args(dir, false);
        assert!(single.iter().any(|a| a == "--no-playlist"), "{single:?}");
        assert!(single.iter().any(|a| a.contains("p01 - %(title)s")));
    }

    #[test]
    fn bvid_of_handles_urls_with_a_part_and_tracking_tail() {
        let url = "https://www.bilibili.com/video/BV1RB421672Q/?p=1&spm_id_from=333.337";
        assert_eq!(bvid_of(url).as_deref(), Some("BV1RB421672Q"));
        assert_eq!(bvid_of("https://www.bilibili.com/video/av123"), None);
    }

    #[test]
    fn parse_view_reads_the_parts_and_the_description() {
        let json = r#"{"code":0,"data":{"aid":1350204475,"desc":"参考教材《无线通信基础》",
            "pages":[{"page":1,"part":"time representation","duration":6671},
                     {"page":2,"part":"fading and diversity","duration":7137}]}}"#;
        let view = parse_view(json).unwrap();
        assert_eq!(view.aid, 1350204475);
        assert_eq!(view.pages.len(), 2);
        assert_eq!(view.pages[1].index, 2);
        assert_eq!(view.pages[1].title, "fading and diversity");
        assert_eq!(view.pages[1].duration_sec, 7137.0);
        assert!(view.description.contains("无线通信基础"));
    }

    #[test]
    fn parse_view_reports_api_errors() {
        let json = r#"{"code":-404,"message":"啥都木有"}"#;
        let error = parse_view(json).unwrap_err();
        assert!(error.contains("啥都木有"), "{error}");
    }

    #[test]
    fn parse_comments_includes_the_replies() {
        let json = r#"{"code":0,"data":{"replies":[
            {"content":{"message":"有教材吗"},
             "replies":[{"content":{"message":"教材是《无线通信基础》\n第二版"}}]},
            {"content":{"message":"太强了"}}]}}"#;
        let messages = parse_comment_messages(json);
        assert_eq!(messages.len(), 3);
        assert!(messages[1].contains("无线通信基础"));
        assert!(!messages[1].contains('\n'));
    }

    #[test]
    fn merge_web_info_fills_titles_and_scans_comments_for_clues() {
        let mut preview = Preview {
            title: "无线通信".to_string(),
            episodes: vec![PreviewEpisode { index: 1, title: String::new(), duration_sec: 0.0 }],
            description: String::new(),
            textbook_hints: Vec::new(),
            links: Vec::new(),
            access_codes: Vec::new(),
            comments_scanned: 0,
            series: false,
       
            season: None,
        };
        let view = VideoView {
            aid: 1,
            description: "课程简介".to_string(),
            season: None,
            pages: (1..=10)
                .map(|n| PreviewEpisode { index: n, title: format!("part {n}"), duration_sec: 3600.0 })
                .collect(),
        };
        let comments = vec![
            "求教材《无线通信基础》".to_string(),
            "讲义在这里 https://example.com/book.pdf 提取码：ab12".to_string(),
        ];
        merge_web_info(&mut preview, &view, &comments);
        assert_eq!(preview.episodes.len(), 10);
        assert_eq!(preview.episodes[4].title, "part 5");
        assert!(preview.series);
        assert_eq!(preview.comments_scanned, 2);
        assert!(preview.textbook_hints.iter().any(|h| h.contains("无线通信基础")));
        assert!(preview.links.iter().any(|l| l.contains("example.com/book.pdf")));
        assert!(preview.access_codes.iter().any(|c| c == "ab12"));
    }

    #[test]
    fn rolling_auto_captions_do_not_repeat_the_previous_sentence() {
        let srt = "1\n00:00:00,080 --> 00:00:02,000\nright okay good so um\n\n\
2\n00:00:02,000 --> 00:00:04,000\nright okay good so um so the third part\n\n\
3\n00:00:04,000 --> 00:00:06,000\nright okay good so um so the third part of the module\n";
        let segments = srt_to_segments(srt);
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0].text, "right okay good so um");
        assert_eq!(segments[1].text, "so the third part");
        assert_eq!(segments[2].text, "of the module");
        assert_eq!(segments[2].end, 6.0);
    }
}
