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

/// Arguments for `yt-dlp` when downloading a course (without the URL).
///
/// `--no-playlist` must only be used for single videos: keeping it on a
/// multi-part series makes yt-dlp stop after the first part.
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

/// What the Bilibili web API tells us about a video: its numeric id (needed for
/// the comment endpoint), the full description and the parts of a multi-P video.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoView {
    pub aid: u64,
    pub description: String,
    pub pages: Vec<PreviewEpisode>,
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

fn bili_client() -> Result<reqwest::Client, String> {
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
    mut on_progress: impl FnMut(f64),
) -> Result<(), String> {
    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("已取消".to_string());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("无法创建目录 {}：{e}", dir.display()))?;
    let mut child = Command::new(YTDLP)
        .args(download_args(dir, playlist))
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
mod tests {
    use super::*;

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
        };
        let view = VideoView {
            aid: 1,
            description: "课程简介".to_string(),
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
