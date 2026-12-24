//! Exports for Studio presentation artifacts.
//!
//! A presentation artifact is a self-contained HTML slide deck. PDF export
//! renders it with a local Chrome/Chromium in headless print mode; PowerPoint
//! export rebuilds a simple text deck (one slide per `<section class="slide">`)
//! directly as an OOXML `.pptx` package so no external dependency is needed.

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Printed when the deck carries no print stylesheet of its own: one 16:9 page
/// per slide, controls hidden.
const PRINT_OVERRIDES: &str = r#"<style id="matrixstudy-print">
@page { size: 16in 9in; margin: 0; }
@media print {
  html, body { width: auto !important; height: auto !important; min-height: 0 !important; overflow: visible !important; background: white !important; }
  * { -webkit-print-color-adjust: exact !important; print-color-adjust: exact !important; }
  .stage, .deck { display: block !important; width: 100% !important; max-width: none !important; height: auto !important; overflow: visible !important; margin: 0 !important; padding: 0 !important; border: 0 !important; border-radius: 0 !important; box-shadow: none !important; background: transparent !important; }
  .slide { display: block !important; width: 100% !important; aspect-ratio: 16 / 9 !important; page-break-after: always; break-after: page; overflow: hidden !important; }
  .controls, .progress, nav, .nav, .nav-arrows, button { display: none !important; }
}
</style>
"#;

/// Inserts print overrides before `</head>` (or prepends them when the deck has
/// no head). Returns the HTML to hand to the browser.
pub(crate) fn print_document(content: &str) -> String {
    let lower = content.to_ascii_lowercase();
    if let Some(pos) = lower.find("</head>") {
        let mut out = String::with_capacity(content.len() + PRINT_OVERRIDES.len());
        out.push_str(&content[..pos]);
        out.push_str(PRINT_OVERRIDES);
        out.push_str(&content[pos..]);
        out
    } else if let Some(start) = lower.find("<body") {
        let mut out = String::with_capacity(content.len() + PRINT_OVERRIDES.len());
        out.push_str(&content[..start]);
        out.push_str(PRINT_OVERRIDES);
        out.push_str(&content[start..]);
        out
    } else {
        format!("{PRINT_OVERRIDES}{content}")
    }
}

pub(crate) fn chrome_binary() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    for key in ["CHROME_BIN", "GOOGLE_CHROME_BIN", "CHROMIUM_BIN"] {
        if let Ok(value) = std::env::var(key) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                candidates.push(PathBuf::from(trimmed));
            }
        }
    }
    for path in [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
        "/usr/bin/google-chrome",
        "/usr/bin/google-chrome-stable",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
    ] {
        candidates.push(PathBuf::from(path));
    }
    candidates.into_iter().find(|path| path.is_file())
}

fn run_chrome(chrome: &Path, args: &[String], stderr_path: &Path) -> Result<(), String> {
    let stderr = std::fs::File::create(stderr_path)
        .map_err(|e| format!("PDF 导出失败（无法创建临时文件）：{e}"))?;
    let mut child = Command::new(chrome)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr))
        .spawn()
        .map_err(|e| format!("PDF 导出失败（无法启动 Chrome）：{e}"))?;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    return Ok(());
                }
                let details = std::fs::read_to_string(stderr_path).unwrap_or_default();
                let last = details
                    .lines()
                    .rev()
                    .map(str::trim)
                    .find(|line| !line.is_empty())
                    .unwrap_or("Chrome 异常退出")
                    .to_string();
                return Err(format!("PDF 导出失败：{last}"));
            }
            Ok(None) => {
                if Instant::now() > deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("PDF 导出失败：Chrome 渲染超时。".into());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("PDF 导出失败：{e}")),
        }
    }
}

/// Renders the deck HTML to PDF with a local Chrome/Chromium in headless mode.
pub(crate) fn pdf_from_html(content: &str) -> Result<Vec<u8>, String> {
    let chrome = chrome_binary().ok_or_else(|| {
        "未找到 Chrome（Google Chrome / Chromium / Edge），无法导出 PDF。".to_string()
    })?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("matrixstudy-print-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("PDF 导出失败（无法创建临时目录）：{e}"))?;
    let html_path = dir.join("deck.html");
    let pdf_path = dir.join("deck.pdf");
    let profile = dir.join("profile");
    let stderr_path = dir.join("chrome.err");
    let cleanup = |dir: &Path| {
        let _ = std::fs::remove_dir_all(dir);
    };
    if let Err(e) = std::fs::write(&html_path, print_document(content)) {
        cleanup(&dir);
        return Err(format!("PDF 导出失败（无法写入临时文件）：{e}"));
    }
    let args = vec![
        "--headless=new".to_string(),
        "--disable-gpu".to_string(),
        "--no-sandbox".to_string(),
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        "--no-pdf-header-footer".to_string(),
        format!("--user-data-dir={}", profile.display()),
        format!("--print-to-pdf={}", pdf_path.display()),
        format!("file://{}", html_path.display()),
    ];
    let result = run_chrome(&chrome, &args, &stderr_path);
    if let Err(e) = result {
        cleanup(&dir);
        return Err(e);
    }
    let bytes = match std::fs::read(&pdf_path) {
        Ok(bytes) if !bytes.is_empty() => bytes,
        Ok(_) => {
            cleanup(&dir);
            return Err("PDF 导出失败：Chrome 未生成文件。".into());
        }
        Err(e) => {
            cleanup(&dir);
            return Err(format!("PDF 导出失败（无法读取输出）：{e}"));
        }
    };
    cleanup(&dir);
    Ok(bytes)
}

// ---------------------------------------------------------------------------
// Slide extraction
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DeckSlide {
    pub title: String,
    pub lines: Vec<String>,
}

/// Removes every `<tag ...>...</tag>` element (scripts, styles) case-insensitively.
fn strip_element(html: &str, tag: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = String::with_capacity(html.len());
    let mut cursor = 0usize;
    while let Some(rel) = lower[cursor..].find(&open) {
        let start = cursor + rel;
        let after = lower.as_bytes().get(start + open.len()).copied().unwrap_or(b'>');
        let boundary = after == b'>' || after == b'/' || after.is_ascii_whitespace();
        if !boundary {
            let keep = (start + open.len()).min(html.len());
            out.push_str(&html[cursor..keep]);
            cursor = keep;
            continue;
        }
        out.push_str(&html[cursor..start]);
        match lower[start..].find(&close) {
            Some(rel_close) => cursor = start + rel_close + close.len(),
            None => {
                let end = lower[start..]
                    .find('>')
                    .map(|p| start + p + 1)
                    .unwrap_or(lower.len());
                cursor = end;
            }
        }
    }
    out.push_str(&html[cursor..]);
    out
}

fn class_has_slide(tag: &str) -> bool {
    let lower = tag.to_ascii_lowercase();
    let Some(pos) = lower.find("class=") else {
        return false;
    };
    let rest = &lower[pos + 6..];
    let mut chars = rest.chars();
    let Some(quote) = chars.next().filter(|c| *c == '"' || *c == '\'') else {
        return false;
    };
    let value = rest[1..].split(quote).next().unwrap_or("");
    value.split_whitespace().any(|token| token == "slide")
}

fn find_slide_sections(html: &str) -> Vec<&str> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut cursor = 0usize;
    while cursor < html.len() {
        let Some(rel) = lower[cursor..].find("<section") else {
            break;
        };
        let start = cursor + rel;
        let after = lower.as_bytes().get(start + 8).copied().unwrap_or(b'>');
        if !(after == b'>' || after == b'/' || after.is_ascii_whitespace()) {
            cursor = start + 8;
            continue;
        }
        let Some(gt_rel) = lower[start..].find('>') else {
            break;
        };
        let tag_end = start + gt_rel + 1;
        let is_slide = class_has_slide(&lower[start..tag_end]);
        let mut depth = 1usize;
        let mut scan = tag_end;
        let mut close_start = None;
        let mut after_close = html.len();
        loop {
            let next_open = lower[scan..].find("<section").map(|p| scan + p);
            let next_close = lower[scan..].find("</section").map(|p| scan + p);
            match (next_open, next_close) {
                (None, None) => break,
                (Some(o), Some(c)) if o < c => {
                    depth += 1;
                    scan = o + 8;
                }
                (Some(o), None) => {
                    depth += 1;
                    scan = o + 8;
                }
                (_, Some(c)) => {
                    let end = lower[c..]
                        .find('>')
                        .map(|p| c + p + 1)
                        .unwrap_or(lower.len());
                    depth -= 1;
                    if depth == 0 {
                        close_start = Some(c);
                        after_close = end;
                        break;
                    }
                    scan = end;
                }
            }
        }
        let Some(close) = close_start else {
            break;
        };
        if is_slide {
            out.push(&html[tag_end..close]);
            cursor = after_close;
        } else {
            // a non-slide wrapper (e.g. <section class="stage">): keep scanning inside
            cursor = tag_end;
        }
    }
    out
}

/// Extracts the first `<h1>`/`<h2>`/`<h3>` element from a slide chunk.
fn extract_first_heading(chunk: &str) -> (Option<String>, String) {
    let lower = chunk.to_ascii_lowercase();
    let mut best: Option<(usize, usize, &str)> = None;
    for level in ["h1", "h2", "h3"] {
        let open = format!("<{level}");
        let mut from = 0usize;
        while let Some(rel) = lower[from..].find(&open) {
            let start = from + rel;
            let after = lower.as_bytes().get(start + open.len()).copied().unwrap_or(b'>');
            if after == b'>' || after == b'/' || after.is_ascii_whitespace() {
                match best {
                    Some((pos, _, _)) if pos < start => {}
                    _ => best = Some((start, level.len(), level)),
                }
                break;
            }
            from = start + open.len();
        }
    }
    let Some((start, _, level)) = best else {
        return (None, chunk.to_string());
    };
    let Some(gt_rel) = lower[start..].find('>') else {
        return (None, chunk.to_string());
    };
    let inner_start = start + gt_rel + 1;
    if lower.as_bytes().get(start + gt_rel - 1) == Some(&b'/') {
        return (None, chunk.to_string());
    }
    let close = format!("</{level}>");
    let Some(close_rel) = lower[inner_start..].find(&close) else {
        return (None, chunk.to_string());
    };
    let inner_end = inner_start + close_rel;
    let end = inner_end + close.len();
    let title: String = html_to_text(&chunk[inner_start..inner_end])
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut rest = String::with_capacity(chunk.len() - (end - start));
    rest.push_str(&chunk[..start]);
    rest.push_str(&chunk[end..]);
    (if title.is_empty() { None } else { Some(title) }, rest)
}

fn flush_tag(tag: &str, out: &mut String) {
    let trimmed = tag.trim();
    let closing = trimmed.starts_with('/');
    let name = trimmed
        .trim_start_matches('/')
        .split(|c: char| c.is_whitespace() || c == '/')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match name.as_str() {
        "br" => out.push('\n'),
        "p" | "div" | "li" | "tr" | "dt" | "dd" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul"
        | "ol" | "table" | "section" | "blockquote" | "pre" => out.push('\n'),
        "td" | "th" => out.push(' '),
        _ => {
            let _ = closing;
        }
    }
}

/// Strips tags (turning block elements into newlines) and decodes entities.
fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let mut in_tag = false;
    let mut tag = String::new();
    for ch in html.chars() {
        if in_tag {
            if ch == '>' {
                flush_tag(&tag, &mut out);
                tag.clear();
                in_tag = false;
            } else {
                tag.push(ch);
            }
        } else if ch == '<' {
            in_tag = true;
            tag.clear();
        } else {
            out.push(ch);
        }
    }
    decode_entities(&out)
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let tail = &rest[pos..];
        let mut advanced = false;
        if let Some(semi) = tail.find(';').filter(|semi| *semi <= 16) {
            let entity = &tail[1..semi];
            let decoded: Option<char> = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                "mdash" => Some('—'),
                "ndash" => Some('–'),
                "hellip" => Some('…'),
                "middot" => Some('·'),
                "copy" => Some('©'),
                "rarr" => Some('→'),
                "larr" => Some('←'),
                e if e.starts_with("#x") || e.starts_with("#X") => {
                    u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32)
                }
                e if e.starts_with('#') => e[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &tail[semi + 1..];
                advanced = true;
            }
        }
        if !advanced {
            out.push('&');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

fn html_to_lines(html: &str) -> Vec<String> {
    html_to_text(html)
        .split('\n')
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect()
}

const MAX_LINES_PER_SLIDE: usize = 28;
const MAX_LINE_CHARS: usize = 260;

/// Parses a deck's `<section class="slide">` blocks into title + body lines.
pub(crate) fn deck_slides(content: &str) -> Vec<DeckSlide> {
    let cleaned = strip_element(&strip_element(content, "script"), "style");
    let sections = find_slide_sections(&cleaned);
    let mut slides = Vec::new();
    for (index, chunk) in sections.iter().enumerate() {
        let (heading, rest) = extract_first_heading(chunk);
        let lines = html_to_lines(&rest);
        let mut title = heading.clone();
        let mut body: Vec<String> = lines
            .into_iter()
            .filter(|line| Some(line.as_str()) != title.as_deref())
            .filter(|line| !is_navigation_noise(line))
            .collect();
        if title.is_none() {
            title = body.first().cloned();
            if !body.is_empty() {
                body.remove(0);
            }
        }
        let title = title.unwrap_or_else(|| format!("第 {} 页", index + 1));
        if body.len() > MAX_LINES_PER_SLIDE {
            body.truncate(MAX_LINES_PER_SLIDE);
            body.push("…".to_string());
        }
        let body: Vec<String> = body
            .into_iter()
            .map(|line| {
                if line.chars().count() > MAX_LINE_CHARS {
                    let mut short: String = line.chars().take(MAX_LINE_CHARS).collect();
                    short.push('…');
                    short
                } else {
                    line
                }
            })
            .collect();
        slides.push(DeckSlide { title, lines: body });
    }
    slides
}

fn is_navigation_noise(line: &str) -> bool {
    let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() {
        return true;
    }
    if matches!(compact.as_str(), "上一页" | "下一页" | "Prev" | "Next") {
        return true;
    }
    // page counters like "1 / 15" or "1/15"
    if let Some((left, right)) = compact.split_once('/') {
        if !left.is_empty()
            && !right.is_empty()
            && left.chars().all(|c| c.is_ascii_digit())
            && right.chars().all(|c| c.is_ascii_digit())
        {
            return true;
        }
    }
    false
}

// ---------------------------------------------------------------------------
// PowerPoint (.pptx) writer
// ---------------------------------------------------------------------------

const XML_NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
const REL_NS: &str = r#"xmlns="http://schemas.openxmlformats.org/package/2006/relationships""#;
const REL_OFFICE_DOC: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
const REL_CORE: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
const REL_APP: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties";
const REL_SLIDE_MASTER: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster";
const REL_SLIDE_LAYOUT: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout";
const REL_THEME: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme";
const REL_PRES_PROPS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/presProps";
const REL_VIEW_PROPS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/viewProps";
const REL_TABLE_STYLES: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/tableStyles";
const REL_SLIDE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide";

const CT_PRESENTATION: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml";
const CT_SLIDE_MASTER: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml";
const CT_SLIDE_LAYOUT: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml";
const CT_THEME: &str = "application/vnd.openxmlformats-officedocument.theme+xml";
const CT_SLIDE: &str = "application/vnd.openxmlformats-officedocument.presentationml.slide+xml";
const CT_PRES_PROPS: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.presProps+xml";
const CT_VIEW_PROPS: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.viewProps+xml";
const CT_TABLE_STYLES: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.tableStyles+xml";

/// Escapes XML text and drops control characters invalid in XML 1.0.
fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

fn run_props(size: u32, bold: bool) -> String {
    format!(
        r#"<a:rPr lang="zh-CN" sz="{size}"{} dirty="0"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="Arial"/><a:ea typeface="Microsoft YaHei"/></a:rPr>"#,
        if bold { r#" b="1""# } else { "" }
    )
}

fn text_paragraph(text: &str, size: u32, bold: bool, bullet: bool) -> String {
    let ppr = if bullet {
        r#"<a:pPr marL="342900" indent="-342900"><a:buFont typeface="Arial"/><a:buChar char="•"/></a:pPr>"#
    } else {
        r#"<a:pPr algn="l"/>"#
    };
    format!(
        r#"<a:p>{ppr}<a:r>{}<a:t>{}</a:t></a:r></a:p>"#,
        run_props(size, bold),
        xml_escape(text)
    )
}

fn text_box(id: u32, name: &str, x: i64, y: i64, cx: i64, cy: i64, paragraphs: &str) -> String {
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="{name}"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr wrap="square" anchor="t"><a:normAutofit/></a:bodyPr><a:lstStyle/>{paragraphs}</p:txBody></p:sp>"#
    )
}

fn slide_xml(slide: &DeckSlide) -> String {
    let title_size: u32 = if slide.lines.is_empty() { 3600 } else { 2800 };
    let body_size: u32 = match slide.lines.len() {
        0..=8 => 1800,
        9..=14 => 1500,
        _ => 1200,
    };
    let mut shapes = String::new();
    // Title area: top band.
    shapes.push_str(&text_box(
        2,
        "Title",
        609600,
        304800,
        10972800,
        1280160,
        &text_paragraph(&slide.title, title_size, true, false),
    ));
    if !slide.lines.is_empty() {
        let body_paragraphs: String = slide
            .lines
            .iter()
            .map(|line| text_paragraph(line, body_size, false, true))
            .collect();
        shapes.push_str(&text_box(
            3,
            "Content",
            609600,
            1737360,
            10972800,
            4434840,
            &body_paragraphs,
        ));
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sld {XML_NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>{shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"#
    )
}

fn relationships(items: &[(&str, &str, &str)]) -> String {
    let mut out = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships {REL_NS}>"#
    );
    for (id, kind, target) in items {
        out.push_str(&format!(
            r#"<Relationship Id="{id}" Type="{kind}" Target="{target}"/>"#
        ));
    }
    out.push_str("</Relationships>");
    out
}

fn slide_relationships() -> String {
    relationships(&[("rId1", REL_SLIDE_LAYOUT, "../slideLayouts/slideLayout1.xml")])
}

fn add_file(
    zip: &mut zip::ZipWriter<Cursor<Vec<u8>>>,
    path: &str,
    data: &[u8],
) -> Result<(), String> {
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    zip.start_file(path, options)
        .map_err(|e| format!("打包 PowerPoint 失败：{e}"))?;
    zip.write_all(data)
        .map_err(|e| format!("打包 PowerPoint 失败：{e}"))
}

/// Builds a `.pptx` from the slides of a deck artifact. Each slide becomes a
/// title box plus a bulleted body box.
pub(crate) fn pptx_bytes(content: &str) -> Result<Vec<u8>, String> {
    let slides = deck_slides(content);
    if slides.is_empty() {
        return Err("这份产出物里找不到幻灯片，无法导出 PowerPoint。".into());
    }
    let count = slides.len();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));

    // [Content_Types].xml
    let mut types = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/ppt/presentation.xml" ContentType="{CT_PRESENTATION}"/><Override PartName="/ppt/slideMasters/slideMaster1.xml" ContentType="{CT_SLIDE_MASTER}"/><Override PartName="/ppt/slideLayouts/slideLayout1.xml" ContentType="{CT_SLIDE_LAYOUT}"/><Override PartName="/ppt/theme/theme1.xml" ContentType="{CT_THEME}"/><Override PartName="/ppt/presProps.xml" ContentType="{CT_PRES_PROPS}"/><Override PartName="/ppt/viewProps.xml" ContentType="{CT_VIEW_PROPS}"/><Override PartName="/ppt/tableStyles.xml" ContentType="{CT_TABLE_STYLES}"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/><Override PartName="/docProps/app.xml" ContentType="{}"/>"#,
        "application/vnd.openxmlformats-officedocument.extended-properties+xml"
    );
    for index in 1..=count {
        types.push_str(&format!(
            r#"<Override PartName="/ppt/slides/slide{index}.xml" ContentType="{CT_SLIDE}"/>"#
        ));
    }
    types.push_str("</Types>");
    add_file(&mut zip, "[Content_Types].xml", types.as_bytes())?;

    // package-level relationships
    let root_rels = relationships(&[
        ("rId1", REL_OFFICE_DOC, "ppt/presentation.xml"),
        ("rId2", REL_CORE, "docProps/core.xml"),
        ("rId3", REL_APP, "docProps/app.xml"),
    ]);
    add_file(&mut zip, "_rels/.rels", root_rels.as_bytes())?;

    let core = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:dcmitype="http://purl.org/dc/dcmitype/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>MatrixStudy 演示文稿</dc:title><dc:creator>MatrixStudy</dc:creator><cp:lastModifiedBy>MatrixStudy</cp:lastModifiedBy><dcterms:created xsi:type="dcterms:W3CDTF">2026-01-01T00:00:00Z</dcterms:created><dcterms:modified xsi:type="dcterms:W3CDTF">2026-01-01T00:00:00Z</dcterms:modified></cp:coreProperties>"#;
    add_file(&mut zip, "docProps/core.xml", core.as_bytes())?;
    let app = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"><Application>MatrixStudy</Application><Slides>{count}</Slides><Notes>0</Notes><PresentationFormat>On-screen Show (16:9)</PresentationFormat></Properties>"#
    );
    add_file(&mut zip, "docProps/app.xml", app.as_bytes())?;

    // presentation.xml + rels (rId1..rId5 fixed, slides start at rId6)
    let mut presentation = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:presentation {XML_NS} saveSubsetFonts="1"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst>"#
    );
    for index in 0..count {
        presentation.push_str(&format!(
            r#"<p:sldId id="{}" r:id="rId{}"/>"#,
            256 + index,
            6 + index
        ));
    }
    presentation.push_str(
        r#"</p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>"#,
    );
    add_file(
        &mut zip,
        "ppt/presentation.xml",
        presentation.as_bytes(),
    )?;
    let mut presentation_rels: Vec<(String, &str, String)> = vec![
        ("rId1".to_string(), REL_SLIDE_MASTER, "slideMasters/slideMaster1.xml".to_string()),
        ("rId2".to_string(), REL_PRES_PROPS, "presProps.xml".to_string()),
        ("rId3".to_string(), REL_VIEW_PROPS, "viewProps.xml".to_string()),
        ("rId4".to_string(), REL_THEME, "theme/theme1.xml".to_string()),
        ("rId5".to_string(), REL_TABLE_STYLES, "tableStyles.xml".to_string()),
    ];
    for index in 1..=count {
        presentation_rels.push((
            format!("rId{}", 5 + index),
            REL_SLIDE,
            format!("slides/slide{index}.xml"),
        ));
    }
    let mut rels_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships {REL_NS}>"#
    );
    for (id, kind, target) in &presentation_rels {
        rels_xml.push_str(&format!(
            r#"<Relationship Id="{id}" Type="{kind}" Target="{target}"/>"#
        ));
    }
    rels_xml.push_str("</Relationships>");
    add_file(&mut zip, "ppt/_rels/presentation.xml.rels", rels_xml.as_bytes())?;

    // fixed parts from the template
    add_file(
        &mut zip,
        "ppt/slideMasters/slideMaster1.xml",
        include_bytes!("pptx_template/slideMaster1.xml"),
    )?;
    let master_rels = relationships(&[
        ("rId1", REL_SLIDE_LAYOUT, "../slideLayouts/slideLayout1.xml"),
        ("rId2", REL_THEME, "../theme/theme1.xml"),
    ]);
    add_file(
        &mut zip,
        "ppt/slideMasters/_rels/slideMaster1.xml.rels",
        master_rels.as_bytes(),
    )?;
    add_file(
        &mut zip,
        "ppt/slideLayouts/slideLayout1.xml",
        include_bytes!("pptx_template/slideLayout1.xml"),
    )?;
    let layout_rels = relationships(&[("rId1", REL_SLIDE_MASTER, "../slideMasters/slideMaster1.xml")]);
    add_file(
        &mut zip,
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
        layout_rels.as_bytes(),
    )?;
    add_file(
        &mut zip,
        "ppt/theme/theme1.xml",
        include_bytes!("pptx_template/theme1.xml"),
    )?;
    add_file(
        &mut zip,
        "ppt/presProps.xml",
        include_bytes!("pptx_template/presProps.xml"),
    )?;
    add_file(
        &mut zip,
        "ppt/viewProps.xml",
        include_bytes!("pptx_template/viewProps.xml"),
    )?;
    add_file(
        &mut zip,
        "ppt/tableStyles.xml",
        include_bytes!("pptx_template/tableStyles.xml"),
    )?;

    // slides
    let slide_rels = slide_relationships();
    for (index, slide) in slides.iter().enumerate() {
        let number = index + 1;
        let xml = slide_xml(slide);
        add_file(
            &mut zip,
            &format!("ppt/slides/slide{number}.xml"),
            xml.as_bytes(),
        )?;
        add_file(
            &mut zip,
            &format!("ppt/slides/_rels/slide{number}.xml.rels"),
            slide_rels.as_bytes(),
        )?;
    }

    let cursor = zip
        .finish()
        .map_err(|e| format!("打包 PowerPoint 失败：{e}"))?;
    Ok(cursor.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    const DECK: &str = r#"<!DOCTYPE html><html><head><title>示例演示</title><style>.slide{display:none}</style></head><body>
<main class="stage"><div class="deck">
<section class="slide cover"><div class="kicker">文献精读</div><h1>从预测到执行</h1><p>九篇文献的统一解读 &amp; 对比</p></section>
<section class="slide"><h2>四类角色</h2><ul><li>表示与推理</li><li>预测与仿真</li></ul><p>共享决策上下文</p></section>
</div><div class="controls"><button>上一页</button><button>下一页</button><div class="counter">1 / 2</div></div></section>
</main><script>var slides = 2;</script></body></html>"#;

    #[test]
    fn print_document_injects_print_styles_before_head_end() {
        let printed = print_document(DECK);
        assert!(printed.contains(r#"<style id="matrixstudy-print">"#));
        assert!(printed.contains("page-break-after: always"));
        let style_pos = printed.find("matrixstudy-print").unwrap();
        let head_end = printed.find("</head>").unwrap();
        assert!(style_pos < head_end, "print overrides must live inside <head>");
        // original content survives
        assert!(printed.contains("<h1>从预测到执行</h1>"));

        let headless = print_document("<body><section class=\"slide\"><h1>T</h1></section></body>");
        assert!(headless.find("matrixstudy-print").unwrap() < headless.find("<body").unwrap());
    }

    #[test]
    fn extracts_slides_titles_and_body_text() {
        let slides = deck_slides(DECK);
        assert_eq!(slides.len(), 2);
        assert_eq!(slides[0].title, "从预测到执行");
        assert!(slides[0].lines.iter().any(|line| line == "九篇文献的统一解读 & 对比"));
        assert_eq!(slides[1].title, "四类角色");
        assert_eq!(
            slides[1].lines,
            vec![
                "表示与推理".to_string(),
                "预测与仿真".to_string(),
                "共享决策上下文".to_string()
            ]
        );
        // controls and scripts never leak into slide text
        let all: String = slides.iter().flat_map(|s| s.lines.clone()).collect();
        assert!(!all.contains("上一页") && !all.contains("下一页") && !all.contains("var slides"));
    }

    #[test]
    fn finds_slides_nested_in_wrappers_and_with_nested_sections() {
        let html = r#"<html><body><section class="page"><section class="slide"><h1>外层</h1><p>正文</p><section class="note"><p>附注</p></section></section><section class="slide"><h2>第二</h2></section></section></body></html>"#;
        let slides = deck_slides(html);
        assert_eq!(slides.len(), 2);
        assert_eq!(slides[0].title, "外层");
        assert!(slides[0].lines.contains(&"正文".to_string()));
        assert!(slides[0].lines.contains(&"附注".to_string()));
        assert_eq!(slides[1].title, "第二");
    }

    #[test]
    fn pptx_archive_has_the_expected_parts() {
        let bytes = pptx_bytes(DECK).unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut names: Vec<String> = archive.file_names().map(str::to_string).collect();
        names.sort();
        for expected in [
            "[Content_Types].xml",
            "_rels/.rels",
            "docProps/app.xml",
            "docProps/core.xml",
            "ppt/presentation.xml",
            "ppt/_rels/presentation.xml.rels",
            "ppt/slideMasters/slideMaster1.xml",
            "ppt/slideMasters/_rels/slideMaster1.xml.rels",
            "ppt/slideLayouts/slideLayout1.xml",
            "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
            "ppt/theme/theme1.xml",
            "ppt/slides/slide1.xml",
            "ppt/slides/slide2.xml",
            "ppt/slides/_rels/slide1.xml.rels",
        ] {
            assert!(names.iter().any(|n| n == expected), "missing {expected}");
        }
        let mut presentation = String::new();
        archive
            .by_name("ppt/presentation.xml")
            .unwrap()
            .read_to_string(&mut presentation)
            .unwrap();
        assert!(presentation.contains(r#"<p:sldId id="256" r:id="rId6"/>"#));
        assert!(presentation.contains(r#"<p:sldId id="257" r:id="rId7"/>"#));
        assert!(presentation.contains(r#"cx="12192000" cy="6858000""#));

        let mut slide1 = String::new();
        archive
            .by_name("ppt/slides/slide1.xml")
            .unwrap()
            .read_to_string(&mut slide1)
            .unwrap();
        assert!(slide1.contains("从预测到执行"));
        assert!(slide1.contains("九篇文献的统一解读 &amp; 对比"));
        let mut slide2 = String::new();
        archive
            .by_name("ppt/slides/slide2.xml")
            .unwrap()
            .read_to_string(&mut slide2)
            .unwrap();
        assert!(slide2.contains("四类角色") && slide2.contains("共享决策上下文"));

        let mut content_types = String::new();
        archive
            .by_name("[Content_Types].xml")
            .unwrap()
            .read_to_string(&mut content_types)
            .unwrap();
        assert!(content_types.contains("/ppt/slides/slide2.xml"));
    }

    #[test]
    fn pptx_rejects_decks_without_slides() {
        let err = pptx_bytes("<html><body><p>没有幻灯片</p></body></html>").unwrap_err();
        assert!(err.contains("找不到幻灯片"));
    }
}
