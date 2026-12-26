//! Papers as first-class reading material.
//!
//! A paper is stored as a course of `kind: "paper"`: the PDF is read with the
//! normal viewer, while the chapter tree and the retrieval chunks come from the
//! arXiv HTML rendering (LaTeXML), which keeps section structure and LaTeX.
//!
//! This module holds the pure parts — arXiv id parsing, the abs-page metadata
//! parser, the HTML section extractor, page alignment and index/chunk building —
//! so they can be tested without network access.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::models::{Chapter, Index, Section, TextbookInfo};
use crate::retrieval::Chunk;

pub const ABS_URL: &str = "https://arxiv.org/abs/";
pub const PDF_URL: &str = "https://arxiv.org/pdf/";
pub const HTML_URL: &str = "https://arxiv.org/html/";

/// Metadata file inside `data/` (self-contained with the course folder).
pub const META_FILE: &str = "paper.json";
/// Section texts used to build retrieval chunks (derived, regenerable).
pub const TEXT_FILE: &str = "paper_text.json";
/// The readable PDF.
pub const PDF_FILE: &str = "paper.pdf";

/// Chunk sizing: small enough for bm25 precision, large enough for context.
pub const CHUNK_MIN_CHARS: usize = 320;
pub const CHUNK_MAX_CHARS: usize = 900;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperMeta {
    #[serde(default)]
    pub arxiv_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default, rename = "abstract")]
    pub abstract_: String,
    #[serde(default)]
    pub year: Option<u32>,
    #[serde(default)]
    pub venue: String,
    #[serde(default)]
    pub source_url: String,
    /// arXiv ships an HTML rendering for most papers since 2023-12.
    #[serde(default)]
    pub has_html: bool,
}

/// One extracted section (or subsection) of the HTML rendering.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionText {
    #[serde(default)]
    pub number: String,
    pub title: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub page: i64,
}

/// Pulls an arXiv id out of a bare id, an `arXiv:` prefix or any arxiv.org URL.
pub fn arxiv_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut candidate = trimmed.to_string();
    for marker in ["arxiv.org/abs/", "arxiv.org/pdf/", "arxiv.org/html/"] {
        if let Some(pos) = candidate.find(marker) {
            candidate = candidate[pos + marker.len()..].to_string();
            break;
        }
    }
    // Drop query/fragment and a trailing ".pdf".
    if let Some(pos) = candidate.find(['?', '#']) {
        candidate.truncate(pos);
    }
    let candidate = candidate.trim_end_matches('/');
    let candidate = candidate.strip_suffix(".pdf").unwrap_or(candidate);
    let candidate = candidate.strip_prefix("arXiv:").unwrap_or(candidate);
    let candidate = candidate.trim();
    if candidate.is_empty() {
        return None;
    }
    if is_arxiv_id(candidate) {
        Some(candidate.to_string())
    } else {
        None
    }
}

fn split_version(id: &str) -> (&str, Option<u32>) {
    if let Some((base, version)) = id.rsplit_once('v') {
        if let Ok(version) = version.parse() {
            return (base, Some(version));
        }
    }
    (id, None)
}

pub(crate) fn imported_course(
    courses: &[crate::courses::Course],
    id: &str,
) -> Option<crate::courses::Course> {
    let (base, requested_version) = split_version(id);
    courses.iter().filter(|course| course.kind == "paper").filter_map(|course| {
        let meta = read_meta(&course.data_dir())?;
        let (other_base, actual_version) = split_version(&meta.arxiv_id);
        (base.eq_ignore_ascii_case(other_base)
            && (requested_version.is_none() || requested_version == actual_version)
            && course.path.join(PDF_FILE).is_file()
            && course.data_dir().join("index.json").is_file())
            .then_some((actual_version, course))
    }).max_by_key(|(version, _)| *version).map(|(_, course)| course.clone())
}

/// `2310.06825`, `2310.06825v2`, `cs/0601001`, `math.GT/0309136`.
pub fn is_arxiv_id(id: &str) -> bool {
    let (base, version) = match id.rfind('v') {
        Some(pos) if id[pos + 1..].chars().all(|c| c.is_ascii_digit()) && pos + 1 < id.len() => {
            (&id[..pos], Some(&id[pos + 1..]))
        }
        _ => (id, None),
    };
    if let Some(v) = version {
        if v.is_empty() || v.len() > 4 {
            return false;
        }
    }
    let modern = {
        let mut parts = base.split('.');
        match (parts.next(), parts.next(), parts.next()) {
            (Some(a), Some(b), None) => {
                a.len() == 4
                    && a.chars().all(|c| c.is_ascii_digit())
                    && (b.len() == 4 || b.len() == 5)
                    && b.chars().all(|c| c.is_ascii_digit())
            }
            _ => false,
        }
    };
    if modern {
        return true;
    }
    // Legacy: archive[.SUBJ]/YYMMNNN
    let Some((archive, number)) = base.split_once('/') else {
        return false;
    };
    !archive.is_empty()
        && archive
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
        && number.len() == 7
        && number.chars().all(|c| c.is_ascii_digit())
}

/// Decodes the handful of entities that show up in paper pages.
fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        rest = &rest[pos..];
        let Some(end) = rest.find(';') else {
            out.push_str(rest);
            return out;
        };
        if end > 10 {
            out.push('&');
            rest = &rest[1..];
            continue;
        }
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some("&"),
            "lt" => Some("<"),
            "gt" => Some(">"),
            "quot" => Some("\""),
            "apos" => Some("'"),
            "nbsp" => Some(" "),
            "mdash" => Some("—"),
            "ndash" => Some("–"),
            "hellip" => Some("…"),
            _ => None,
        };
        if let Some(text) = decoded {
            out.push_str(text);
        } else if let Some(num) = entity.strip_prefix('#') {
            let code = if let Some(hex) = num.strip_prefix(['x', 'X']) {
                u32::from_str_radix(hex, 16).ok()
            } else {
                num.parse::<u32>().ok()
            };
            match code.and_then(char::from_u32) {
                Some(c) => out.push(c),
                None => out.push(' '),
            }
        } else {
            out.push(' ');
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Reads the `alttext` of the opening `<math …>` tag (LaTeXML keeps LaTeX here).
fn math_alttext(tag: &str) -> Option<String> {
    let mut rest = tag;
    let pos = rest.find("alttext=\"")?;
    rest = &rest[pos + "alttext=\"".len()..];
    // LaTeX commands keep their backslashes: the attribute is HTML-escaped
    // text, not a quoted Rust string, so only `&quot;` ends it.
    let mut out = String::new();
    for ch in rest.chars() {
        if ch == '"' {
            break;
        }
        out.push(ch);
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Very small HTML-to-text pass: keeps math as `$…$`, turns block tags into
/// newlines, drops scripts/styles and collapses whitespace.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let lower = html.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut i = 0usize;
    while i < html.len() {
        let Some(open) = bytes[i..].iter().position(|b| *b == b'<') else {
            out.push_str(&decode_entities(&html[i..]));
            break;
        };
        let open = i + open;
        if open > i {
            out.push_str(&decode_entities(&html[i..open]));
        }
        let Some(close_rel) = bytes[open..].iter().position(|b| *b == b'>') else {
            break;
        };
        let close = open + close_rel;
        let tag = &html[open + 1..close];
        let tag_lower = &lower[open + 1..close];
        let tag_trimmed = tag_lower.trim_start();
        let name: String = tag_trimmed
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '/')
            .collect();
        let name = name.trim_start_matches('/').to_string();
        let closing = tag_trimmed.starts_with('/');

        if !closing && (name == "script" || name == "style" || name == "nav" || name == "head") {
            let closing_tag = format!("</{}", name);
            match lower[close..].find(&closing_tag) {
                Some(rel) => {
                    let after_open = close + rel;
                    match bytes[after_open..].iter().position(|b| *b == b'>') {
                        Some(rel2) => i = after_open + rel2 + 1,
                        None => i = html.len(),
                    }
                    continue;
                }
                None => break,
            }
        }
        if name == "math" && !closing {
            if let Some(alt) = math_alttext(tag) {
                out.push_str(&format!(" ${}$ ", alt.replace('\n', " ")));
            }
            // Skip the rendered body, it is mostly duplicated glyphs.
            match lower[close..].find("</math>") {
                Some(rel) => i = close + rel + "</math>".len(),
                None => i = close + 1,
            }
            continue;
        }
        if matches!(
            name.as_str(),
            "p" | "div"
                | "br"
                | "li"
                | "tr"
                | "td"
                | "th"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "section"
                | "figcaption"
                | "blockquote"
                | "ul"
                | "ol"
                | "table"
        ) {
            out.push('\n');
            if !closing && (name == "li" || name == "td" || name == "th") {
                out.push(' ');
            }
        }
        i = close + 1;
    }
    tidy_lines(&out)
}

fn tidy_lines(raw: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in raw.replace('\r', "\n").split('\n') {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Join accidental hard wraps: LaTeXML already emits one line per block.
        if let Some(last) = lines.last_mut() {
            if last.len() < 60 && !last.ends_with(['。', '.', '!', '?', ':']) {
                last.push(' ');
                last.push_str(trimmed);
                continue;
            }
        }
        lines.push(trimmed.to_string());
    }
    lines.join("\n")
}

/// Matches a heading like `<h2 class="ltx_title ltx_title_section">`.
fn heading_level(lower_tag_name: &str) -> Option<usize> {
    match lower_tag_name {
        "h2" => Some(1),
        "h3" => Some(2),
        "h4" => Some(3),
        _ => None,
    }
}

/// Extracts `(level, title)` for every LaTeXML heading with its position.
fn headings(html: &str) -> Vec<(usize, usize, String)> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(rel) = lower[from..].find("ltx_title") {
        let pos = from + rel;
        // Walk back to the tag that carries this class.
        let Some(open_rel) = lower[..pos].rfind('<') else {
            break;
        };
        let tag_end = match lower[open_rel..].find('>') {
            Some(e) => open_rel + e,
            None => break,
        };
        let tag = &lower[open_rel + 1..tag_end];
        let name: String = tag.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        if let Some(level) = heading_level(&name) {
            let body_start = tag_end + 1;
            let close_tag = format!("</{name}>");
            if let Some(rel_close) = lower[body_start..].find(&close_tag) {
                let body_end = body_start + rel_close;
                let title = tidy_lines(&strip_tags(&html[body_start..body_end]));
                let title = title.replace('\n', " ");
                if !title.is_empty() {
                    out.push((level, open_rel, title));
                }
                from = body_end + close_tag.len();
                continue;
            }
        }
        from = pos + 1;
    }
    out
}

fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            other if !in_tag => out.push(other),
            _ => {}
        }
    }
    decode_entities(&out)
}

/// Splits a heading like `2.1 Model architecture`, `IV World model-based control`
/// or `V-C Closed loop experiments` into (`2.1`, ...), (`IV`, ...), (`V-C`, ...).
pub fn split_number(title: &str) -> (String, String) {
    let title = title.trim();
    let mut numeric = String::new();
    for ch in title.chars() {
        if ch.is_ascii_digit() || ch == '.' || ch == '-' {
            numeric.push(ch);
        } else {
            break;
        }
    }
    let numeric = numeric.trim_end_matches(['.', '-']).to_string();
    if !numeric.is_empty() && title.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
        // `numeric` is an ASCII prefix, so its byte length is the byte offset in `title`.
        let rest = title[numeric.len().min(title.len())..]
            .trim_start_matches(['.', '-', ' '])
            .to_string();
        return (numeric, rest);
    }
    // Roman-numeral sections (`IV`, `IV-A`, `VI-B`), written uppercase like
    // arXiv HTML headings do. A token only counts when followed by a boundary
    // so ordinary words such as `Introduction` or `Model` are never split.
    let token: String = title.chars().take_while(|c| c.is_ascii_uppercase()).collect();
    let is_roman = !token.is_empty()
        && token.len() <= 8
        && token.chars().all(|c| matches!(c, 'I' | 'V' | 'X' | 'L' | 'C' | 'D' | 'M'));
    if is_roman {
        let after = &title[token.len()..];
        let mut chars = after.chars();
        let Some(sep) = chars.next() else {
            return (token, String::new());
        };
        if !matches!(sep, ' ' | '.' | ':' | '：' | '—' | '-') {
            return (String::new(), title.to_string());
        }
        let mut number = token;
        let mut rest: String = chars.collect();
        if sep == '-' {
            if let Some(c) = rest.chars().next() {
                if c.is_ascii_uppercase() {
                    let boundary = rest[c.len_utf8()..].chars().next();
                    if boundary.is_none()
                        || matches!(
                            boundary,
                            Some(' ') | Some('.') | Some(':') | Some('：') | Some('—') | Some('-')
                        )
                    {
                        number.push('-');
                        number.push(c);
                        rest = rest[c.len_utf8()..].to_string();
                    }
                }
            }
        }
        let rest = rest.trim_start_matches(['.', '-', ' ', ':']).to_string();
        return (number, rest);
    }
    (String::new(), title.to_string())
}

/// Section list from the HTML rendering, with the abstract first.
pub fn parse_sections(html: &str) -> Vec<SectionText> {
    let mut out: Vec<SectionText> = Vec::new();
    let lower = html.to_ascii_lowercase();
    if let Some(rel) = lower.find("ltx_abstract") {
        let start = lower[rel..].find('>').map(|e| rel + e + 1).unwrap_or(rel);
        let end = lower[start..]
            .find("ltx_section")
            .map(|p| start + p)
            .unwrap_or(html.len());
        let body = tidy_lines(&html_to_text(&html[start..end]));
        if !body.is_empty() {
            out.push(SectionText {
                number: String::new(),
                title: "Abstract".to_string(),
                text: strip_abstract_label(&body),
                page: 1,
            });
        }
    }
    let heads = headings(html);
    for (idx, (level, pos, title)) in heads.iter().enumerate() {
        if *level > 2 {
            continue;
        }
        let body_start = lower[*pos..].find('>').map(|e| pos + e + 1).unwrap_or(*pos);
        let body_end = heads
            .iter()
            .skip(idx + 1)
            .find(|(next_level, _, _)| *next_level <= *level)
            .map(|(_, next_pos, _)| *next_pos)
            .unwrap_or(html.len());
        let text = if body_end > body_start {
            tidy_lines(&html_to_text(&html[body_start..body_end]))
        } else {
            String::new()
        };
        let (number, cleaned) = split_number(title);
        out.push(SectionText {
            number,
            title: cleaned,
            text,
            page: 0,
        });
    }
    out
}

fn normalize_title(title: &str) -> String {
    let (_, rest) = split_number(title);
    let mut out = String::new();
    for ch in rest.chars() {
        if ch.is_alphanumeric() {
            for c in ch.to_lowercase() {
                out.push(c);
            }
        }
    }
    out
}

fn normalize_page(page: &str) -> String {
    let mut out = String::new();
    for ch in page.chars() {
        if ch.is_alphanumeric() {
            for c in ch.to_lowercase() {
                out.push(c);
            }
        }
    }
    out
}

/// Finds the first page (1-based) that contains each section heading.
///
/// Returns one entry per section, interpolating when a heading cannot be found
/// (`None` before the fill). Pages never go backwards.
pub fn align_pages(pages: &[String], sections: &[SectionText]) -> Vec<Option<i64>> {
    let normalized: Vec<String> = pages.iter().map(|p| normalize_page(p)).collect();
    let mut out: Vec<Option<i64>> = Vec::with_capacity(sections.len());
    let mut cursor = 0usize;
    for section in sections {
        let needle = normalize_title(&section.title);
        if needle.len() < 6 || normalized.is_empty() {
            out.push(None);
            continue;
        }
        let mut found = None;
        for (idx, page) in normalized.iter().enumerate().skip(cursor) {
            if page.contains(&needle) {
                found = Some((idx + 1) as i64);
                cursor = idx;
                break;
            }
        }
        out.push(found);
    }
    fill_gaps(&mut out, pages.len() as i64);
    out
}

/// Interpolates missing anchors and clamps everything into `1..=page_count`.
fn fill_gaps(pages: &mut [Option<i64>], page_count: i64) {
    let count = pages.len();
    let mut idx = 0usize;
    while idx < count {
        if pages[idx].is_some() {
            idx += 1;
            continue;
        }
        let prev = pages[..idx].iter().rev().flatten().next().copied();
        let next_idx = pages[idx..].iter().position(|p| p.is_some()).map(|p| idx + p);
        let next = next_idx.and_then(|p| pages[p]);
        let value = match (prev, next) {
            (Some(a), Some(b)) => {
                let span = (next_idx.unwrap_or(idx) - idx + 1) as i64;
                a + ((b - a) * (1)).div_euclid(span.max(1))
            }
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => 1,
        };
        pages[idx] = Some(value);
        idx += 1;
    }
    let mut last = 1i64;
    for slot in pages.iter_mut() {
        let value = slot.unwrap_or(last).clamp(1, page_count.max(1));
        let value = value.max(last);
        *slot = Some(value);
        last = value;
    }
}

/// Chapter tree for the viewer: one chapter per top-level section.
pub fn build_index(meta: &PaperMeta, sections: &[SectionText]) -> Index {
    let mut chapters: Vec<Chapter> = Vec::new();
    let mut chapter_pages: Vec<i64> = Vec::new();
    for section in sections {
        let page = section.page.max(1);
        let (number, title) = if section.number.is_empty() {
            (String::new(), section.title.clone())
        } else {
            split_number(&format!("{} {}", section.number, section.title))
        };
        let depth = number.matches('.').count();
        if depth == 0 {
            chapters.push(Chapter {
                number: number.clone(),
                title: title.clone(),
                sections: Vec::new(),
            });
            chapter_pages.push(page);
            continue;
        }
        if chapters.is_empty() {
            chapters.push(Chapter {
                number: number.split('.').next().unwrap_or_default().to_string(),
                title: "论文".to_string(),
                sections: Vec::new(),
            });
            chapter_pages.push(page);
        }
        if let Some(chapter) = chapters.last_mut() {
            chapter.sections.push(Section {
                number,
                title,
                book_page: page,
                pdf_page: page,
                pages: Default::default(),
            });
        }
    }
    // Top-level sections without subsections still need one clickable row.
    for (idx, chapter) in chapters.iter_mut().enumerate() {
        if chapter.sections.is_empty() {
            let page = chapter_pages.get(idx).copied().unwrap_or(1);
            chapter.sections.push(Section {
                number: chapter.number.clone(),
                title: chapter.title.clone(),
                book_page: page,
                pdf_page: page,
                pages: Default::default(),
            });
        }
    }
    Index {
        textbook: TextbookInfo {
            title: meta.title.clone(),
            author: meta.authors.join(", "),
            pdf_file: PDF_FILE.to_string(),
            page_offset: 0,
        },
        textbooks: Vec::new(),
        chapters,
        episodes: Vec::new(),
        supplements: Vec::new(),
    }
}

/// Splits `text` into chunks of at most `max` bytes on sentence bounds,
/// never cutting inside a multi-byte character.
pub fn split_text(text: &str, max: usize, min: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    for line in text.lines() {
        let mut rest = line.trim();
        while !rest.is_empty() {
            let budget = max.saturating_sub(current.len()).max(min);
            let take = floor_char_boundary(rest, rest.len().min(budget));
            // Prefer the last sentence end inside the budget, as long as it
            // leaves a chunk worth keeping.
            let boundary = rest[..take]
                .char_indices()
                .filter(|(_, c)| matches!(c, '。' | '！' | '？' | '.' | '!' | '?' | ';' | '；'))
                .map(|(i, c)| i + c.len_utf8())
                .filter(|b| *b >= min.min(take))
                .last()
                .unwrap_or(take);
            if !current.is_empty() && current.len() + boundary > max {
                chunks.push(std::mem::take(&mut current));
            }
            current.push_str(&rest[..boundary]);
            current.push(' ');
            rest = rest[boundary..].trim_start();
        }
    }
    if !current.trim().is_empty() {
        chunks.push(current);
    }
    chunks
        .into_iter()
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
        .collect()
}

/// Largest byte index `<= n` that is a char boundary of `s`.
pub fn floor_char_boundary(s: &str, n: usize) -> usize {
    if n >= s.len() {
        return s.len();
    }
    let mut i = n;
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Retrieval chunks for a paper: one or more per section, anchored to its page.
pub fn chunks_from_sections(sections: &[SectionText]) -> Vec<Chunk> {
    let mut out = Vec::new();
    for section in sections {
        let text = section.text.trim();
        if text.is_empty() {
            continue;
        }
        let label = if section.number.is_empty() {
            section.title.clone()
        } else {
            format!("{} {}", section.number, section.title)
        };
        for part in split_text(text, CHUNK_MAX_CHARS, CHUNK_MIN_CHARS) {
            // The section body usually starts with its own heading again; keep
            // the label once, it is what the model quotes back as the anchor.
            let part = part.trim_start();
            let body = part.strip_prefix(&label).unwrap_or(part).trim_start().to_string();
            out.push(Chunk {
                episode_id: String::new(),
                t_start: 0.0,
                t_end: 0.0,
                section: if section.number.is_empty() {
                    Some(section.title.clone())
                } else {
                    Some(section.number.clone())
                },
                pdf_page: Some(section.page.max(1)),
                text: format!("{label}\n{body}"),
            });
        }
    }
    out
}

pub fn write_meta(dir: &Path, meta: &PaperMeta) -> Result<(), String> {
    let json = serde_json::to_string_pretty(meta).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(META_FILE), json).map_err(|e| format!("无法写入 paper.json: {e}"))
}

pub fn read_meta(dir: &Path) -> Option<PaperMeta> {
    let raw = std::fs::read_to_string(dir.join(META_FILE)).ok()?;
    serde_json::from_str(&raw).ok()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PaperText {
    #[serde(default)]
    pub sections: Vec<SectionText>,
}

pub fn write_text(dir: &Path, sections: &[SectionText]) -> Result<(), String> {
    let json = serde_json::to_string(&PaperText {
        sections: sections.to_vec(),
    })
    .map_err(|e| e.to_string())?;
    std::fs::write(dir.join(TEXT_FILE), json).map_err(|e| format!("无法写入 paper_text.json: {e}"))
}

/// Chunks read back from `paper_text.json` (used by the course indexer).
pub fn chunks_from_dir(dir: &Path) -> Vec<Chunk> {
    let Ok(raw) = std::fs::read_to_string(dir.join(TEXT_FILE)) else {
        return Vec::new();
    };
    let Ok(text) = serde_json::from_str::<PaperText>(&raw) else {
        return Vec::new();
    };
    chunks_from_sections(&text.sections)
}

/// Metadata + page count for the UI's course status line.
/// Sections stored by the importer, used for the AI overview.
pub fn read_sections(dir: &Path) -> Vec<SectionText> {
    let Ok(raw) = std::fs::read_to_string(dir.join(TEXT_FILE)) else {
        return Vec::new();
    };
    let mut sections = serde_json::from_str::<PaperText>(&raw)
        .map(|text| text.sections)
        .unwrap_or_default();
    for section in &mut sections {
        if section.number.is_empty() {
            let (number, title) = split_number(&section.title);
            if !number.is_empty() {
                section.number = number;
                if !title.is_empty() {
                    section.title = title;
                }
            }
        }
    }
    sections
}

/// One-shot overview of a paper, cached in SQLite.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperTerm {
    #[serde(default)]
    pub term: String,
    #[serde(default)]
    pub meaning: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperSummary {
    #[serde(default)]
    pub tldr: String,
    #[serde(default)]
    pub problem: String,
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub results: Vec<String>,
    #[serde(default)]
    pub limitations: Vec<String>,
    #[serde(default)]
    pub terms: Vec<PaperTerm>,
}

pub const INSIGHTS_SYSTEM: &str = concat!(
    "你是资深研究者，负责给论文写结构化速览。只依据给定的标题、摘要与正文片段，",
    "不要编造数值、实验条件或作者未声称的结论；信息不足时写「原文未说明」。",
    "用中文输出，公式保留 LaTeX。只输出一个 JSON 对象，不要代码块。"
);

/// Prompt for the overview: metadata + abstract + section headings + a slice
/// of body text (the abstract alone is often too thin for method/results).
pub fn insights_prompt(meta: &PaperMeta, sections: &[SectionText]) -> String {
    let mut out = String::new();
    out.push_str(&format!("标题：{}\n", meta.title));
    if !meta.authors.is_empty() {
        out.push_str(&format!("作者：{}\n", meta.authors.join("; ")));
    }
    if let Some(year) = meta.year {
        out.push_str(&format!("年份：{year}\n"));
    }
    out.push_str(&format!("摘要：{}\n\n", meta.abstract_.trim()));
    out.push_str("章节结构：\n");
    for section in sections.iter().take(40) {
        out.push_str(&format!("- {} {}\n", section.number, section.title));
    }
    out.push_str("\n正文片段：\n");
    let mut budget = 6_000usize;
    for section in sections {
        if budget == 0 {
            break;
        }
        let text = section.text.trim();
        if text.is_empty() {
            continue;
        }
        let take = text.chars().take(budget.min(2_500)).collect::<String>();
        budget = budget.saturating_sub(take.chars().count());
        out.push_str(&format!("### {} {}\n{}\n\n", section.number, section.title, take));
    }
    out.push_str("请输出 JSON（字段尽量短，整个对象不超过 800 字）：");
    out.push_str(
        "{\"tldr\": \"两三句话以内\", \"problem\": \"一句话\", \"method\": \"两三句话\", ",
    );
    out.push_str("\"results\": [\"最多 3 条，每条一句话\"], ");
    out.push_str("\"limitations\": [\"最多 3 条\"], ");
    out.push_str("\"terms\": [{\"term\": \"术语\", \"meaning\": \"一句话解释\"}]}\n");
    out.push_str("术语最多 8 条。不要重复正文，不要列举实验细节之外的推测。\n");
    out
}

/// Parses the overview JSON, tolerating code fences and stray prose.
pub fn parse_insights(raw: &str) -> Result<PaperSummary, String> {
    let start = raw
        .find('{')
        .ok_or_else(|| "模型没有返回 JSON".to_string())?;
    let end = raw.rfind('}').ok_or_else(|| "模型返回的 JSON 不完整".to_string())?;
    if end <= start {
        return Err("模型返回的 JSON 不完整".to_string());
    }
    let value: serde_json::Value = serde_json::from_str(&raw[start..=end])
        .map_err(|e| format!("速览 JSON 解析失败: {e}"))?;
    let text = |key: &str| {
        value
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let list = |key: &str| {
        value
            .get(key)
            .and_then(|v| v.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let summary = PaperSummary {
        tldr: text("tldr"),
        problem: text("problem"),
        method: text("method"),
        results: list("results"),
        limitations: list("limitations"),
        terms: value
            .get("terms")
            .and_then(|v| v.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let term = item.get("term")?.as_str()?.trim().to_string();
                        let meaning = item.get("meaning")?.as_str()?.trim().to_string();
                        (!term.is_empty()).then_some(PaperTerm { term, meaning })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
    };
    if summary.tldr.is_empty() && summary.problem.is_empty() {
        return Err("速览内容为空".to_string());
    }
    Ok(summary)
}

pub fn describe(dir: &Path) -> Option<(PaperMeta, usize)> {
    let meta = read_meta(dir)?;
    let sections = std::fs::read_to_string(dir.join(TEXT_FILE))
        .ok()
        .and_then(|raw| serde_json::from_str::<PaperText>(&raw).ok())
        .map(|text| text.sections.len())
        .unwrap_or(0);
    Some((meta, sections))
}

// ---------------------------------------------------------------- network & io

/// HTTP client for arXiv. Honours `MATRIXSTUDY_PROXY` (e.g. a local proxy) so
/// networks where arxiv.org is only reachable through a proxy keep working.
pub fn client() -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .user_agent("MatrixStudy/0.1 (paper reader; +https://github.com/hhgl/matrix-study)")
        .timeout(std::time::Duration::from_secs(120));
    if let Ok(proxy) = std::env::var("MATRIXSTUDY_PROXY") {
        let proxy = proxy.trim();
        if !proxy.is_empty() {
            builder = builder
                .proxy(reqwest::Proxy::all(proxy).map_err(|e| format!("代理地址无效：{e}"))?);
        }
    }
    builder.build().map_err(|e| e.to_string())
}

pub async fn fetch_text(client: &reqwest::Client, url: &str) -> Result<String, String> {
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("请求 {url} 失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("{url} 返回 HTTP {}", resp.status()));
    }
    resp.text().await.map_err(|e| format!("读取 {url} 失败：{e}"))
}

/// Fetches the LaTeXML rendering, when arXiv has one for this paper.
pub async fn fetch_html(
    client: &reqwest::Client,
    id: &str,
) -> Result<Option<String>, String> {
    let url = format!("{HTML_URL}{id}");
    match client.get(&url).send().await {
        Ok(resp) if resp.status().is_success() => {
            let body = resp.text().await.map_err(|e| e.to_string())?;
            if body.contains("ltx_section") || body.contains("ltx_abstract") {
                Ok(Some(body))
            } else {
                Ok(None)
            }
        }
        _ => Ok(None),
    }
}

/// Fetches PDF bytes, rejecting anything that is not actually a PDF.
pub async fn fetch_pdf(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("下载 PDF 失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("下载 PDF 失败：HTTP {}", resp.status()));
    }
    let bytes = resp.bytes().await.map_err(|e| format!("读取 PDF 失败：{e}"))?;
    if !bytes.starts_with(b"%PDF-") {
        return Err("arXiv 返回的不是 PDF（可能需要验证，或该论文没有公开 PDF）".to_string());
    }
    Ok(bytes.to_vec())
}

/// Writes verified PDF bytes to disk.
pub fn save_pdf(bytes: &[u8], dest: &Path) -> Result<u64, String> {
    if !bytes.starts_with(b"%PDF-") {
        return Err("不是有效的 PDF".to_string());
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("无法创建目录：{e}"))?;
    }
    std::fs::write(dest, bytes).map_err(|e| format!("无法写入 PDF：{e}"))?;
    Ok(bytes.len() as u64)
}

/// Downloads the paper PDF from arXiv and saves it.
pub async fn download_pdf(
    client: &reqwest::Client,
    id: &str,
    dest: &Path,
) -> Result<u64, String> {
    let bytes = fetch_pdf(client, &format!("{PDF_URL}{id}")).await?;
    save_pdf(&bytes, dest)
}

/// Per-page plain text, used to anchor section headings to PDF pages.
pub fn pdf_page_texts(path: &Path) -> Result<Vec<String>, String> {
    pdf_extract::extract_text_by_pages(path).map_err(|e| format!("解析 PDF 失败：{e}"))
}

/// Reads `<meta name="…" content="…">` values (arXiv puts the citation tags there).
pub fn meta_content(html: &str, name: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let needle = format!("name=\"{}\"", name.to_ascii_lowercase());
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(rel) = lower[from..].find(&needle) {
        let pos = from + rel;
        let open = lower[..pos].rfind('<').unwrap_or(0);
        let close = lower[pos..].find('>').map(|c| pos + c).unwrap_or(lower.len());
        let tag = &html[open..close.min(html.len())];
        if let Some(value) = attr_value(tag, "content") {
            if !value.trim().is_empty() {
                out.push(decode_entities(value.trim()));
            }
        }
        from = close.max(pos + 1);
    }
    out
}

fn attr_value(tag: &str, attr: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let needle = format!("{attr}=\"");
    let pos = lower.find(&needle)?;
    let rest = &tag[pos + needle.len()..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn meta_charset_ok(html: &str) -> bool {
    !html.trim().is_empty()
}

/// Parses the arXiv abstract page into metadata.
pub fn parse_abs_page(html: &str, id: &str) -> Result<PaperMeta, String> {
    if !meta_charset_ok(html) {
        return Err("arXiv 返回了空页面".to_string());
    }
    let title = meta_content(html, "citation_title")
        .into_iter()
        .next()
        .or_else(|| {
            let lower = html.to_ascii_lowercase();
            let open = lower.find("<title>")? + "<title>".len();
            let close = lower[open..].find("</title>")? + open;
            let raw = decode_entities(&html[open..close]);
            let raw = raw.trim();
            let raw = raw.split("] ").nth(1).unwrap_or(raw).trim().to_string();
            if raw.is_empty() {
                None
            } else {
                Some(raw)
            }
        })
        .ok_or_else(|| "无法从 arXiv 页面解析标题".to_string())?;
    let authors = meta_content(html, "citation_author");
    let date = meta_content(html, "citation_date")
        .into_iter()
        .next()
        .unwrap_or_default();
    let year = date
        .chars()
        .filter(|c| c.is_ascii_digit())
        .take(4)
        .collect::<String>();
    let year = if year.len() == 4 { year.parse().ok() } else { None };
    let abstract_ = abstract_block(html)
        .or_else(|| meta_content(html, "description").into_iter().next())
        .unwrap_or_default();
    Ok(PaperMeta {
        arxiv_id: id.to_string(),
        title: title.trim().to_string(),
        authors,
        abstract_: strip_abstract_label(&abstract_),
        year,
        venue: String::new(),
        source_url: format!("{ABS_URL}{id}"),
        has_html: false,
    })
}

/// Strips a leading "Abstract:" label that pages sometimes include.
fn strip_abstract_label(text: &str) -> String {
    let trimmed = text.trim();
    for prefix in ["Abstract:", "Abstract.", "ABSTRACT:", "Abstract", "摘要：", "摘要:"] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return rest.trim_start_matches([':', '：', ' ', '.']).trim_start().to_string();
        }
    }
    trimmed.to_string()
}

fn abstract_block(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let pos = lower.find("abstract mathjax")?;
    let open = lower[pos..].find('>').map(|e| pos + e + 1)?;
    let end = lower[open..].find("</blockquote>").map(|e| open + e)?;
    let text = tidy_lines(&html_to_text(&html[open..end]));
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Fallback for papers without an HTML rendering: one section per page, titled
/// with the first line of the page.
pub fn sections_from_pages(pages: &[String]) -> Vec<SectionText> {
    pages
        .iter()
        .enumerate()
        .map(|(idx, page)| {
            let text = tidy_lines(&decode_entities(page));
            let title = text
                .lines()
                .find(|l| l.chars().count() > 3)
                .map(|l| {
                    let mut t = l.trim().to_string();
                    if t.chars().count() > 60 {
                        t = t.chars().take(60).collect::<String>() + "…";
                    }
                    t
                })
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| format!("第 {} 页", idx + 1));
            SectionText {
                number: (idx + 1).to_string(),
                title,
                text,
                page: (idx + 1) as i64,
            }
        })
        .collect()
}

/// Stitches the pieces together: metadata + HTML sections + PDF page anchors.
pub fn compose(
    meta: &mut PaperMeta,
    html: Option<&str>,
    pages: &[String],
) -> (Index, Vec<SectionText>) {
    let mut sections = match html {
        Some(html) if !html.is_empty() => parse_sections(html),
        _ => sections_from_pages(pages),
    };
    meta.has_html = html.is_some_and(|h| !h.is_empty());
    if !pages.is_empty() && meta.has_html {
        let anchors = align_pages(pages, &sections);
        for (section, anchor) in sections.iter_mut().zip(anchors) {
            section.page = anchor.unwrap_or(1);
        }
    }
    let index = build_index(meta, &sections);
    (index, sections)
}

// ─────────────────────────────────────────────────────────────────────────────
// Local papers: a PDF the user already has, without an arXiv page
// ─────────────────────────────────────────────────────────────────────────────

/// The first page of a paper, as `pdf_page_texts` returns it: the title is
/// the largest text on top, then the authors, then the abstract. Plain text
/// extraction loses the font sizes, so the title is read as the lines above
/// the first author line — a line joined by "and"/","/"·" that is followed by
/// an affiliation, an email or an "Abstract" marker.
pub fn local_paper_meta(pages: &[String], file_stem: &str) -> PaperMeta {
    let first = pages.first().map(String::as_str).unwrap_or("");
    let lines: Vec<&str> = first.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let abstract_at = lines
        .iter()
        .position(|line| {
            let lower = line.to_ascii_lowercase();
            lower.starts_with("abstract") || lower.starts_with("a b s t r a c t")
        })
        .unwrap_or(lines.len());
    // Where the author block starts: the first line that looks like names
    // (several word tokens, an "and"/","/"·" separator, at most one email).
    let author_at = lines
        .iter()
        .take(abstract_at)
        .enumerate()
        .filter(|(_, line)| !line.starts_with("arXiv:"))
        .find(|(_, line)| looks_like_author_line(line))
        .map(|(idx, _)| idx)
        .unwrap_or(abstract_at.min(1));
    let title = lines[..author_at]
        .iter()
        .filter(|line| !line.starts_with("arXiv:") && !line.contains("arXiv:"))
        .cloned()
        .collect::<Vec<_>>()
        .join(" ");
    // when nothing is left above the authors, the whole page is the title
    // candidate again (scanned PDFs, no author line found)
    let mut authors: Vec<String> = Vec::new();
    for line in &lines[author_at..abstract_at] {
        if !authors.is_empty() && (is_affiliation_line(line) || !looks_like_author_line(line)) {
            break;
        }
        authors.extend(split_author_names(line));
    }
    authors.dedup();
    // drop the "Abstract"/"Abstract—"/"A B S T R A C T" marker line itself,
    // but keep the text that follows it on the same line
    let body = lines[abstract_at..].join(" ");
    let abstract_ = body
        .trim()
        .strip_prefix("A B S T R A C T")
        .or_else(|| body.trim().strip_prefix("Abstract"))
        .unwrap_or(body.trim())
        .trim_start_matches(['—', '–', ':', '-', ' ', '.'])
        .trim()
        .to_string();
    PaperMeta {
        arxiv_id: String::new(),
        title: if title.is_empty() {
            file_stem.to_string()
        } else {
            title
        },
        authors: authors.into_iter().filter(|a| !a.is_empty()).collect(),
        abstract_,
        year: None,
        venue: String::new(),
        source_url: String::new(),
        has_html: false,
    }
}

/// True for a line of person names: at least two capitalized words and a
/// name separator, without sentence punctuation. Used to find where the
/// author block of a title page begins.
fn looks_like_author_line(line: &str) -> bool {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.len() < 2 || tokens.len() > 40 || line.ends_with(['.', '!', '?']) {
        return false;
    }
    // people are listed with separators: commas, "and", middots
    let separators = line
        .chars()
        .filter(|c| matches!(c, ',' | '·' | '、' | ';'))
        .count()
        + line.matches(" and ").count();
    let capitalized = tokens
        .iter()
        .filter(|t| t.chars().next().is_some_and(char::is_uppercase))
        .count();
    let has_email = line.contains('@');
    let has_affiliation_keyword = {
        let lower = line.to_ascii_lowercase();
        ["university", "institute", "department", "laboratory", "school", "college", "center", "centre"]
            .iter()
            .any(|k| lower.contains(k))
    };
    (separators >= 1 && capitalized >= 2 && capitalized * 2 >= tokens.len()) || has_email || has_affiliation_keyword
}

/// An affiliation (not names): a named organisation, or an e-mail address
/// on a line of its own.
fn is_affiliation_line(line: &str) -> bool {
    if line.contains('@') {
        return true;
    }
    let lower = line.to_ascii_lowercase();
    ["university", "institute", "department", "laboratory", "school", "college", "center", "centre", "research", "inc.", "corp", "gmbh", "academy"]
        .iter()
        .any(|k| lower.contains(k))
}

/// Splits an author line into individual names, dropping affiliations and
/// e-mail addresses.
fn split_author_names(line: &str) -> Vec<String> {
    line.split(['·', '、', ';'])
        .flat_map(|part| part.split(" and "))
        .flat_map(|part| part.split(','))
        .map(|name| name.trim_matches(|c: char| c.is_ascii_digit() || c == '*' || c == '†' || c == '‡' || c.is_whitespace()))
        .filter(|name| {
            !name.is_empty()
                && !name.contains('@')
                && !name.contains("University")
                && !name.contains("Institute")
                && name.chars().any(char::is_alphabetic)
        })
        .map(str::to_string)
        .collect()
}

/// Builds the reading tree of a local paper: one section per PDF page,
/// unless the PDF carries a bookmark outline (some papers do), in which
/// case the outline supplies the headings and page anchors.
pub fn compose_local(meta: &PaperMeta, pages: &[String], outline: &[(usize, String, u32)]) -> (Index, Vec<SectionText>) {
    let mut sections = if outline.is_empty() {
        sections_from_pages(pages)
    } else {
        outline
            .iter()
            .filter(|(_, title, _)| !title.trim().is_empty())
            .map(|(_, title, page)| {
                let page = i64::from((*page).max(1));
                let text = pages
                    .get(usize::try_from(page - 1).unwrap_or(0))
                    .cloned()
                    .unwrap_or_default();
                SectionText {
                    number: String::new(),
                    title: title.trim().to_string(),
                    text,
                    page,
                }
            })
            .collect()
    };
    if !outline.is_empty() {
        renumber_outline(&mut sections, outline);
    }
    let meta = meta.clone();
    (build_index(&meta, &sections), sections)
}

/// Gives every outline entry a `N` / `N.M` / `N.M.K` number from its depth,
/// so `build_index` can nest them (it groups by the number of dots). A title
/// that already starts with a number keeps it, and resets the counters of
/// the levels below it.
fn renumber_outline(sections: &mut [SectionText], outline: &[(usize, String, u32)]) {
    // counters[depth] = last number used at that outline depth
    let mut counters: Vec<usize> = Vec::new();
    for (section, (depth, _, _)) in sections.iter_mut().zip(outline) {
        let (number, rest) = split_number(&section.title);
        let (number, title) = if number.is_empty() {
            let level = *depth;
            if counters.len() <= level {
                counters.resize(level + 1, 0);
            }
            counters[level] += 1;
            counters.truncate(level + 1);
            (counters[..=level].iter().map(usize::to_string).collect::<Vec<_>>().join("."), section.title.clone())
        } else {
            (number, rest)
        };
        section.number = number;
        section.title = title;
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Discover: the arXiv API feed (what alphaXiv's "探索" page is built from)
// ─────────────────────────────────────────────────────────────────────────────

/// One paper in a feed, i.e. the row of a discovery list.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FeedPaper {
    pub arxiv_id: String,
    pub title: String,
    pub authors: Vec<String>,
    #[serde(rename = "abstract")]
    pub abstract_: String,
    /// `2026-11-18` (submitted date, first 10 chars of the API timestamp).
    pub published: String,
    pub primary_category: String,
    pub categories: Vec<String>,
    /// Free-text note the authors attach (pages, venue, "accepted at …").
    pub comment: String,
    pub journal_ref: String,
    pub doi: String,
    /// Version-stripped id (`2310.06825`), for the import step.
    pub version: String,
}

/// The list a discovery query returns.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Feed {
    pub query: String,
    pub total: u64,
    pub papers: Vec<FeedPaper>,
}

pub const API_URL: &str = "https://export.arxiv.org/api/query";

/// Normalises free text into an arXiv API `search_query` value.
///
/// * `au:LeCun` or `au:"Yann LeCun"` are passed through as-is.
/// * `cat:cs.LG`, `all:transformer`, `ti:attention` likewise.
/// * anything else is treated as a plain keyword search over title/abstract,
///   because that is what a reader means when typing `sliding window attention`.
pub fn feed_query(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if explicit_feed_query(trimmed) {
        return trimmed.to_string();
    }
    if let Some(id) = arxiv_id(trimmed) {
        return format!("id:{id}");
    }
    // A bare author name is ambiguous; arXiv's own search treats "Name Surname"
    // as a title/abstract keyword search, so we do the same and let the user
    // write `au:` when they really want the author.
    format!("all:{}", quote_query(trimmed))
}

fn explicit_feed_query(text: &str) -> bool {
    let lower = text.trim_start().to_ascii_lowercase();
    let lower = lower.trim_start_matches('(').trim_start();
    ["au:", "ti:", "abs:", "cat:", "all:", "id:", "co:"]
        .iter().any(|prefix| lower.starts_with(prefix))
}

fn radio_map_terms(text: &str) -> Option<Vec<String>> {
    let topic = text.trim().trim_matches(|c| matches!(c, '。' | '？' | '?' | '！' | '!'));
    let topic = topic.strip_prefix("请").unwrap_or(topic);
    let topic = ["搜索", "查找", "找一下", "找"].into_iter()
        .find_map(|prefix| topic.strip_prefix(prefix)).unwrap_or(topic).trim();
    let topic = ["相关的论文", "相关论文", "的论文", "论文", "文献"].into_iter()
        .find_map(|suffix| topic.strip_suffix(suffix)).unwrap_or(topic).trim();
    match topic {
        "无线电地图" | "无线电地图估计" | "无线电环境地图" | "频谱制图" => Some(
            ["radio map", "spectrum cartography", "radio environment map"]
                .into_iter().map(str::to_string).collect(),
        ),
        _ => None,
    }
}

pub(crate) fn parse_topic_terms(reply: &str) -> Result<Vec<String>, String> {
    let reply = reply.trim();
    let json = reply.strip_prefix("```json").or_else(|| reply.strip_prefix("```"))
        .and_then(|body| body.strip_suffix("```")).unwrap_or(reply).trim();
    let terms: Vec<String> = serde_json::from_str(json)
        .map_err(|_| "模型未能提取检索术语，请试试英文关键词。".to_string())?;
    let mut seen = std::collections::HashSet::new();
    let terms: Vec<String> = terms.into_iter().filter_map(|term| {
        let term = collapse_spaces(term.trim());
        let valid = term.len() <= 96 && term.chars().any(|c| c.is_ascii_alphabetic())
            && term.chars().all(|c| c.is_ascii_alphanumeric() || " -_./+".contains(c));
        if valid && seen.insert(term.to_ascii_lowercase()) { Some(term) } else { None }
    }).take(4).collect();
    if terms.is_empty() {
        return Err("模型未能提取有效的英文检索术语，请试试英文关键词。".into());
    }
    Ok(terms)
}

/// Quotes a free-text query so multi-word phrases survive as one phrase.
fn quote_query(text: &str) -> String {
    let cleaned: String = text
        .chars()
        .filter(|c| !matches!(c, '"' | '\\' | '\n' | '\r'))
        .collect::<String>()
        .trim()
        .to_string();
    if cleaned.contains(' ') {
        format!("\"{cleaned}\"")
    } else {
        cleaned
    }
}

/// Which feed to read: a search, a category listing, or an author.
#[derive(Debug, Clone, PartialEq)]
pub enum FeedKind {
    Search(String),
    Topic(Vec<String>),
    Latest(String),
    Author(String),
}

impl FeedKind {
    pub fn from_input(input: &str, category: &str) -> FeedKind {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return FeedKind::Latest(category.to_string());
        }
        if let Some(author) = trimmed.strip_prefix("au:") {
            return FeedKind::Author(author.trim().trim_matches('"').to_string());
        }
        if let Some(terms) = radio_map_terms(trimmed) {
            return FeedKind::Topic(terms);
        }
        FeedKind::Search(trimmed.to_string())
    }

    pub(crate) fn needs_topic_translation(&self) -> bool {
        matches!(self, FeedKind::Search(text) if !explicit_feed_query(text)
            && text.chars().any(|c| matches!(c, '\u{3400}'..='\u{9fff}')))
    }

    /// The `search_query` parameter for the API.
    pub fn query(&self) -> String {
        match self {
            FeedKind::Search(text) => feed_query(text),
            FeedKind::Topic(terms) => {
                let clauses = terms.iter().flat_map(|term| {
                    let term = quote_query(term);
                    [format!("ti:{term}"), format!("abs:{term}")]
                }).collect::<Vec<_>>();
                format!("({})", clauses.join(" OR "))
            }
            FeedKind::Latest(category) => {
                if category.is_empty() {
                    "cat:cs.LG".to_string()
                } else {
                    format!("cat:{category}")
                }
            }
            FeedKind::Author(author) => {
                let author = author.trim();
                // `au:LeCun_Y` is the API's own "LastnameInitials" form; a bare
                // "Yann LeCun" works too. Quote names with spaces.
                if author.contains(' ') && !author.starts_with('"') {
                    format!("au:\"{author}\"")
                } else {
                    format!("au:{author}")
                }
            }
        }
    }
}

/// Parses one Atom `<entry>` of the API into a row.
pub fn parse_entry(entry: &str) -> Option<FeedPaper> {
    let id_url = child_text(entry, "id")?;
    let versioned = arxiv_id(&id_url)?;
    let version = versioned
        .split_once('v')
        .filter(|(stem, v)| !stem.is_empty() && !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()))
        .map(|(stem, _)| stem.to_string())
        .unwrap_or(versioned.clone());
    let mut published = child_text(entry, "published").unwrap_or_default();
    published.truncate(published.len().min(10));
    let primary_category = entry
        .find("<arxiv:primary_category")
        .and_then(|pos| {
            let tag = &entry[pos..];
            let end = tag.find('>')?;
            attr_value(&tag[..end], "term")
        })
        .unwrap_or_default();
    Some(FeedPaper {
        arxiv_id: id_url
            .rsplit('/')
            .next()
            .unwrap_or(&version)
            .trim()
            .to_string(),
        title: tidy_lines(&decode_entities(&child_text(entry, "title").unwrap_or_default())),
        authors: all_children_text(entry, "author")
            .into_iter()
            .map(|a| child_text(&a, "name").unwrap_or_default())
            .filter(|n| !n.is_empty())
            .collect(),
        abstract_: collapse_spaces(&tidy_lines(&decode_entities(
            &child_text(entry, "summary").unwrap_or_default(),
        ))),
        published,
        primary_category,
        categories: entry
            .match_indices("<category")
            .filter_map(|(pos, _)| {
                let tag = &entry[pos..];
                let end = tag.find('>')?;
                attr_value(&tag[..end], "term")
            })
            .collect(),
        comment: child_text(entry, "arxiv:comment").unwrap_or_default(),
        journal_ref: child_text(entry, "arxiv:journal_ref").unwrap_or_default(),
        doi: child_text(entry, "arxiv:doi").unwrap_or_default(),
        version,
    })
}

/// Parses a whole API response; returns the rows and the reported total.
pub fn parse_feed(xml: &str, query: &str) -> Feed {
    let total = xml
        .find("<opensearch:totalResults")
        .and_then(|pos| {
            let rest = &xml[pos..];
            let open = rest.find('>')? + 1;
            let close = rest[open..].find('<')? + open;
            rest[open..close].trim().parse().ok()
        })
        .unwrap_or(0);
    let papers = xml
        .split("<entry>")
        .skip(1)
        .filter_map(|entry| parse_entry(entry))
        .collect();
    Feed {
        query: query.to_string(),
        total,
        papers,
    }
}

/// Collapses runs of whitespace into one space (Atom text is wrapped).
fn collapse_spaces(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            last_space = true;
        } else {
            if last_space && !out.is_empty() {
                out.push(' ');
            }
            last_space = false;
            out.push(ch);
        }
    }
    out
}

/// Text of the first `<tag>…</tag>` child of `xml`, ignoring attributes.
fn child_text(xml: &str, tag: &str) -> Option<String> {
    let open_tag = format!("<{tag}");
    let pos = xml.find(&open_tag)?;
    let after = &xml[pos..];
    let open = after.find('>')? + 1;
    let close = after[open..].find(&format!("</{tag}>"))? + open;
    Some(after[open..close].to_string())
}

/// Every `<tag>…</tag>` block of `xml` (used for the `<author>` list).
fn all_children_text(xml: &str, tag: &str) -> Vec<String> {
    let open_tag = format!("<{tag}");
    let close_tag = format!("</{tag}>");
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(pos) = rest.find(&open_tag) {
        let after = &rest[pos..];
        let Some(open) = after.find('>') else { break };
        let open = open + 1;
        let Some(close_rel) = after[open..].find(&close_tag) else { break };
        let close = open + close_rel;
        out.push(after[open..close].to_string());
        rest = &after[close + close_tag.len()..];
    }
    out
}

/// One image of an HTML rendering, with the page-relative URL resolved against
/// `https://arxiv.org/html/<versioned id>/` (that is where arXiv serves the
/// figures; the `<img src>` in the page is already `idvN/file.png`, so a
/// version-less page still resolves correctly).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaperFigure {
    pub id: String,
    pub src: String,
    pub caption: String,
    /// 1-based position among the figures, in document order.
    pub index: usize,
}

/// Pulls the figures out of an HTML rendering: the `<figure class="ltx_figure">`
/// blocks with a real image (missing/placeholder images are skipped) and their
/// captions.
pub fn parse_figures(html: &str, versioned_id: &str) -> Vec<PaperFigure> {
    let mut out = Vec::new();
    let mut rest = html;
    let mut index = 0usize;
    while let Some(pos) = rest.find("<figure") {
        let after = &rest[pos..];
        let Some(close) = after.find("</figure>") else { break };
        let block = &after[..close];
        rest = &after[close + "</figure>".len()..];
        // Skip the sub-figure wrappers of a multi-part figure: the outer block
        // already carries the image list and the caption.
        if block.contains("ltx_figure_panel") && !block.contains("<figure") {
            continue;
        }
        let Some(src) = block
            .match_indices("<img")
            .filter_map(|(p, _)| {
                let tag = &block[p..];
                let end = tag.find('>')?;
                let tag = &tag[..end];
                if tag.contains("ltx_missing") {
                    return None;
                }
                attr_value(tag, "src")
            })
            .find(|src| !src.is_empty() && !src.contains("logo"))
        else {
            continue;
        };
        index += 1;
        let id = block
            .find("<figure")
            .and_then(|p| {
                let tag = &block[p..];
                let end = tag.find('>')?;
                attr_value(&tag[..end], "id")
            })
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| format!("fig-{index}"));
        let caption = block
            .find("<figcaption")
            .map(|p| {
                let after = &block[p..];
                let open = after.find('>').map(|e| e + 1).unwrap_or(0);
                let close = after[open..].find("</figcaption>").map(|c| open + c).unwrap_or(block.len());
                tidy_lines(&decode_entities(&strip_tags(&after[open..close])))
            })
            .unwrap_or_default();
        out.push(PaperFigure {
            id,
            src: format!("{HTML_URL}{versioned_id}/{src}"),
            caption,
            index,
        });
    }
    out
}

/// The first figure that is a real image (what a list row shows as thumbnail).
pub fn first_figure(figures: &[PaperFigure]) -> Option<&PaperFigure> {
    figures.iter().find(|f| !f.src.is_empty())
}

/// Reads one page of the arXiv API. `max` is clamped to the API's 2,000 cap;
/// listings are newest-first and searches are ranked by relevance.
pub async fn fetch_feed(
    client: &reqwest::Client,
    kind: &FeedKind,
    max: usize,
) -> Result<Feed, String> {
    let max = max.clamp(1, 2000);
    let query = kind.query();
    let sort = if matches!(kind, FeedKind::Latest(_) | FeedKind::Author(_)) {
        "submittedDate"
    } else {
        "relevance"
    };
    let url = format!(
        "{API_URL}?search_query={}&sortBy={sort}&sortOrder=descending&max_results={max}",
        urlencode(&query)
    );
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("连接 arXiv 失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("arXiv 返回 HTTP {}", resp.status()));
    }
    let xml = resp.text().await.map_err(|e| format!("读取 arXiv 响应失败：{e}"))?;
    if xml.trim().is_empty() || !xml.contains("<feed") {
        return Err("arXiv 返回了空结果（可能触发了限流，请稍后再试）".to_string());
    }
    Ok(parse_feed(&xml, &query))
}

/// Percent-encodes a query parameter value (the API wants `+` for spaces).
pub(crate) fn urlencode(value: &str) -> String {
    let mut out = String::with_capacity(value.len() * 2);
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b':' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(text: &str) -> String {
        text.to_string()
    }

    #[test]
    fn local_paper_meta_reads_title_authors_and_abstract_from_the_first_page() {
        let pages = vec![page(
            "arXiv:2310.06825v1 [cs.CL] 12 Oct 2023\n\
             Mixture-of-Loops Transformer:\n\
             A Zero-Shot Video Loop Composer\n\
             Lianghui Zhu, Shijie Wang, Xinggang Wang, Jinze Bai, Bo Wang, Xiang Bai\n\
             Huazhong University of Science & Technology, ByteDance Seed\n\
             Abstract\n\
             Video loops are short clips that repeat seamlessly. We compose them.",
        )];
        let meta = local_paper_meta(&pages, "loop");
        assert_eq!(meta.title, "Mixture-of-Loops Transformer: A Zero-Shot Video Loop Composer");
        assert_eq!(
            meta.authors,
            vec!["Lianghui Zhu", "Shijie Wang", "Xinggang Wang", "Jinze Bai", "Bo Wang", "Xiang Bai"]
        );
        assert!(meta.abstract_.starts_with("Video loops are short clips"));
        assert!(meta.abstract_.ends_with("We compose them."), "{}", meta.abstract_);
        assert_eq!(meta.arxiv_id, "");
    }

    #[test]
    fn local_paper_meta_falls_back_to_the_file_name_for_a_blank_first_page() {
        let meta = local_paper_meta(&["".to_string()], "scanned-paper");
        assert_eq!(meta.title, "scanned-paper");
        assert!(meta.authors.is_empty());
    }

    #[test]
    fn local_paper_meta_ignores_the_arxiv_stamp_when_picking_the_title() {
        let pages = vec![page(
            "Attention Is All You Need\n\
             Ashish Vaswani, Noam Shazeer, Niki Parmar and Jakob Uszkoreit\n\
             Google Brain\n\
             Abstract\n\
             The dominant sequence transduction models are based on complex recurrent",
        )];
        let meta = local_paper_meta(&pages, "x");
        assert_eq!(meta.title, "Attention Is All You Need");
        assert_eq!(meta.authors, vec!["Ashish Vaswani", "Noam Shazeer", "Niki Parmar", "Jakob Uszkoreit"]);
    }

    #[test]
    fn compose_local_without_outline_lists_one_section_per_page() {
        let meta = PaperMeta { title: "Local".into(), ..Default::default() };
        let pages = vec![page("First page text"), page("Second page text")];
        let (index, sections) = compose_local(&meta, &pages, &[]);
        assert_eq!(sections.len(), 2);
        assert_eq!(index.textbook.pdf_file, PDF_FILE);
        assert_eq!(index.chapters.len(), 2, "each page is its own chapter when unnumbered");
    }

    #[test]
    fn compose_local_with_outline_nests_numbered_subsections() {
        let meta = PaperMeta { title: "Local".into(), ..Default::default() };
        let pages = vec![page("t"), page("1 Introduction"), page("2 Method"), page("2.1 Setup"), page("3 Results")];
        let outline = vec![
            (0usize, "1 Introduction".to_string(), 2u32),
            (0, "2 Method".to_string(), 3),
            (1, "2.1 Setup".to_string(), 4),
            (0, "3 Results".to_string(), 5),
        ];
        let (index, sections) = compose_local(&meta, &pages, &outline);
        assert_eq!(sections.len(), 4);
        assert_eq!(sections[2].text, "2.1 Setup");
        let titles: Vec<&str> = index.chapters.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Introduction", "Method", "Results"]);
        let subs: Vec<&str> = index.chapters[1].sections.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(subs, ["Setup"]);
        assert_eq!(index.chapters[1].sections[0].pdf_page, 4);
        // chapters without subsections still get a clickable row
        assert_eq!(index.chapters[0].sections[0].title, "Introduction");
        assert_eq!(index.chapters[0].sections[0].pdf_page, 2);
    }

    #[test]
    fn compose_local_with_unnumbered_outline_numbers_the_entries() {
        let meta = PaperMeta { title: "Local".into(), ..Default::default() };
        let outline = vec![
            (0usize, "Introduction".to_string(), 1u32),
            (0, "Experiments".to_string(), 3),
            (1, "Datasets".to_string(), 3),
        ];
        let (index, sections) = compose_local(&meta, &[page("a"), page("b"), page("c")], &outline);
        assert_eq!(sections[0].number, "1");
        assert_eq!(sections[2].number, "2.1", "nested under the preceding top-level entry");
        assert_eq!(index.chapters[1].title, "Experiments");
    }

    #[test]
    fn radio_map_question_builds_an_arxiv_metadata_query() {
        let query = FeedKind::from_input("无线电地图相关的论文", "").query();
        assert!(query.contains("\"radio map\""), "{query}");
        assert!(query.contains("\"spectrum cartography\""), "{query}");
    }

    #[test]
    fn distinguishes_localized_topics_from_explicit_queries_and_validates_model_terms() {
        assert!(FeedKind::from_input("非线性系统的稳定性分析", "").needs_topic_translation());
        assert!(!FeedKind::from_input("ti:非线性", "").needs_topic_translation());
        assert_eq!(feed_query("https://arxiv.org/abs/2202.03269"), "id:2202.03269");
        let terms = parse_topic_terms(r#"["nonlinear stability","Lyapunov stability","lyapunov stability","x OR id:1","中文"]"#).unwrap();
        assert_eq!(terms, ["nonlinear stability", "Lyapunov stability"]);
        assert!(parse_topic_terms(r#"["中文"]"#).is_err());
    }

    #[test]
    fn reuses_complete_imports_without_mixing_arxiv_versions() {
        let folder = tempfile::tempdir().unwrap();
        let mut courses = Vec::new();
        for id in ["2202.03269v2", "2202.03269v3"] {
            let mut course = crate::courses::Course::new(id, id, folder.path().join(id));
            course.kind = "paper".into();
            std::fs::create_dir_all(course.data_dir()).unwrap();
            write_meta(&course.data_dir(), &PaperMeta {
                arxiv_id: id.into(), title: id.into(), authors: vec![], abstract_: String::new(),
                year: None, venue: String::new(), source_url: String::new(), has_html: false,
            }).unwrap();
            std::fs::write(course.path.join(PDF_FILE), b"pdf").unwrap();
            std::fs::write(course.data_dir().join("index.json"), b"{}").unwrap();
            courses.push(course);
        }
        assert_eq!(imported_course(&courses, "2202.03269v2").unwrap().id, "2202.03269v2");
        assert_eq!(imported_course(&courses, "2202.03269").unwrap().id, "2202.03269v3");
        assert!(imported_course(&courses, "2202.03269v4").is_none());
        std::fs::remove_file(courses[1].path.join(PDF_FILE)).unwrap();
        assert!(imported_course(&courses, "2202.03269v3").is_none());
    }

    const FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:arxiv="http://arxiv.org/schemas/atom" xmlns:opensearch="http://a9.com/-/spec/opensearch/1.1/">
<opensearch:totalResults xmlns:opensearch="http://a9.com/-/spec/opensearch/1.1/">243</opensearch:totalResults>
<entry>
  <id>https://arxiv.org/abs/2611.24778v1</id>
  <title>Counterfactual World Models: JEPAs That Reason About
   "What If"</title>
  <summary>Learning a world model from  &#39;what if&#39; questions.</summary>
  <author><name>Randall Balestriero</name></author>
  <author><name>Yann LeCun</name></author>
  <published>2026-11-18T18:00:00Z</published>
  <arxiv:primary_category term="cs.LG"/>
  <category term="cs.LG"/><category term="cs.AI"/>
  <arxiv:comment>12 pages, 3 figures</arxiv:comment>
  <arxiv:journal_ref> Nature 2026 </arxiv:journal_ref>
  <arxiv:doi>10.1000/xyz</arxiv:doi>
  <link href="https://arxiv.org/abs/2611.24778v1"/>
</entry>
<entry>
  <id>https://arxiv.org/abs/1803.06969v2</id>
  <title>Glassy Systems</title>
  <summary>Old one.</summary>
  <author><name>Yann LeCun</name></author>
  <published>2018-03-19T10:00:00Z</published>
  <arxiv:primary_category term="stat.ML"/>
  <category term="stat.ML"/>
</entry>
</feed>"#;

    #[test]
    fn feed_queries_distinguish_search_listing_and_author() {
        assert_eq!(FeedKind::from_input("", "cs.CV"), FeedKind::Latest("cs.CV".into()));
        assert_eq!(FeedKind::from_input("", "").query(), "cat:cs.LG");
        assert_eq!(
            FeedKind::from_input("sliding window attention", "").query(),
            "all:\"sliding window attention\""
        );
        assert_eq!(FeedKind::from_input("cat:cs.IT", "").query(), "cat:cs.IT");
        assert_eq!(FeedKind::from_input("au:LeCun_Y", "").query(), "au:LeCun_Y");
        assert_eq!(FeedKind::from_input("au:\"Yann LeCun\"", "").query(), "au:\"Yann LeCun\"");
        // free text that already uses a field passes through untouched
        assert_eq!(FeedKind::from_input("ti:attention", "").query(), "ti:attention");
    }

    #[test]
    fn parses_the_atom_feed_into_rows() {
        let feed = parse_feed(FEED, "au:LeCun");
        assert_eq!(feed.total, 243);
        assert_eq!(feed.papers.len(), 2);
        let first = &feed.papers[0];
        assert_eq!(first.arxiv_id, "2611.24778v1");
        assert_eq!(first.version, "2611.24778");
        assert_eq!(first.title, "Counterfactual World Models: JEPAs That Reason About \"What If\"");
        assert_eq!(first.authors, vec!["Randall Balestriero", "Yann LeCun"]);
        assert_eq!(first.published, "2026-11-18");
        assert_eq!(first.primary_category, "cs.LG");
        assert_eq!(first.categories, vec!["cs.LG", "cs.AI"]);
        assert_eq!(first.comment, "12 pages, 3 figures");
        assert_eq!(first.journal_ref.trim(), "Nature 2026");
        assert_eq!(first.doi, "10.1000/xyz");
        assert_eq!(first.abstract_, "Learning a world model from 'what if' questions.");
        assert_eq!(feed.papers[1].published, "2018-03-19");
    }

    #[test]
    fn encodes_the_query_the_way_the_api_expects() {
        assert_eq!(urlencode("au:\"Yann LeCun\""), "au:%22Yann+LeCun%22");
        assert_eq!(urlencode("cat:cs.LG"), "cat:cs.LG");
        assert_eq!(urlencode("all:矩阵"), "all:%E7%9F%A9%E9%98%B5");
    }

    #[test]
    fn feed_rows_serialise_the_abstract_and_the_version_for_the_ui() {
        let feed = parse_feed(FEED, "q");
        let json = serde_json::to_value(&feed.papers[0]).unwrap();
        assert!(json.get("abstract").is_some());
        assert!(json.get("abstract_").is_none());
        assert_eq!(json["version"], "2310".replace("2310", "2611.24778"));
    }

    const FIGURES_HTML: &str = r#"<article class="ltx_document">
<figure class="ltx_figure" id="S1.F1"><img src="2310.06825v1/swa.png" id="S2.F1.g1" class="ltx_graphics" alt="Refer to caption">
<figcaption class="ltx_caption" id="S2.F1.1"><span class="ltx_tag ltx_tag_figure">Figure 1: </span>Sliding window attention &amp; the effective context.</figcaption></figure>
<figure class="ltx_figure"><img src="" class="ltx_graphics ltx_missing ltx_missing_image" alt="[Uncaptioned image]"><figcaption>No image</figcaption></figure>
<figure class="ltx_figure" id="S4.F2"><img src="https://static.arxiv.org/static/design-system/latest/logos/arxiv-logo.svg" alt="logo"><figcaption>logo only</figcaption></figure>
<figure class="ltx_figure" id="S3.F3"><img src="p01 - x.jpeg" class="ltx_graphics"><figcaption class="ltx_caption"><span class="ltx_tag">Figure 3: </span>Results</figcaption></figure>
</article>"#;

    #[test]
    fn extracts_real_figures_and_skips_placeholders() {
        let figures = parse_figures(FIGURES_HTML, "2310.06825v1");
        assert_eq!(figures.len(), 2, "{figures:?}");
        assert_eq!(figures[0].id, "S1.F1");
        assert_eq!(figures[0].src, "https://arxiv.org/html/2310.06825v1/2310.06825v1/swa.png");
        assert_eq!(figures[0].caption, "Figure 1: Sliding window attention & the effective context.");
        assert_eq!(figures[0].index, 1);
        assert_eq!(figures[1].index, 2);
        assert_eq!(figures[1].id, "S3.F3");
        assert_eq!(figures[1].src, "https://arxiv.org/html/2310.06825v1/p01 - x.jpeg");
        assert_eq!(first_figure(&figures).map(|f| f.id.as_str()), Some("S1.F1"));
        assert!(first_figure(&[]).is_none());
    }

    #[test]
    fn accepts_every_common_arxiv_spelling() {
        for input in [
            "2310.06825",
            "2310.06825v2",
            "arXiv:2310.06825",
            "https://arxiv.org/abs/2310.06825",
            "https://arxiv.org/abs/2310.06825v3?context=cs",
            "https://arxiv.org/pdf/2310.06825v3.pdf",
            "cs/0601001",
        ] {
            assert!(arxiv_id(input).is_some(), "{input}");
        }
        assert_eq!(arxiv_id("https://arxiv.org/abs/1706.03762").as_deref(), Some("1706.03762"));
        assert!(arxiv_id("hello world").is_none());
        assert!(arxiv_id("https://example.com/paper").is_none());
    }

    #[test]
    fn parses_the_abs_page_metadata() {
        let html = r#"
        <html><head>
        <title>[2310.06825] Mistral 7B</title>
        <meta name="citation_title" content="Mistral 7B" />
        <meta name="citation_author" content="Jiang, Albert Q." />
        <meta name="citation_author" content="Sablayrolles, Alexandre" />
        <meta name="citation_date" content="2023/10/10" />
        <meta name="description" content="We introduce Mistral 7B, a 7-billion-parameter language model." />
        </head><body>
        <blockquote class="abstract mathjax">
          We introduce Mistral 7B, a 7-billion-parameter language model engineered for
          superior performance and efficiency.
        </blockquote>
        </body></html>"#;
        let meta = parse_abs_page(html, "2310.06825").expect("parsed");
        assert_eq!(meta.title, "Mistral 7B");
        assert_eq!(meta.authors.len(), 2);
        assert_eq!(meta.year, Some(2023));
        assert!(meta.abstract_.contains("7-billion-parameter"));
        assert_eq!(meta.arxiv_id, "2310.06825");
    }

    #[test]
    fn extracts_sections_and_latex_from_the_html_rendering() {
        let html = r#"
        <div class="ltx_abstract"><p>We study <math alttext="x^2+1" class="ltx_Math"><mi>x</mi></math> things.</p></div>
        <section class="ltx_section" id="S1">
          <h2 class="ltx_title ltx_title_section">1 Introduction</h2>
          <div class="ltx_para"><p>Attention is all you need.</p></div>
        </section>
        <section class="ltx_section" id="S2">
          <h2 class="ltx_title ltx_title_section">2 Model</h2>
          <div class="ltx_para"><p>The encoder maps <math alttext="z" class="ltx_Math"><mi>z</mi></math> to a vector.</p></div>
          <section class="ltx_subsection" id="S2.SS1">
            <h3 class="ltx_title ltx_title_subsection">2.1 Attention</h3>
            <div class="ltx_para"><p>Scaled dot-product attention.</p></div>
          </section>
        </section>"#;
        let sections = parse_sections(html);
        assert_eq!(sections[0].title, "Abstract");
        assert!(sections[0].text.contains("$x^2+1$"));
        assert_eq!(sections[1].number, "1");
        assert_eq!(sections[1].title, "Introduction");
        assert_eq!(sections[2].number, "2");
        assert_eq!(sections[3].number, "2.1");
        assert!(sections[3].text.contains("dot-product"));
        assert!(sections[2].text.contains("$z$"));
    }

    #[test]
    fn aligns_section_headings_with_pdf_pages() {
        let pages = vec![
            "Attention Is All You Need\nAbstract\nWe propose the Transformer.".to_string(),
            "1 Introduction\nRecurrent networks are slow.".to_string(),
            "2 Background\nSome prior work.".to_string(),
            "3 Model Architecture\nWe stack encoders.".to_string(),
            "3.1 Encoder and Decoder Stacks\nEach layer has two sub-layers.".to_string(),
        ];
        let sections = vec![
            SectionText { number: String::new(), title: "Abstract".into(), text: String::new(), page: 0 },
            SectionText { number: "1".into(), title: "Introduction".into(), text: String::new(), page: 0 },
            SectionText { number: "2".into(), title: "Background".into(), text: String::new(), page: 0 },
            SectionText { number: "3".into(), title: "Model Architecture".into(), text: String::new(), page: 0 },
            SectionText { number: "3.1".into(), title: "Encoder and Decoder Stacks".into(), text: String::new(), page: 0 },
        ];
        let aligned = align_pages(&pages, &sections);
        let pages: Vec<i64> = aligned.into_iter().map(|p| p.unwrap()).collect();
        assert_eq!(pages.len(), 5);
        assert_eq!(pages[1], 2);
        assert_eq!(pages[2], 3);
        assert_eq!(pages[3], 4);
        assert_eq!(pages[4], 5);
        // Pages never go backwards.
        assert!(pages.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn builds_a_chapter_tree_from_the_sections() {
        let meta = PaperMeta {
            arxiv_id: "1706.03762".into(),
            title: "Attention Is All You Need".into(),
            authors: vec!["Vaswani, Ashish".into(), "Shazeer, Noam".into()],
            abstract_: "The dominant sequence transduction models.".into(),
            year: Some(2017),
            venue: "NeurIPS".into(),
            source_url: "https://arxiv.org/abs/1706.03762".into(),
            has_html: true,
        };
        let sections = vec![
            SectionText { number: String::new(), title: "Abstract".into(), text: "A".into(), page: 1 },
            SectionText { number: "1".into(), title: "Introduction".into(), text: "B".into(), page: 2 },
            SectionText { number: "2".into(), title: "Model".into(), text: "C".into(), page: 3 },
            SectionText { number: "2.1".into(), title: "Attention".into(), text: "D".into(), page: 4 },
        ];
        let index = build_index(&meta, &sections);
        assert_eq!(index.textbook.pdf_file, "paper.pdf");
        assert_eq!(index.textbook.author, "Vaswani, Ashish, Shazeer, Noam");
        assert!(index.episodes.is_empty());
        assert_eq!(index.chapters.len(), 3);
        assert_eq!(index.chapters[2].sections.len(), 1);
        assert_eq!(index.chapters[2].sections[0].number, "2.1");
        assert_eq!(index.chapters[2].sections[0].pdf_page, 4);
    }

    #[test]
    fn chunks_carry_section_and_page_anchors() {
        let sections = vec![SectionText {
            number: "3.2".into(),
            title: "Scaling".into(),
            text: "Law one. ".repeat(200),
            page: 7,
        }];
        let chunks = chunks_from_sections(&sections);
        assert!(chunks.len() >= 2);
        assert!(chunks.iter().all(|c| c.pdf_page == Some(7)));
        assert!(chunks.iter().all(|c| c.section.as_deref() == Some("3.2")));
        assert!(chunks[0].text.starts_with("3.2 Scaling"));
        // Chunks respect the upper bound (plus the label line).
        assert!(chunks.iter().all(|c| c.text.len() < CHUNK_MAX_CHARS + 80));
    }

    #[test]
    fn split_number_reads_roman_and_alpha_section_numbers() {
        assert_eq!(
            split_number("IV World model-based control"),
            ("IV".to_string(), "World model-based control".to_string())
        );
        assert_eq!(
            split_number("IV-C Planning and Control"),
            ("IV-C".to_string(), "Planning and Control".to_string())
        );
        assert_eq!(
            split_number("V-C Closed loop experiments"),
            ("V-C".to_string(), "Closed loop experiments".to_string())
        );
        assert_eq!(
            split_number("VI-B Open-loop evaluation"),
            ("VI-B".to_string(), "Open-loop evaluation".to_string())
        );
        assert_eq!(split_number("Abstract"), (String::new(), "Abstract".to_string()));
        assert_eq!(split_number("Introduction"), (String::new(), "Introduction".to_string()));
        assert_eq!(split_number("Model"), (String::new(), "Model".to_string()));
        assert_eq!(split_number("IEEE access"), (String::new(), "IEEE access".to_string()));
        assert_eq!(split_number("2.1 Model"), ("2.1".to_string(), "Model".to_string()));
        assert_eq!(split_number("X. Conclusion"), ("X".to_string(), "Conclusion".to_string()));
    }

    #[test]
    fn read_sections_backfills_clause_numbers_for_existing_papers() {
        let dir = tempfile::tempdir().unwrap();
        let sections = vec![
            serde_json::json!({"number": "", "title": "Abstract", "text": "abs", "page": 1}),
            serde_json::json!({"number": "", "title": "IV World model-based control", "text": "long", "page": 3}),
            serde_json::json!({"number": "", "title": "V-C Closed loop experiments", "text": "loop", "page": 7}),
        ];
        std::fs::write(
            dir.path().join(TEXT_FILE),
            serde_json::json!({"sections": sections}).to_string(),
        )
        .unwrap();
        let read = read_sections(dir.path());
        assert_eq!(read[0].number, "");
        assert_eq!(read[0].title, "Abstract");
        assert_eq!(read[1].number, "IV");
        assert_eq!(read[1].title, "World model-based control");
        assert_eq!(read[2].number, "V-C");
        assert_eq!(read[2].title, "Closed loop experiments");
    }

    #[test]
    fn parses_the_arxiv_abstract_page() {
        let html = r#"<html><head>
        <title>[1706.03762] Attention Is All You Need</title>
        <meta name="citation_title" content="Attention Is All You Need">
        <meta name="citation_author" content="Vaswani, Ashish">
        <meta name="citation_author" content="Shazeer, Noam">
        <meta name="citation_date" content="2017/06/12">
        </head><body>
        <blockquote class="abstract mathjax">
          The dominant sequence transduction models are based on complex recurrent
          or convolutional neural networks.
        </blockquote>
        <meta name="description" content="fallback description">
        </body></html>"#;
        let meta = parse_abs_page(html, "1706.03762").expect("parsed");
        assert_eq!(meta.title, "Attention Is All You Need");
        assert_eq!(meta.year, Some(2017));
        assert_eq!(meta.authors.len(), 2);
        assert!(meta.abstract_.contains("dominant sequence transduction"));
        assert_eq!(meta.source_url, "https://arxiv.org/abs/1706.03762");
    }

    #[test]
    fn falls_back_to_one_section_per_page_without_html() {
        let pages = vec![
            "Attention Is All You Need\nVaswani et al.".to_string(),
            "1 Introduction\nRecurrent models.".to_string(),
            "2 Model\nEncoders and decoders.".to_string(),
        ];
        let sections = sections_from_pages(&pages);
        assert_eq!(sections.len(), 3);
        assert_eq!(sections[1].page, 2);
        assert_eq!(sections[1].number, "2");
        assert!(sections[1].title.starts_with("1 Introduction"));
    }

    #[test]
    fn compose_aligns_html_sections_and_builds_an_index() {
        let html = r#"<section class="ltx_section"><h2 class="ltx_title ltx_title_section">1 Introduction</h2>
            <p>Body one.</p></section>
            <section class="ltx_section"><h2 class="ltx_title ltx_title_section">2 Model</h2>
            <p>Body two.</p>
            <section class="ltx_subsection"><h3 class="ltx_title ltx_title_subsection">2.1 Attention</h3>
            <p>Body three.</p></section></section>"#;
        let pages = vec![
            "preface".to_string(),
            "1 Introduction\nBody one.".to_string(),
            "2 Model\nBody two.".to_string(),
            "2.1 Attention\nBody three.".to_string(),
        ];
        let mut meta = PaperMeta {
            title: "A Paper".to_string(),
            ..Default::default()
        };
        let (index, sections) = compose(&mut meta, Some(html), &pages);
        assert!(meta.has_html);
        assert_eq!(sections.len(), 3);
        assert_eq!(sections[0].page, 2);
        assert_eq!(sections[1].page, 3);
        assert_eq!(sections[2].page, 4);
        assert_eq!(index.chapters.len(), 2);
        assert_eq!(index.chapters[1].sections[0].number, "2.1");
        assert_eq!(index.chapters[1].sections[0].pdf_page, 4);
    }

    #[test]
    fn accepts_pdfs_and_rejects_html_from_a_local_server() {
        let server = tiny_http::Server::http("127.0.0.1:0").expect("server");
        let port = server.server_addr().to_ip().expect("addr").port();
        let handle = std::thread::spawn(move || {
            for _ in 0..2 {
                let Ok(request) = server.recv() else { break };
                let (ctype, body): (&str, Vec<u8>) = if request.url().contains("bad") {
                    ("text/html", b"<html>not a pdf</html>".to_vec())
                } else {
                    ("application/pdf", b"%PDF-1.4 fake".to_vec())
                };
                let response = tiny_http::Response::from_data(body).with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], ctype.as_bytes()).unwrap(),
                );
                let _ = request.respond(response);
            }
        });
        let client = client().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let good = runtime
            .block_on(fetch_pdf(&client, &format!("http://127.0.0.1:{port}/good.pdf")))
            .expect("pdf bytes");
        assert!(good.starts_with(b"%PDF-"));
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("paper.pdf");
        assert_eq!(save_pdf(&good, &dest).unwrap(), good.len() as u64);
        assert!(dest.is_file());
        let bad = runtime.block_on(fetch_pdf(&client, &format!("http://127.0.0.1:{port}/bad")));
        assert!(bad.is_err());
        handle.join().unwrap();
    }

    #[test]
    fn round_trips_metadata_and_section_text() {
        let dir = tempfile::tempdir().unwrap();
        let meta = PaperMeta {
            arxiv_id: "2310.06825".into(),
            title: "Mistral 7B".into(),
            authors: vec!["Jiang".into()],
            abstract_: "abstract".into(),
            year: Some(2023),
            venue: String::new(),
            source_url: "https://arxiv.org/abs/2310.06825".into(),
            has_html: true,
        };
        write_meta(dir.path(), &meta).unwrap();
        assert_eq!(read_meta(dir.path()).unwrap(), meta);
        let sections = vec![SectionText {
            number: "1".into(),
            title: "Intro".into(),
            text: "Body".into(),
            page: 2,
        }];
        write_text(dir.path(), &sections).unwrap();
        let chunks = chunks_from_dir(dir.path());
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].pdf_page, Some(2));
        assert_eq!(describe(dir.path()).unwrap().1, 1);
    }

    #[test]
    fn parses_a_summary_with_fences_and_missing_lists() {
        let raw = "好的，结果如下：\n```json\n{\"tldr\": \"提出 Mistral 7B\", \"problem\": \"效率\", \"method\": \"GQA + SWA\", \"results\": [\"优于 Llama 2 13B\"], \"terms\": [{\"term\": \"SWA\", \"meaning\": \"滑动窗口注意力\"}]}\n```";
        let summary = parse_insights(raw).unwrap();
        assert_eq!(summary.tldr, "提出 Mistral 7B");
        assert_eq!(summary.method, "GQA + SWA");
        assert_eq!(summary.results, vec!["优于 Llama 2 13B".to_string()]);
        assert!(summary.limitations.is_empty());
        assert_eq!(summary.terms.len(), 1);
        assert_eq!(summary.terms[0].meaning, "滑动窗口注意力");
    }

    #[test]
    fn rejects_a_summary_without_content() {
        assert!(parse_insights("没有 JSON").is_err());
        assert!(parse_insights("{\"results\": []}").is_err());
    }

    #[test]
    fn insights_prompt_carries_title_abstract_and_headings() {
        let meta = PaperMeta {
            arxiv_id: "2310.06825".into(),
            title: "Mistral 7B".into(),
            authors: vec!["Albert".into()],
            abstract_: "We introduce Mistral 7B.".into(),
            year: Some(2023),
            venue: String::new(),
            source_url: String::new(),
            has_html: true,
        };
        let sections = vec![
            SectionText { number: "1".into(), title: "Introduction".into(), text: "x".repeat(3000), page: 1 },
            SectionText { number: "2".into(), title: "Architecture".into(), text: "y".repeat(3000), page: 2 },
        ];
        let prompt = insights_prompt(&meta, &sections);
        assert!(prompt.contains("Mistral 7B"));
        assert!(prompt.contains("We introduce"));
        assert!(prompt.contains("- 1 Introduction"));
        // Body text is budgeted, not dumped whole.
        assert!(prompt.len() < 16_000);
    }
}
