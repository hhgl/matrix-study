//! Imports an open-courseware (OCW) course page: the page lists lecture
//! handouts as PDF links and lectures as separate pages. Handouts are
//! downloaded, merged into one `textbook.pdf`, and turned into a chapter tree
//! where every handout points at the page it starts on.

use std::path::{Path, PathBuf};

use crate::models::{Chapter, Index, Section, TextbookInfo};

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Handout {
    pub label: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Lecture {
    pub title: String,
    pub page_url: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OcwCourse {
    pub title: String,
    pub instructor: String,
    pub handouts: Vec<Handout>,
    pub lectures: Vec<Lecture>,
    pub source_url: String,
}

/// Text that has been folded down to a single line of visible characters.
fn visible_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    let unescaped = out
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&nbsp;", " ")
        .replace("&#8211;", "-")
        .replace("&#8217;", "'");
    unescaped.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn origin(page_url: &str) -> &str {
    match page_url.find("://") {
        Some(index) => {
            let rest = &page_url[index + 3..];
            let host_end = rest.find('/').unwrap_or(rest.len());
            &page_url[..index + 3 + host_end]
        }
        None => page_url,
    }
}

/// First non-empty text node that follows `label`, skipping markup.
fn text_after_label(html: &str, label: &str) -> String {
    let Some(index) = html.find(label) else {
        return String::new();
    };
    let tail = &html[index + label.len()..];
    let mut in_tag = false;
    let mut buffer = String::new();
    let mut scanned = 0usize;
    for ch in tail.chars() {
        scanned += ch.len_utf8();
        if scanned > 4000 {
            break;
        }
        match ch {
            '<' => {
                in_tag = true;
                if !buffer.trim().is_empty() {
                    return visible_text(&buffer);
                }
                buffer.clear();
            }
            '>' => in_tag = false,
            c if !in_tag => buffer.push(c),
            _ => {}
        }
    }
    if buffer.trim().is_empty() { String::new() } else { visible_text(&buffer) }
}

fn absolute_url(page_url: &str, href: &str) -> String {
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_string();
    }
    if let Some(rest) = href.strip_prefix("//") {
        let scheme = page_url.split("://").next().unwrap_or("https");
        return format!("{scheme}://{rest}");
    }
    let origin = origin(page_url);
    if href.starts_with('/') {
        return format!("{origin}{href}");
    }
    format!("{origin}/{href}")
}

fn handout_label(url: &str) -> String {
    let file = url.split(['?', '#']).next().unwrap_or(url).rsplit('/').next().unwrap_or("");
    let stem = file.strip_suffix(".pdf").or_else(|| file.strip_suffix(".PDF")).unwrap_or(file);
    let lower = stem.to_ascii_lowercase();
    if lower.contains("syllabus") {
        return "Syllabus".to_string();
    }
    if let Ok(number) = stem.parse::<u32>() {
        // `2.pdf` follows the syllabus, so it is the first real handout.
        return format!("Handout {}", number.saturating_sub(1));
    }
    if stem.is_empty() { "Handout".to_string() } else { stem.to_string() }
}

/// Parses the course page. `page_url` is needed to resolve relative links.
pub fn parse_course(html: &str, page_url: &str) -> Result<OcwCourse, String> {
    let title_tag = html
        .split("<title>")
        .nth(1)
        .and_then(|rest| rest.split("</title>").next())
        .map(visible_text)
        .unwrap_or_default();
    let title = title_tag
        .split(" | ")
        .next()
        .unwrap_or(&title_tag)
        .split(" - ")
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if title.is_empty() {
        return Err("没有在页面里找到课程名称".to_string());
    }

    let instructor = text_after_label(html, "授課教師");

    let mut handouts: Vec<Handout> = Vec::new();
    // Each handout sits in a table row whose first cell names the section it
    // covers, e.g. "Section 6 The Law of Large Numbers"; the PDF name alone is
    // meaningless ("2.pdf"), so prefer the row's text.
    for row in html.split("<tr").skip(1) {
        let row_html = row.split("</tr>").next().unwrap_or("");
        let row_html = row_html.split_once('>').map(|(_, rest)| rest).unwrap_or(row_html);
        let Some(href) = row_html
            .split("href=\"")
            .nth(1)
            .map(|rest| rest.split('"').next().unwrap_or(""))
        else {
            continue;
        };
        if !href.to_ascii_lowercase().ends_with(".pdf") {
            continue;
        }
        let url = absolute_url(page_url, &href.replace("&amp;", "&"));
        if handouts.iter().any(|existing| existing.url == url) {
            continue;
        }
        let label = row_html
            .split("<td")
            .nth(1)
            // `rest` starts right after `<td`, so the first `>` ends the cell's
            // own attributes (`<td style="…">`).
            .map(|rest| {
                let cell = rest.split("</td>").next().unwrap_or("");
                match cell.find('>') {
                    Some(end) => &cell[end + 1..],
                    None => cell,
                }
            })
            .map(visible_text)
            .unwrap_or_default();
        let label = if label.is_empty() { handout_label(&url) } else { label };
        handouts.push(Handout { label, url });
    }
    if handouts.is_empty() {
        // Pages that only expose a flat list of PDF links (no section table).
        for piece in html.split("href=\"").skip(1) {
            let href = piece.split('"').next().unwrap_or("");
            if !href.to_ascii_lowercase().ends_with(".pdf") {
                continue;
            }
            let url = absolute_url(page_url, &href.replace("&amp;", "&"));
            if handouts.iter().any(|existing| existing.url == url) {
                continue;
            }
            handouts.push(Handout { label: handout_label(&url), url });
        }
    }

    let mut lectures: Vec<Lecture> = Vec::new();
    for row in html.split("<tr").skip(1) {
        let row_html = row.split("</tr>").next().unwrap_or("");
        // `split("<tr")` leaves the opening tag's own attributes in front.
        let row_html = row_html.split_once('>').map(|(_, rest)| rest).unwrap_or(row_html);
        if !row_html.contains("線上觀看") && !row_html.contains("线上观看") {
            continue;
        }
        let page_url_part = row_html
            .split("href=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap_or("");
        if page_url_part.is_empty() {
            continue;
        }
        let text = visible_text(row_html);
        let title = text
            .split("線上觀看")
            .next()
            .unwrap_or(&text)
            .split("线上观看")
            .next()
            .unwrap_or(&text)
            .trim()
            .to_string();
        let resolved = absolute_url(page_url, &page_url_part.replace("&amp;", "&"));
        if lectures.iter().any(|existing| existing.page_url == resolved) {
            continue;
        }
        lectures.push(Lecture { title, page_url: resolved });
    }

    if handouts.is_empty() && lectures.is_empty() {
        return Err("这个页面里既没有讲义 PDF，也没有课程影音链接".to_string());
    }

    Ok(OcwCourse {
        title,
        instructor,
        handouts,
        lectures,
        source_url: page_url.to_string(),
    })
}

/// Number of pages in each merged input, in input order.
pub fn merge_pdfs(inputs: &[PathBuf], labels: &[String], output: &Path) -> Result<Vec<usize>, String> {
    use lopdf::{Dictionary, Document, Object};

    let mut merged = Document::with_version("1.5");
    let mut next_id: u32 = 1;
    let mut page_ids: Vec<lopdf::ObjectId> = Vec::new();
    let mut spans: Vec<usize> = Vec::new();

    for input in inputs {
        let mut doc = Document::load(input).map_err(|e| format!("无法读取 {}：{e}", input.display()))?;
        doc.renumber_objects_with(next_id);
        next_id = doc.max_id + 1;
        let pages = doc.get_pages();
        spans.push(pages.len());
        for (_, page_id) in pages {
            page_ids.push(page_id);
        }
        for (id, object) in doc.objects {
            merged.objects.insert(id, object);
        }
    }

    merged.max_id = next_id;
    let pages_id = merged.new_object_id();
    for page_id in &page_ids {
        if let Ok(Object::Dictionary(page)) = merged.get_object_mut(*page_id) {
            page.set("Parent", pages_id);
        }
    }
    let count = page_ids.len() as i64;
    merged.objects.insert(
        pages_id,
        Object::Dictionary(Dictionary::from_iter([
            ("Type", Object::Name(b"Pages".to_vec())),
            ("Kids", Object::Array(page_ids.iter().map(|id| Object::Reference(*id)).collect())),
            ("Count", Object::Integer(count)),
        ])),
    );

    // Bookmark each handout so the PDF reader's outline mirrors the lectures.
    let mut outlines: Vec<Object> = Vec::new();
    let mut offset = 0usize;
    for (input, label) in inputs.iter().zip(labels.iter()) {
        let _ = input;
        if offset < page_ids.len() {
            outlines.push(Object::Dictionary(Dictionary::from_iter([
                ("Title", Object::string_literal(label.clone())),
                ("Parent", Object::Reference(pages_id)),
                ("Dest", Object::Array(vec![
                    Object::Reference(page_ids[offset]),
                    Object::Name(b"Fit".to_vec()),
                ])),
            ])));
        }
        offset += spans.get(outlines.len().saturating_sub(1)).copied().unwrap_or(1);
    }
    if !outlines.is_empty() {
        let outline_ids: Vec<lopdf::ObjectId> =
            outlines.into_iter().map(|object| merged.add_object(object)).collect();
        let outlines_id = merged.new_object_id();
        merged.objects.insert(
            outlines_id,
            Object::Dictionary(Dictionary::from_iter([
                ("Type", Object::Name(b"Outlines".to_vec())),
                ("First", Object::Reference(outline_ids[0])),
            ])),
        );
        let catalog_id = merged.new_object_id();
        merged.objects.insert(
            catalog_id,
            Object::Dictionary(Dictionary::from_iter([
                ("Type", Object::Name(b"Catalog".to_vec())),
                ("Pages", Object::Reference(pages_id)),
                ("Outlines", Object::Reference(outlines_id)),
            ])),
        );
        merged.trailer.set("Root", catalog_id);
    } else {
        let catalog_id = merged.new_object_id();
        merged.objects.insert(
            catalog_id,
            Object::Dictionary(Dictionary::from_iter([
                ("Type", Object::Name(b"Catalog".to_vec())),
                ("Pages", Object::Reference(pages_id)),
            ])),
        );
        merged.trailer.set("Root", catalog_id);
    }
    merged
        .save(output)
        .map_err(|e| format!("无法写入 {}：{e}", output.display()))?;
    Ok(spans)
}

/// Builds a PDF-only index: one chapter that lists every handout and the page
/// it starts on, so clicking a row flips the textbook to that page.
pub fn build_index(course: &OcwCourse, spans: &[usize]) -> Index {
    let mut sections = Vec::new();
    let mut page = 1i64;
    for (index, handout) in course.handouts.iter().enumerate() {
        sections.push(Section {
            number: format!("0.{}", index + 1),
            title: handout.label.clone(),
            book_page: page,
            pdf_page: page,
            pages: Default::default(),
        });
        if let Some(count) = spans.get(index) {
            page += *count as i64;
        }
    }
    Index {
        textbook: TextbookInfo {
            title: course.title.clone(),
            author: course.instructor.clone(),
            pdf_file: "textbook.pdf".to_string(),
            page_offset: 0,
        },
        textbooks: Vec::new(),
        chapters: vec![Chapter {
            number: String::new(),
            title: "課程講義".to_string(),
            sections,
        }],
        episodes: Vec::new(),
        supplements: Vec::new(),
    }
}

/// Pulls the YouTube video id out of a lecture page. OCW pages often only put
/// the link in the meta description, so we scan the raw HTML.
pub fn youtube_id(html: &str) -> Option<String> {
    let take_id = |rest: &str| -> Option<String> {
        let id: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if id.len() >= 6 { Some(id) } else { None }
    };
    for pattern in ["youtu.be/", "/embed/", "youtube.com/watch?v=", "youtube.com/v/"] {
        if let Some(index) = html.find(pattern) {
            if let Some(id) = take_id(&html[index + pattern.len()..]) {
                return Some(id);
            }
        }
    }
    None
}

/// Downloads one lecture with `yt-dlp` into `dest_dir` as `pNN - title.mp4`.
/// The transcribe helper lives in the repo; the app writes it next to the
/// temp files so no Python package of ours has to be importable from the app.
const TRANSCRIBE_SCRIPT: &str = include_str!("../../../scripts/transcribe_dir.py");

/// Model used for local transcription when a course ships no subtitles.
pub const TRANSCRIBE_MODEL: &str = "mlx-community/whisper-large-v3-turbo";

/// Python interpreter that has `mlx-whisper` installed: `MATRIXSTUDY_PYTHON`
/// wins, then `~/.venvs/whisper`, then the system interpreter.
pub fn whisper_python() -> Option<std::path::PathBuf> {
    if let Ok(path) = std::env::var("MATRIXSTUDY_PYTHON") {
        let path = std::path::PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    let home = dirs::home_dir()?;
    for candidate in [".venvs/whisper/bin/python", ".venvs/whisper/bin/python3"] {
        let path = home.join(candidate);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

/// Transcribes every video of `dir` that has no transcript yet, calling
/// `on_event` for every progress line the helper prints.
pub fn transcribe_videos(
    python: &std::path::Path,
    dir: &std::path::Path,
    only: &[String],
    language: &str,
    model: &str,
    cancel: &std::sync::atomic::AtomicBool,
    mut on_event: impl FnMut(&str),
) -> Result<usize, String> {
    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("已取消".to_string());
    }
    let script = std::env::temp_dir().join("matrixstudy-transcribe.py");
    std::fs::write(&script, TRANSCRIBE_SCRIPT).map_err(|e| format!("无法写入转录脚本：{e}"))?;
    let mut command = std::process::Command::new(python);
    command
        .arg(&script)
        .arg(dir)
        .arg("--model")
        .arg(model)
        .arg("--language")
        .arg(language)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    if !only.is_empty() {
        command.arg("--only").arg(only.join(","));
    }
    let mut child = command.spawn().map_err(|e| format!("无法启动转录：{e}"))?;
    let stdout = child.stdout.take().ok_or_else(|| "无法读取转录输出".to_string())?;
    let mut done = 0usize;
    use std::io::BufRead;
    for line in std::io::BufReader::new(stdout).lines() {
        let Ok(line) = line else { continue };
        if line.trim().is_empty() {
            continue;
        }
        if line.contains("\"done\"") {
            done += 1;
        }
        on_event(&line);
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            let _ = child.kill();
            return Err("已取消".to_string());
        }
    }
    let status = child.wait().map_err(|e| format!("等待转录失败：{e}"))?;
    if !status.success() {
        return Err(format!("转录失败（退出码 {:?}）", status.code()));
    }
    Ok(done)
}

/// `{"done": "p03", "segments": 812}` → ("p03", 812).
pub fn parse_transcribe_progress(line: &str) -> Option<(String, Option<usize>)> {
    let value: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    for key in ["done", "skip"] {
        if let Some(prefix) = value.get(key).and_then(|value| value.as_str()) {
            let count = value
                .get("segments")
                .and_then(|value| value.as_u64())
                .map(|value| value as usize);
            return Some((prefix.to_string(), count));
        }
    }
    None
}

pub fn download_video(
    youtube_id: &str,
    dest_dir: &Path,
    index: usize,
    proxy: Option<&str>,
) -> Result<Option<std::path::PathBuf>, String> {
    std::fs::create_dir_all(dest_dir).map_err(|e| format!("无法创建目录：{e}"))?;
    let template = format!("p{index:02} - %(title)s.%(ext)s");
    let mut command = std::process::Command::new("yt-dlp");
    command
        .arg("-f")
        .arg("bv*+ba/b")
        .arg("--merge-output-format")
        .arg("mp4")
        .arg("--no-playlist")
        .arg("--no-warnings")
        .arg("--write-subs")
        .arg("--write-auto-subs")
        .arg("--sub-langs")
        .arg("zh-Hans,zh-CN,zh,en,en-US")
        .arg("--convert-subs")
        .arg("srt")
        .arg("-o")
        .arg(dest_dir.join(template))
        .arg(format!("https://youtu.be/{youtube_id}"));
    if let Some(proxy) = proxy.map(str::trim).filter(|value| !value.is_empty()) {
        command.arg("--proxy").arg(proxy);
    }
    let output = command
        .output()
        .map_err(|e| format!("无法运行 yt-dlp（请先安装）：{e}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        return Err(format!("下载视频失败：{}", detail.lines().last().unwrap_or("")));
    }
    let prefix = format!("p{index:02} - ");
    let found = std::fs::read_dir(dest_dir)
        .map_err(|e| format!("无法读取课程目录：{e}"))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .map(|name| name.starts_with(&prefix) && name.ends_with(".mp4"))
                .unwrap_or(false)
        });
    Ok(found)
}

/// Index with both the handout chapter and one section per downloaded lecture.
/// One downloaded lecture: display title, video file name, length, and the
/// transcript written by `bilibili::convert_subtitles` (empty when absent).
pub struct LectureVideo {
    pub title: String,
    pub file: String,
    pub duration_sec: f64,
    pub transcript_file: String,
}

pub fn build_index_with_episodes(
    course: &OcwCourse,
    spans: &[usize],
    lectures: &[LectureVideo],
) -> Index {
    use crate::models::{Episode, Segment};

    let mut index = build_index(course, spans);
    if lectures.is_empty() {
        return index;
    }
    let mut starts = Vec::new();
    let mut page = 1i64;
    for count in spans {
        starts.push(page);
        page += *count as i64;
    }

    // Lectures are not a second tree of their own: each lecture belongs to the
    // handout it covers, so the tree stays a pure handout outline and clicking
    // a handout plays the matching lecture.
    let mut episodes = Vec::new();
    for (position, lecture) in lectures.iter().enumerate() {
        let title = &lecture.title;
        let file = &lecture.file;
        let duration = &lecture.duration_sec;
        let handout = (position + 1).min(starts.len().saturating_sub(1));
        let pdf_page = starts.get(handout).copied().unwrap_or(1);
        let number = format!("0.{}", handout + 1);
        episodes.push(Episode {
            id: format!("p{:02}", position + 1),
            title: title.clone(),
            video_file: file.clone(),
            transcript_file: lecture.transcript_file.clone(),
            duration_sec: *duration,
            segments: vec![Segment {
                section: number,
                video_start: 0.0,
                video_end: *duration,
                book_page: pdf_page,
                pdf_page,
                pages: Default::default(),
                summary: String::new(),
                confidence: "auto".to_string(),
                evidence: String::new(),
            }],
            kind: String::new(),
        });
    }
    index.episodes = episodes;
    index
}

const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
     (KHTML, like Gecko) Chrome/122.0 Safari/537.36";

fn client(proxy: Option<&str>) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .redirect(reqwest::redirect::Policy::limited(10))
        .timeout(std::time::Duration::from_secs(90));
    if let Some(proxy) = proxy.map(str::trim).filter(|value| !value.is_empty()) {
        builder = builder
            .proxy(reqwest::Proxy::all(proxy).map_err(|e| format!("代理地址无效：{e}"))?);
    }
    builder.build().map_err(|e| format!("无法创建下载器：{e}"))
}

/// Downloads the course page HTML, through `proxy` when one is given because
/// campus OCW sites are often unreachable from mainland networks.
pub async fn fetch_page(url: &str, proxy: Option<&str>) -> Result<String, String> {
    let response = client(proxy)?
        .get(url)
        .send()
        .await
        .map_err(|e| format!("无法打开课程页：{e}"))?;
    if !response.status().is_success() {
        return Err(format!("课程页返回 {}", response.status()));
    }
    response.text().await.map_err(|e| format!("无法读取课程页：{e}"))
}

/// Folder title for an import: the explicit request, else the page title.
pub fn target_title(page: &OcwCourse, requested: Option<&str>) -> String {
    requested
        .map(|title| title.trim().to_string())
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| page.title.clone())
}

/// Downloads the handouts of `page` into `<dir>/handouts`, resolves their
/// display names and merges them into `<dir>/textbook.pdf`.
///
/// This is exactly what the UI import runs before touching videos, so an
/// integration test can drive it against a local HTTP server.
pub async fn import_handouts(
    page: OcwCourse,
    dir: &Path,
    proxy: Option<&str>,
    cancel: &std::sync::atomic::AtomicBool,
    progress: &mut (dyn FnMut(usize, usize, &str) + Send),
) -> Result<(OcwCourse, Vec<usize>), String> {
    use std::sync::atomic::Ordering;
    let handouts_dir = dir.join("handouts");
    let total = page.handouts.len();
    let mut downloaded: Vec<Handout> = Vec::new();
    let mut paths = Vec::new();
    let mut labels = Vec::new();
    for (index, handout) in page.handouts.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            return Err("已取消：已下载的讲义会保留".to_string());
        }
        let file = format!(
            "{:02}-{}.pdf",
            index + 1,
            handout.label.replace(' ', "-").replace('/', "-")
        );
        let path = handouts_dir.join(file);
        if download_pdf(&handout.url, &path, proxy).await? {
            downloaded.push(handout.clone());
            paths.push(path);
            labels.push(handout.label.clone());
        }
        progress(index + 1, total, &handout.label);
    }
    if paths.is_empty() {
        return Err("一份讲义都没能下载下来，请检查代理或页面链接".to_string());
    }
    // Handout names: labels.json > course-page table > PDF bookmark > file name.
    let labels = resolved_labels(dir, &labels, &paths);
    for (handout, label) in downloaded.iter_mut().zip(labels.iter()) {
        handout.label = label.clone();
    }
    let spans = merge_pdfs(&paths, &labels, &dir.join("textbook.pdf"))?;
    Ok((
        OcwCourse {
            handouts: downloaded,
            ..page
        },
        spans,
    ))
}

pub async fn download_pdf(url: &str, dest: &Path, proxy: Option<&str>) -> Result<bool, String> {
    let response = client(proxy)?
        .get(url)
        .send()
        .await
        .map_err(|e| format!("下载失败：{e}"))?;
    if !response.status().is_success() {
        return Ok(false);
    }
    let bytes = response.bytes().await.map_err(|e| format!("下载中断：{e}"))?;
    if !crate::textbook::looks_like_pdf(&bytes) {
        return Ok(false);
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("无法创建目录：{e}"))?;
    }
    std::fs::write(dest, &bytes).map_err(|e| format!("无法保存 {}：{e}", dest.display()))?;
    Ok(true)
}

/// Labels we invent from file names (`2.pdf` -> `Handout 1`) are placeholders:
/// anything a human wrote (the course page table, `labels.json`, a PDF
/// bookmark) is better.
pub fn is_generic_handout_label(label: &str) -> bool {
    let trimmed = label.trim();
    trimmed == "Handout"
        || trimmed
            .strip_prefix("Handout ")
            .map(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
            .unwrap_or(false)
}

/// Parses `{"labels": [...]}` or a bare array; blank entries are ignored.
pub fn parse_labels(json: &str) -> Option<Vec<String>> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let array = match value.get("labels").and_then(|labels| labels.as_array()) {
        Some(array) => array.clone(),
        None => value.as_array()?.clone(),
    };
    let labels: Vec<String> = array
        .iter()
        .map(|item| item.as_str().unwrap_or("").trim().to_string())
        .collect();
    if labels.is_empty() {
        None
    } else {
        Some(labels)
    }
}

/// Reads the hand-editable override table: `data/labels.json`, then
/// `<course>/labels.json`.
pub fn read_labels(course_dir: &std::path::Path) -> Option<Vec<String>> {
    let candidates = [
        course_dir.join("data").join("labels.json"),
        course_dir.join("labels.json"),
    ];
    candidates
        .iter()
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .find_map(|text| parse_labels(&text))
}

/// First bookmark title of a PDF, used when the course page has no table.
pub fn pdf_bookmark_title(path: &std::path::Path) -> Option<String> {
    let doc = lopdf::Document::load(path).ok()?;
    let toc = doc.get_toc().ok()?;
    toc.toc
        .iter()
        .map(|entry| entry.title.trim().to_string())
        .find(|title| !title.is_empty())
}

/// Display labels for handouts, in priority order: `labels.json` override,
/// name from the course page table, PDF bookmark, file-name fallback.
pub fn resolved_labels(
    course_dir: &std::path::Path,
    labels: &[String],
    files: &[std::path::PathBuf],
) -> Vec<String> {
    let overrides = read_labels(course_dir);
    labels
        .iter()
        .enumerate()
        .map(|(index, label)| {
            if let Some(name) = overrides
                .as_ref()
                .and_then(|names| names.get(index))
                .map(|name| name.trim())
                .filter(|name| !name.is_empty())
            {
                return name.to_string();
            }
            if !is_generic_handout_label(label) {
                return label.clone();
            }
            files
                .get(index)
                .and_then(|file| pdf_bookmark_title(file))
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| label.clone())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "https://ocw.nycu.edu.tw/?post_type=course_page&p=109147";

    fn fixture() -> String {
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/ocw_course.html"))
            .expect("fixture")
    }

    #[test]
    fn parses_title_instructor_handouts_and_lectures() {
        let course = parse_course(&fixture(), PAGE).unwrap();
        assert_eq!(
            course.title,
            "通訊高等機率 Advanced Probability for Communications",
            "title = {:?}",
            course.title
        );
        assert!(course.instructor.contains("陳伯寧"), "instructor = {}", course.instructor);
        assert_eq!(course.handouts.len(), 17);
        assert_eq!(course.handouts[0].label, "Syllabus");
        assert_eq!(course.handouts[1].label, "Handout 1");
        assert!(course.handouts[0].url.ends_with("/Handout/1-syllabus20.pdf"));
        assert_eq!(course.lectures.len(), 14);
        assert!(
            course.lectures[0].title.starts_with("Lec01 The Law of Large Numbers"),
            "first lecture = {:?}",
            course.lectures[0].title
        );
        assert_eq!(
            course.lectures[0].page_url,
            "https://ocw.nycu.edu.tw/?post_type=course_page&p=109177"
        );
    }

    #[test]
    fn reads_transcription_progress_lines() {
        assert_eq!(
            parse_transcribe_progress("{\"done\": \"p03\", \"segments\": 812}"),
            Some(("p03".to_string(), Some(812)))
        );
        assert_eq!(
            parse_transcribe_progress("{\"skip\": \"p01\"}"),
            Some(("p01".to_string(), None))
        );
        assert_eq!(parse_transcribe_progress("{\"error\": \"p02\", \"detail\": \"x\"}"), None);
        assert_eq!(parse_transcribe_progress("noise"), None);
    }

    #[test]
    fn finds_the_youtube_id_on_a_lecture_page() {
        let html = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/ocw_lecture.html"
        ))
        .expect("fixture");
        assert_eq!(youtube_id(&html).as_deref(), Some("4ek1XlEBids"));
        assert_eq!(youtube_id("<p>no video here</p>"), None);
        assert_eq!(
            youtube_id("<a href=\"https://www.youtube.com/watch?v=abcdef12345&t=3\">x</a>").as_deref(),
            Some("abcdef12345")
        );
        assert_eq!(youtube_id("<iframe src=\"//www.youtube.com/embed/ZYXWVU1234\"></iframe>").as_deref(), Some("ZYXWVU1234"));
    }

    #[test]
    fn lecture_episodes_cover_the_handout_pages() {
        let course = parse_course(&fixture(), PAGE).unwrap();
        let spans = vec![1usize, 40, 80, 40];
        let hands = OcwCourse {
            handouts: course.handouts.iter().take(4).cloned().collect(),
            ..course
        };
        let lectures = vec![
            LectureVideo {
                title: "Lec01 The Law of Large Numbers".to_string(),
                file: "p01 - Lec01.mp4".to_string(),
                duration_sec: 7674.0,
                transcript_file: "p01_result.json".to_string(),
            },
            LectureVideo {
                title: "Lec02 Borel-Cantelli".to_string(),
                file: "p02 - Lec02.mp4".to_string(),
                duration_sec: 7000.0,
                transcript_file: String::new(),
            },
        ];
        let index = build_index_with_episodes(&hands, &spans, &lectures);
        assert_eq!(index.chapters.len(), 1, "the tree is handout-only");
        assert_eq!(
            index.episodes[0].segments[0].section, "0.2",
            "the first lecture covers the first handout"
        );
        assert_eq!(index.episodes.len(), 2);
        assert_eq!(index.episodes[0].video_file, "p01 - Lec01.mp4");
        assert_eq!(index.episodes[1].duration_sec, 7000.0);
        assert_eq!(index.episodes[0].transcript_file, "p01_result.json");
        assert!(index.episodes[1].transcript_file.is_empty());
        let section = index
            .chapters
            .iter()
            .flat_map(|chapter| chapter.sections.iter())
            .find(|section| section.number == "0.3")
            .expect("lecture section");
        assert_eq!(section.pdf_page, 42, "the 3rd handout starts after syllabus + handout 1");
        let segment = &index.episodes[1].segments[0];
        assert_eq!(segment.video_end, 7000.0);
        assert_eq!(segment.pdf_page, 42);
    }

    #[test]
    fn prefers_the_section_name_from_the_handout_table() {
        let html = r#"<html><title>Course</title><body>
            <table><tbody>
            <tr><td><span class="text">Syllabus</span></td>
                <td><a href="https://video.ocw.nycu.edu.tw/pub/x/1-syllabus20.pdf">PDF</a></td></tr>
            <tr><td><span class="text">Section 6 The Law of Large Numbers</span></td>
                <td><a href="https://video.ocw.nycu.edu.tw/pub/x/2.pdf">PDF</a></td></tr>
            </tbody></table></body></html>"#;
        let course = parse_course(html, PAGE).unwrap();
        assert_eq!(course.handouts.len(), 2);
        assert_eq!(course.handouts[0].label, "Syllabus");
        assert_eq!(
            course.handouts[1].label,
            "Section 6 The Law of Large Numbers"
        );
    }

    #[test]
    fn rejects_pages_without_material() {
        let error = parse_course("<html><title>Nothing</title><body>hello</body></html>", PAGE)
            .unwrap_err();
        assert!(error.contains("没有"));
    }

    #[test]
    fn resolves_relative_links() {
        assert_eq!(
            absolute_url(PAGE, "/?post_type=course_page&p=1"),
            "https://ocw.nycu.edu.tw/?post_type=course_page&p=1"
        );
        assert_eq!(absolute_url(PAGE, "https://a.example/x.pdf"), "https://a.example/x.pdf");
        assert_eq!(absolute_url(PAGE, "//cdn.example/y.pdf"), "https://cdn.example/y.pdf");
    }

    #[test]
    fn builds_page_ranges() {
        let course = parse_course(&fixture(), PAGE).unwrap();
        let spans = vec![3usize, 37, 79];
        let index = build_index(&course, &spans);
        let sections = &index.chapters[0].sections;
        assert_eq!(sections[0].pdf_page, 1);
        assert_eq!(sections[1].pdf_page, 4);
        assert_eq!(sections[2].pdf_page, 41);
        assert_eq!(index.textbook.pdf_file, "textbook.pdf");
        assert!(index.episodes.is_empty());
    }

    fn tiny_pdf(text: &str) -> lopdf::Document {
        use lopdf::{dictionary, Document, Object, Stream};
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let content = Stream::new(dictionary! {}, format!("BT /F1 18 Tf 20 100 Td ({text}) Tj ET").into_bytes());
        let content_id = doc.add_object(content);
        let font_id = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica"
        });
        let resources_id = doc.add_object(dictionary! {
            "Font" => dictionary! { "F1" => font_id }
        });
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
            "Contents" => content_id,
            "Resources" => resources_id,
        });
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages", "Kids" => vec![page_id.into()], "Count" => 1
            }),
        );
        let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog_id);
        doc
    }

    #[test]
    fn generic_handout_labels_are_recognised() {
        assert!(is_generic_handout_label("Handout 3"));
        assert!(is_generic_handout_label(" Handout "));
        assert!(!is_generic_handout_label("Handout 3 Extra"));
        assert!(!is_generic_handout_label("Section 6 The Law of Large Numbers"));
    }

    #[test]
    fn parse_labels_accepts_an_object_or_a_bare_array() {
        let object = parse_labels(r#"{"labels": ["Syllabus", " Section 6 "]}"#).unwrap();
        assert_eq!(object, vec!["Syllabus", "Section 6"]);
        let array = parse_labels(r#"["A", "", "B"]"#).unwrap();
        assert_eq!(array, vec!["A", "", "B"]);
        assert!(parse_labels(r#"{"labels": []}"#).is_none());
        assert!(parse_labels("not json").is_none());
    }

    #[test]
    fn labels_json_overrides_names_taken_from_file_names() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("data")).unwrap();
        std::fs::write(
            dir.path().join("data").join("labels.json"),
            r#"{"labels": ["Syllabus", "Section 6 The Law of Large Numbers"]}"#,
        )
        .unwrap();
        let labels = vec!["Handout 1".to_string(), "Handout 2".to_string()];
        let resolved = resolved_labels(dir.path(), &labels, &[]);
        assert_eq!(
            resolved,
            vec!["Syllabus", "Section 6 The Law of Large Numbers"]
        );
    }

    #[test]
    fn pdf_bookmarks_rescue_generic_handout_names() {
        use lopdf::dictionary;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("02.pdf");
        let mut doc = tiny_pdf("handout");
        let page_id = *doc.get_pages().values().next().unwrap();
        let item_id = doc.new_object_id();
        let outlines_id = doc.new_object_id();
        doc.objects.insert(
            item_id,
            lopdf::Object::Dictionary(lopdf::dictionary! {
                "Title" => lopdf::Object::string_literal("Section 6 The Law of Large Numbers"),
                "Parent" => outlines_id,
                "Dest" => vec![page_id.into(), lopdf::Object::Name(b"Fit".to_vec())],
            }),
        );
        doc.objects.insert(
            outlines_id,
            lopdf::Object::Dictionary(lopdf::dictionary! {
                "Type" => "Outlines",
                "First" => item_id,
                "Last" => item_id,
                "Count" => 1,
            }),
        );
        doc.catalog_mut().unwrap().set("Outlines", outlines_id);
        doc.save(&path).unwrap();

        let resolved = resolved_labels(dir.path(), &["Handout 2".to_string()], &[path]);
        assert_eq!(resolved, vec!["Section 6 The Law of Large Numbers"]);
    }

    #[test]
    fn handwritten_labels_survive_resolution() {
        let dir = tempfile::tempdir().unwrap();
        let labels = vec!["Section 20 Random Variables and Distributions".to_string()];
        assert_eq!(
            resolved_labels(dir.path(), &labels, &[]),
            vec!["Section 20 Random Variables and Distributions"]
        );
    }

    #[tokio::test]
    async fn transcription_stops_when_cancelled_before_it_starts() {
        let flag = std::sync::atomic::AtomicBool::new(true);
        let dir = tempfile::tempdir().unwrap();
        let error = transcribe_videos(
            std::path::Path::new("/usr/bin/true"),
            dir.path(),
            &["p01".to_string()],
            "",
            TRANSCRIBE_MODEL,
            &flag,
            |_line| {},
        )
        .unwrap_err();
        assert_eq!(error, "已取消");
    }

    /// Bookmark-carrying PDF bytes, for the "no table on the course page" case.
    fn pdf_with_bookmark_bytes(text: &str, bookmark: &str) -> Vec<u8> {
        use lopdf::dictionary;
        let mut doc = tiny_pdf(text);
        let page_id = *doc.get_pages().values().next().unwrap();
        let item_id = doc.new_object_id();
        let outlines_id = doc.new_object_id();
        doc.objects.insert(
            item_id,
            lopdf::Object::Dictionary(dictionary! {
                "Title" => lopdf::Object::string_literal(bookmark),
                "Parent" => outlines_id,
                "Dest" => vec![page_id.into(), lopdf::Object::Name(b"Fit".to_vec())],
            }),
        );
        doc.objects.insert(
            outlines_id,
            lopdf::Object::Dictionary(dictionary! {
                "Type" => "Outlines", "First" => item_id, "Last" => item_id, "Count" => 1,
            }),
        );
        doc.catalog_mut().unwrap().set("Outlines", outlines_id);
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    /// Serves fixed responses on 127.0.0.1 so the import pipeline can run
    /// without touching the real OCW site.
    async fn spawn_site(routes: Vec<(&'static str, Vec<u8>, &'static str)>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { break };
                let routes = routes.clone();
                tokio::spawn(async move {
                    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
                    let mut request_line = String::new();
                    {
                        let mut reader = tokio::io::BufReader::new(&mut socket);
                        if reader.read_line(&mut request_line).await.is_err() {
                            return;
                        }
                        let mut line = String::new();
                        loop {
                            line.clear();
                            match reader.read_line(&mut line).await {
                                Ok(0) => break,
                                Ok(_) if line.trim().is_empty() => break,
                                Ok(_) => continue,
                                Err(_) => break,
                            }
                        }
                    }
                    let path = request_line.split(' ').nth(1).unwrap_or("/");
                    let (body, ctype) = routes
                        .iter()
                        .find(|(route, _, _)| *route == path)
                        .map(|(_, body, ctype)| (body.clone(), *ctype))
                        .unwrap_or_else(|| (b"not found".to_vec(), "text/plain"));
                    let head = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(head.as_bytes()).await;
                    let _ = socket.write_all(&body).await;
                    let _ = socket.flush().await;
                });
            }
        });
        format!("http://{addr}")
    }

    /// The same pipeline the UI import runs (page -> handouts -> labels ->
    /// merge -> index), minus video download and Whisper, against a local site.
    #[tokio::test]
    async fn imports_handouts_from_a_page_like_the_ui_does() {
        let page = r#"<html><head><title>通訊高等機率 | Test OCW</title></head><body>
            <table>
            <tr><th>單元</th><th>講義</th></tr>
            <tr><td>Syllabus</td><td><a href="/1-syllabus.pdf">pdf</a></td></tr>
            <tr><td>Handout 2</td><td><a href="/2.pdf">pdf</a></td></tr>
            </table></body></html>"#;
        let site = spawn_site(vec![
            ("/course", page.as_bytes().to_vec(), "text/html"),
            ("/1-syllabus.pdf", pdf_with_bookmark_bytes("syllabus", "Syllabus"), "application/pdf"),
            (
                "/2.pdf",
                pdf_with_bookmark_bytes("handout", "Section 6 The Law of Large Numbers"),
                "application/pdf",
            ),
        ])
        .await;

        let html = fetch_page(&format!("{site}/course"), None).await.unwrap();
        let parsed = parse_course(&html, &format!("{site}/course")).unwrap();
        assert_eq!(parsed.handouts.len(), 2);

        let dir = tempfile::tempdir().unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut progress = Vec::new();
        let (kept, spans) = import_handouts(
            parsed,
            dir.path(),
            None,
            &cancel,
            &mut |done, total, label| progress.push((done, total, label.to_string())),
        )
        .await
        .unwrap();

        assert_eq!(progress, vec![
            (1, 2, "Syllabus".to_string()),
            (2, 2, "Handout 2".to_string())
        ]);
        assert_eq!(spans, vec![1, 1]);
        // The table names the first one; the second only has a PDF bookmark.
        assert_eq!(kept.handouts[0].label, "Syllabus");
        assert_eq!(kept.handouts[1].label, "Section 6 The Law of Large Numbers");
        assert!(dir.path().join("handouts").join("01-Syllabus.pdf").is_file());

        let merged = lopdf::Document::load(dir.path().join("textbook.pdf")).unwrap();
        assert_eq!(merged.get_pages().len(), 2);

        let index = build_index(&kept, &spans);
        assert_eq!(index.chapters[0].sections[0].title, "Syllabus");
        assert_eq!(
            index.chapters[0].sections[1].title,
            "Section 6 The Law of Large Numbers"
        );
        assert_eq!(index.textbook.pdf_file, "textbook.pdf");
    }

    /// Live check against a real OCW page. Run manually:
    /// `PROXY=http://127.0.0.1:7890 cargo test -- --ignored live_import`
    #[tokio::test]
    #[ignore]
    async fn live_import_merges_a_real_course() {
        let proxy = std::env::var("PROXY").ok();
        let url = "https://ocw.nycu.edu.tw/?post_type=course_page&p=109147";
        let html = fetch_page(url, proxy.as_deref()).await.unwrap();
        let course = parse_course(&html, url).unwrap();
        assert!(course.handouts.len() >= 10, "handouts = {}", course.handouts.len());
        let dir = tempfile::tempdir().unwrap();
        let mut paths = Vec::new();
        let mut labels = Vec::new();
        for (index, handout) in course.handouts.iter().take(3).enumerate() {
            let path = dir.path().join(format!("{index}.pdf"));
            assert!(download_pdf(&handout.url, &path, proxy.as_deref()).await.unwrap());
            paths.push(path);
            labels.push(handout.label.clone());
        }
        let output = dir.path().join("textbook.pdf");
        let spans = merge_pdfs(&paths, &labels, &output).unwrap();
        assert!(spans.iter().sum::<usize>() > 5);
        let merged = lopdf::Document::load(&output).unwrap();
        assert_eq!(merged.get_pages().len(), spans.iter().sum::<usize>());
    }

    #[test]
    fn merges_documents_and_keeps_page_order() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("a.pdf");
        let second = dir.path().join("b.pdf");
        tiny_pdf("first").save(&first).unwrap();
        tiny_pdf("second").save(&second).unwrap();
        let output = dir.path().join("textbook.pdf");
        let spans = merge_pdfs(&[first, second], &["Syllabus".into(), "Handout 1".into()], &output).unwrap();
        assert_eq!(spans, vec![1, 1]);
        let merged = lopdf::Document::load(&output).unwrap();
        assert_eq!(merged.get_pages().len(), 2);
    }
}
