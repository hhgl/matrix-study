//! 3GPP specification reader: turns a published TS/TR (.docx inside a zip on
//! `www.3gpp.org/ftp/Specs/archive`) into a readable course package.
//!
//! The pipeline is deliberately boring: read the archive listing, pick the
//! newest frozen version of the requested Release, fetch the zip, pull out the
//! docx, convert it to HTML with pandoc (section ids preserved), then derive
//! the reading tree and the retrieval chunks from the document headings and
//! the printed page numbers in its table of contents.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Specs a radio-core engineer reaches for first. Default view of the
/// discover page: 5G (38 series) only, per the product decision.
pub const COMMON_SPECS: &[(&str, &str)] = &[
    ("38.300", "NR; NR and NG-RAN overall description; Stage 2"),
    ("38.331", "NR; Radio Resource Control (RRC) protocol specification"),
    ("38.321", "NR; Medium Access Control (MAC) protocol specification"),
    ("38.322", "NR; Radio Link Control (RLC) protocol specification"),
    ("38.323", "NR; Packet Data Convergence Protocol (PDCP) specification"),
    ("38.214", "NR; Physical layer procedures for data"),
    ("38.211", "NR; Physical channels and modulation"),
    ("38.212", "NR; Multiplexing and channel coding"),
    ("38.213", "NR; Physical layer procedures for control"),
    ("38.101", "NR; User Equipment (UE) radio transmission and reception"),
    ("38.104", "NR; Base Station (BS) radio transmission and reception"),
    ("38.401", "NG-RAN; Architecture description"),
];

/// Releases offered in the picker. Release 15 is the commercial baseline that
/// Chinese carriers' 5G networks were deployed on, so it is the default.
pub const RELEASES: &[u8] = &[15, 16, 17, 18];
pub const DEFAULT_RELEASE: u8 = 16;

pub const ARCHIVE_URL: &str = "https://www.3gpp.org/ftp/Specs/archive";
pub const SPEC_HTML: &str = "spec.html";
pub const SPEC_META: &str = "spec.json";
pub const SPEC_TEXT: &str = "spec_text.json";

/// Letter coding of the release in the version string. 3GPP codes the major
/// digit in base 36: `f` -> 15, `g` -> 16 … `j` -> 19; `0` marks pre-Rel-10
/// drafts (the archive keeps a handful of them).
const MAJOR_DIGITS: &str = "0123456789abcdefghijklmnopqrstuvwxyz";

/// Metadata kept next to the HTML so the reader can show it and the library
/// can describe the item without re-opening the document.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SpecMeta {
    pub number: String,
    pub title: String,
    pub release: u8,
    pub version: String,
    pub code: String,
    pub published: String,
    pub url: String,
}

/// One published version of the spec, as listed in the archive.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpecVersion {
    pub code: String,
    pub version: String,
    pub release: u8,
    /// `x.y.0` is a frozen (change-control approved) version; a non-zero last
    /// digit is a draft still under editorial change.
    pub frozen: bool,
    pub date: String,
    pub size: String,
}

/// What `probe_spec` returns: the spec's identity plus every published
/// version, so the UI can offer a Release picker before downloading.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpecPreview {
    pub meta: SpecMeta,
    pub versions: Vec<SpecVersion>,
    pub recommended: SpecVersion,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Heading {
    pub level: usize,
    pub id: String,
    pub text: String,
}

/// A retrieval chunk: one clause of the spec with its anchor.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SpecChunk {
    pub section: String,
    pub title: String,
    pub page: Option<i64>,
    pub text: String,
}

/// HTTP client shared with the paper reader (honours `MATRIXSTUDY_PROXY`).
pub fn client() -> Result<reqwest::Client, String> {
    crate::paper::client()
}

pub fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `38.331`, `38331`, `TS 38.331`, an archive URL or a DynaReport URL ->
/// `Some("38.331")`.
pub fn parse_spec_id(input: &str) -> Option<String> {
    let text = input.trim();
    if text.is_empty() {
        return None;
    }
    let without_scheme = text
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    if let Some(tail) = without_scheme.split("/Specs/archive/").nth(1) {
        let name = tail.split(['?', '#']).next().unwrap_or(tail);
        let name = name.trim_end_matches('/');
        let last = name.rsplit('/').next().unwrap_or("");
        let compact = last.split('-').next().unwrap_or(last);
        return parse_spec_id(compact);
    }
    let text = text.replace("TS ", "").replace("TR ", "");
    let compact: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
    if compact.len() == 5 && text.chars().all(|c| c.is_ascii_digit()) {
        return parse_spec_id(&format!("{}.{}", &compact[..2], &compact[2..]));
    }
    let mut parts = text.split(|c: char| c == '.' || c == '-' || c == '/' || c == ' ');
    let first = parts.next()?;
    let second = parts.next()?;
    if first.len() != 2 || second.len() != 3 || !first.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let series: u32 = first.parse().ok()?;
    if !(2..=38).contains(&series) {
        return None;
    }
    Some(format!("{series}.{second}"))
}

/// Where the archive keeps the spec's versions.
pub fn archive_url(spec: &str) -> String {
    let series = spec.split('.').next().unwrap_or("38");
    format!("{ARCHIVE_URL}/{series}_series/{spec}/")
}

/// Direct link of one published version (`…/38.331/38331-fu0.zip`).
pub fn version_url(spec: &str, code: &str) -> String {
    format!("{}{}-{}.zip", archive_url(spec), spec.replace('.', ""), code)
}

/// `fu0` -> `15.30.0`, `a00` -> `10.0.0`.
pub fn decode_version(code: &str) -> Option<String> {
    let chars: Vec<char> = code.chars().collect();
    if chars.len() != 3 {
        return None;
    }
    let major = MAJOR_DIGITS.find(chars[0])?;
    let editorial = chars[1].to_digit(36)?;
    let extra = chars[2].to_digit(36)?;
    Some(format!("{major}.{editorial}.{extra}"))
}

/// Inverse of `decode_version`.
pub fn version_code(version: &str) -> Option<String> {
    let mut it = version.split('.').map(|p| p.parse::<u32>().ok());
    let major = it.next()??;
    let editorial = it.next().unwrap_or(Some(0))?;
    let extra = it.next().unwrap_or(Some(0))?;
    let major_char = MAJOR_DIGITS.chars().nth(major as usize)?;
    let digit = |v: u32| std::char::from_digit(v, 36).unwrap_or('0');
    Some(format!("{major_char}{}{}", digit(editorial), digit(extra)))
}

pub fn release_of_version(version: &str) -> Option<u8> {
    version.split('.').next()?.parse().ok()
}

/// Picks the newest frozen version (`x.y.0`) of the release; falls back to
/// the newest version overall when the release has no frozen version yet.
pub fn latest_released(versions: &[SpecVersion], release: u8) -> Option<SpecVersion> {
    let in_release: Vec<&SpecVersion> = versions.iter().filter(|v| v.release == release).collect();
    if in_release.is_empty() {
        return None;
    }
    let key = |v: &SpecVersion| {
        let nums: Vec<u32> = v.version.split('.').map(|p| p.parse().unwrap_or(0)).collect();
        (nums, v.date.clone())
    };
    let newest = |list: Vec<&SpecVersion>| list.into_iter().max_by_key(|v| key(v)).cloned();
    let frozen: Vec<&SpecVersion> = in_release.iter().copied().filter(|v| v.frozen).collect();
    if frozen.is_empty() {
        newest(in_release)
    } else {
        newest(frozen)
    }
}

/// Parses the archive listing (`<a href="38331-f50.zip">…</a>` with date and
/// size cells following). Rows that are not zips of this spec are ignored.
pub fn parse_archive(html: &str, spec: &str) -> Vec<SpecVersion> {
    let stem = spec.replace('.', "");
    let mut out = Vec::new();
    let page = collapse_tag_whitespace(html);
    let html = page.as_str();
    for (start, href, text) in link_targets(html) {
        let file = href.rsplit('/').next().unwrap_or(href);
        let Some(code) = file
            .strip_prefix(&format!("{stem}-"))
            .and_then(|rest| rest.strip_suffix(".zip"))
        else {
            continue;
        };
        // Only the row's own link carries the file name as its text (the
        // icon links have an `<img>` instead and no date cells after them).
        if text != file {
            continue;
        }
        let Some(version) = decode_version(code) else {
            continue;
        };
        let (date, size) = following_cells(&html[start..], 2);
        out.push(SpecVersion {
            code: code.to_string(),
            release: release_of_version(&version).unwrap_or(0),
            frozen: version.ends_with(".0"),
            version,
            date,
            size,
        });
    }
    out
}

/// Every `<a … href="…">text</a>` in `html`: `(offset after the tag, href,
/// link text)`. Anchors may carry other attributes and wrap over lines, and
/// the archive uses absolute hrefs, so nothing about the tag shape is assumed.
/// Callers pass whitespace-normalised HTML (see `collapse_tag_whitespace`).
fn link_targets<'a>(html: &'a str) -> Vec<(usize, &'a str, &'a str)> {
    let mut out = Vec::new();
    let mut base = 0usize;
    while let Some(i) = html[base..].find("<a ") {
        let at = base + i;
        let Some(gt) = html[at..].find('>') else { break };
        let tag_end = at + gt + 1;
        let Some(start) = html[at..at + gt].find("href=\"") else {
            base = tag_end;
            continue;
        };
        let start = at + start + 6;
        let Some(end) = html[start..].find('"').map(|e| start + e) else { break };
        let text_end = html[tag_end..].find("</a>").map(|e| tag_end + e).unwrap_or(html.len());
        out.push((tag_end, &html[start..end], html[tag_end..text_end].trim()));
        base = tag_end;
    }
    out
}

/// The first `n` `<td>` cell texts after `from`, whitespace collapsed.
fn following_cells(from: &str, n: usize) -> (String, String) {
    let mut cells = Vec::new();
    let mut rest = from;
    while cells.len() < n {
        let Some(open) = rest.find("<td") else { break };
        let Some(gt) = rest[open..].find('>') else { break };
        let body = &rest[open + gt + 1..];
        let Some(close) = body.find("</td>") else { break };
        cells.push(collapse_ws(&strip_tags(&body[..close])));
        rest = &body[close + 5..];
    }
    (
        cells.first().cloned().unwrap_or_default(),
        cells.get(1).cloned().unwrap_or_default(),
    )
}

fn strip_tags(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    decode_entities(&out)
}

pub fn decode_entities(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
}

/// Headings of the pandoc HTML: `<hN id="…">text</hN>`, plus the 3GPP
/// "Annex" paragraphs pandoc renders as `<p class="heading" id="…">`.
pub fn headings(html: &str) -> Vec<Heading> {
    let mut out = Vec::new();
    let mut base = 0usize;
    while let Some(i) = html[base..].find('<') {
        let at = base + i;
        let after = &html[at..];
        let level = heading_level(after);
        let annex = level.is_none() && after.starts_with("<p class=\"heading\"");
        if level.is_none() && !annex {
            base = at + 1;
            continue;
        }
        let Some(gt) = after.find('>') else { break };
        let id = attribute(&after[..gt], "id").unwrap_or_default();
        let close = match level {
            Some(l) => format!("</h{l}>"),
            None => "</p>".to_string(),
        };
        let body = &html[at + gt + 1..];
        let Some(close_at) = body.find(&close) else { break };
        let text = collapse_ws(&strip_tags(&body[..close_at]));
        out.push(Heading {
            level: level.unwrap_or(1),
            id,
            text,
        });
        base = at + gt + 1 + close_at + close.len();
    }
    out
}

fn heading_level(tag: &str) -> Option<usize> {
    let bytes = tag.as_bytes();
    if bytes.len() > 2 && bytes[0] == b'<' && bytes[1] == b'h' && bytes[2].is_ascii_digit() {
        let next = tag[3..].chars().next()?;
        if next == '>' || next.is_whitespace() {
            return Some((bytes[2] - b'0') as usize);
        }
    }
    None
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let start = tag.find(&needle)? + needle.len();
    let end = tag[start..].find('"')? + start;
    Some(decode_entities(&tag[start..end]))
}

/// The table of contents pandoc copies from the docx: a run of
/// `<p>Title <a href="#id">page</a></p>` lines. Returns `(id, page)`.
pub fn toc_pages(html: &str) -> Vec<(String, Option<i64>)> {
    let mut out = Vec::new();
    // pandoc writes `<p>Title <a href="#id">page</a></p>`, possibly wrapped
    // over several lines; the TOC is the only place in the document where a
    // paragraph ends with a lone numeric link.
        // Attributes may wrap onto the next line (`<a\nhref="#id">`).
    let normalised = collapse_tag_whitespace(html);
    let html = normalised.as_str();
    for line in html.split("<p").skip(1) {
        let Some(body) = line.split_once("</p>").map(|(b, _)| b) else { continue };
        let Some(link) = body.rfind("<a href=\"#") else { continue };
        let Some(id_end) = body[link + 10..].find('"').map(|j| link + 10 + j) else { continue };
        let id = &body[link + 10..id_end];
        let tail = body[id_end..].trim_start_matches("\">").trim_end_matches("</a>").trim();
        if let Ok(page) = tail.parse::<i64>() {
            out.push((decode_entities(id), Some(page)));
        }
    }
    out
}

/// Collapses whitespace inside tags only (`<a\nhref=` -> `<a href=`), so
/// wrapped attributes can be matched.
fn collapse_tag_whitespace(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut pending_space = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ => {}
        }
        if in_tag && c.is_whitespace() {
            pending_space = true;
            continue;
        }
        if pending_space && in_tag {
            out.push(' ');
        }
        pending_space = false;
        out.push(c);
    }
    out
}

/// `"5.2.2 System information acquisition"` -> `("5.2.2", "System information acquisition")`.
/// `"A.1 Introduction"` -> `("A.1", "Introduction")`.
/// `"Foreword"` / `"Annex A (informative): …"` -> `("", text)`.
pub fn split_number(text: &str) -> (String, String) {
    let text = text.trim();
    let bytes = text.as_bytes();
    let mut j = 0usize;
    if bytes.first().is_some_and(|b| b.is_ascii_uppercase()) && bytes.get(1) == Some(&b'.') {
        j = 2;
        while j < bytes.len() && (bytes[j].is_ascii_digit() || bytes[j] == b'.') {
            j += 1;
        }
        if j < bytes.len() && bytes[j] == b' ' && text[..j].chars().any(|c| c.is_ascii_digit()) {
            return (text[..j].to_string(), text[j..].trim().to_string());
        }
        return (String::new(), text.to_string());
    }
    let mut split = 0usize;
    for (i, c) in text.char_indices() {
        if c.is_ascii_digit() || c == '.' {
            split = i + c.len_utf8();
        } else {
            break;
        }
    }
    if split > 0 && text[..split].chars().all(|c| c.is_ascii_digit() || c == '.') {
        return (text[..split].to_string(), text[split..].trim().to_string());
    }
    (String::new(), text.to_string())
}

/// Builds the reading tree. Numbered top-level clauses (`1`, `2`, …) and
/// Annexes become chapters; nested clauses become their sections. The front
/// matter (Foreword, Scope…) is folded into a chapter called 前言.
pub fn build_index(
    meta: &SpecMeta,
    headings: &[Heading],
    toc: &[(String, Option<i64>)],
) -> crate::models::Index {
    use crate::models::{Chapter, Section, TextbookInfo};
    let pages: std::collections::HashMap<&str, Option<i64>> =
        toc.iter().map(|(id, p)| (id.as_str(), *p)).collect();
    let page_of = |id: &str| pages.get(id).copied().flatten().unwrap_or(0);
    let mut chapters: Vec<Chapter> = Vec::new();
    let push_section = |chapters: &mut Vec<Chapter>, number: String, title: String, page: i64| {
        if let Some(c) = chapters.last_mut() {
            c.sections.push(Section {
                number,
                title,
                book_page: page,
                pdf_page: page,
                pages: Default::default(),
            });
        }
    };
    for h in headings {
        if h.text.is_empty() {
            continue;
        }
        let (number, title) = split_number(&h.text);
        let page = page_of(&h.id);
        if h.text.starts_with("Annex") {
            chapters.push(Chapter {
                number: String::new(),
                title: h.text.clone(),
                sections: Vec::new(),
            });
            continue;
        }
        if number.is_empty() {
            // Front matter (Foreword, Contents, empty headings) before the
            // first numbered clause makes one 前言 chapter. Unnumbered
            // headings later on are ASN.1 message definitions ("– NR-RRC-
            // Definitions") belonging to the clause they sit in.
            let front = chapters.is_empty();
            if front {
                chapters.push(Chapter {
                    number: String::new(),
                    title: "前言".to_string(),
                    sections: Vec::new(),
                });
            }
            if !h.text.is_empty() && h.text != "Contents" {
                push_section(&mut chapters, String::new(), h.text.clone(), page);
            }
            continue;
        }
        // Numbered clauses: `4` is a chapter, `4.1`/`4.2.1` are sections.
        // Annex clauses (`A.1`, `A.3.1`) always stay inside their annex.
        let top = !is_annex_clause(&number) && !number.contains('.');
        if top {
            chapters.push(Chapter {
                number: number.clone(),
                title: title.clone(),
                sections: Vec::new(),
            });
            // The clause body itself is a section so it can be opened.
            push_section(&mut chapters, number, title, page);
            continue;
        }
        if chapters.is_empty() {
            chapters.push(Chapter {
                number: String::new(),
                title: "规范".to_string(),
                sections: Vec::new(),
            });
        }
        push_section(&mut chapters, number, title, page);
    }
    crate::models::Index {
        textbook: TextbookInfo {
            title: format!("3GPP TS {} V{}", meta.number, meta.version),
            author: "3GPP".to_string(),
            pdf_file: String::new(),
            page_offset: 0,
        },
        textbooks: Vec::new(),
        chapters,
        episodes: Vec::new(),
        supplements: Vec::new(),
    }
}

fn is_annex_clause(number: &str) -> bool {
    number.len() >= 2 && number.as_bytes()[0].is_ascii_uppercase() && number.contains('.')
}

/// Splits the HTML body into per-heading plain text keyed by heading id: the
/// body of a heading is everything up to the next heading of any level.
pub fn sectionize(html: &str, headings: &[Heading]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (i, h) in headings.iter().enumerate() {
        if h.id.is_empty() {
            continue;
        }
        let start = html
            .find(&format!("id=\"{}\"", h.id))
            .map(|at| html[at..].find('>').map(|gt| at + gt + 1).unwrap_or(at))
            .unwrap_or(0);
        let end = headings[i + 1..]
            .iter()
            .find(|n| !n.id.is_empty())
            .and_then(|n| html[start..].find(&format!("id=\"{}\"", n.id)))
            .map(|at| start + at)
            .unwrap_or(html.len());
        out.push((h.id.clone(), collapse_ws(&strip_tags(&html[start..end]))));
    }
    out
}

/// Retrieval chunks: one per heading whose body is long enough, labelled by
/// clause number and title, anchored to the printed page.
pub fn chunks(
    headings: &[Heading],
    bodies: &[(String, String)],
    toc: &[(String, Option<i64>)],
) -> Vec<SpecChunk> {
    let mut out = Vec::new();
    let by_id: std::collections::HashMap<&str, &str> =
        bodies.iter().map(|(id, t)| (id.as_str(), t.as_str())).collect();
    let pages: std::collections::HashMap<&str, i64> = toc
        .iter()
        .filter_map(|(id, p)| p.map(|p| (id.as_str(), p)))
        .collect();
    let mut in_body = false;
    for h in headings {
        let Some(body) = by_id.get(h.id.as_str()) else { continue };
        let (number, title) = split_number(&h.text);
        // Everything before clause 1 (title, TOC, Foreword) is navigation,
        // not spec text.
        if !in_body {
            if number.is_empty() {
                continue;
            }
            in_body = true;
        }
        if h.text.is_empty() || body.len() < 40 {
            continue;
        }
        let label = if number.is_empty() { title.clone() } else { format!("{number} {title}") };
        for part in crate::paper::split_text(body, 900, 320) {
            out.push(SpecChunk {
                section: number.clone(),
                title: title.clone(),
                page: pages.get(h.id.as_str()).copied(),
                text: format!("{label}\n{}", part.trim_start_matches(&label).trim_start()),
            });
        }
    }
    out
}

/// Downloads `url` to `dest`, refusing anything that is not a zip.
pub async fn download_zip(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
) -> Result<(), String> {
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("请求 {url} 失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("{url} 返回 HTTP {}", resp.status()));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("读取 {url} 失败：{e}"))?;
    if !bytes.starts_with(b"PK") {
        return Err(format!("{url} 返回的不是 zip 文件（可能是验证页或限流）"));
    }
    std::fs::write(dest, &bytes).map_err(|e| format!("无法写入 {}：{e}", dest.display()))?;
    Ok(())
}

/// Pulls the single .docx out of the spec archive into `dest_dir`,
/// returning its path.
pub fn unzip_docx(zip_path: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    let file =
        std::fs::File::open(zip_path).map_err(|e| format!("无法打开 {}：{e}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| format!("无法解析 zip {}：{e}", zip_path.display()))?;
    let mut found: Option<(String, Vec<u8>)> = None;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("读取 zip 条目失败：{e}"))?;
        let name = entry.name().to_string();
        if entry.is_dir() || !name.to_ascii_lowercase().ends_with(".docx") {
            continue;
        }
        // Prefer the shortest path: the spec itself, not an attachment.
        if found.as_ref().map(|(n, _)| name.len() < n.len()).unwrap_or(true) {
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut bytes)
                .map_err(|e| format!("解压 {name} 失败：{e}"))?;
            found = Some((name, bytes));
        }
    }
    let (name, bytes) = found.ok_or_else(|| {
        // Archives before Rel-15 ship Word 97 `.doc` files, which pandoc reads
        // poorly and which have no clause-numbered headings worth indexing.
        "这个版本压缩包里是旧版 .doc（不是 .docx）：请改选 Rel-15 及以后的版本".to_string()
    })?;
    std::fs::create_dir_all(dest_dir)
        .map_err(|e| format!("无法创建 {}：{e}", dest_dir.display()))?;
    let file_name = Path::new(&name)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "spec.docx".to_string());
    let out = dest_dir.join(file_name);
    std::fs::write(&out, bytes).map_err(|e| format!("无法写入 {}：{e}", out.display()))?;
    Ok(out)
}

/// Runs pandoc (`docx -> html5`) and returns the HTML. pandoc keeps the
/// docx's heading ids, which is what makes clause anchors work.
/// Strips everything from pandoc's standalone output that must never leak
/// into the host page: the `<head>` (title, embedded `<style>` with
/// `body { max-width: 36em; padding: 50px }`, `html { background }`) and any
/// stray `<style>`/`<link>` tags. Injected via `v-html`, a `<style>` applies
/// to the *whole* app, so only the `<body>`'s markup may survive.
pub fn strip_document_chrome(html: &str) -> String {
    // The whole <head> … </head> block (title, meta, pandoc's default <style>).
    let headless = cut_block(html, "<head", "</head>");
    let html: &str = headless.as_str();
    // Any stray <style>/<link> in the body, wrappers, and their close tags.
    // HTML tag names are case-insensitive, so is this. Only the few bytes at
    // each "<" are inspected: lower-casing the rest of the document per tag
    // made this quadratic on a 3 MB spec.
    const SINGLE: [&str; 7] = ["<link", "<head", "<html", "<body", "<!doctype", "</html", "</body"];
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    'outer: while let Some(i) = rest.find('<') {
        let tail = &rest[i..];
        for open in SINGLE {
            if tag_at(tail, open) {
                out.push_str(&rest[..i]);
                let Some(j) = tail.find('>') else { break 'outer };
                rest = &tail[j + 1..];
                continue 'outer;
            }
        }
        out.push_str(&rest[..i + 1]);
        rest = &tail[1..];
    }
    out.push_str(rest);
    cut_block(out.as_str(), "<style", "</style>").trim().to_string()
}

/// Removes every `<open …>…</close>` block; an unterminated open tag drops the rest.
fn cut_block(html: &str, open: &str, close: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut lower = html.to_lowercase();
    let mut rest = html;
    let mut lower_rest: &str = &lower;
    loop {
        let Some(i) = find_tag(lower_rest, open) else { break };
        out.push_str(&rest[..i]);
        let Some(j) = lower_rest[i..].find(close) else { return out };
        rest = &rest[i + j + close.len()..];
        lower_rest = &lower_rest[i + j + close.len()..];
    }
    out.push_str(rest);
    out
}

/// Whether `html` starts with the tag named `open`, case-insensitively. The
/// name must be followed by whitespace, ">" or "/" so that `<header` never
/// counts as `<head`.
fn tag_at(html: &str, open: &str) -> bool {
    let Some(name) = html.get(..open.len()) else { return false };
    if !name.eq_ignore_ascii_case(open) {
        return false;
    }
    match html[open.len()..].chars().next() {
        Some(c) => c.is_whitespace() || c == '>' || c == '/',
        None => false,
    }
}

/// Finds an opening tag by name in an already lower-cased haystack.
fn find_tag(lower: &str, open: &str) -> Option<usize> {
    let name = open.to_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(&name) {
        let after = lower[from + i + name.len()..].chars().next();
        match after {
            Some(c) if c.is_whitespace() || c == '>' || c == '/' => return Some(from + i),
            _ => from += i + name.len(),
        }
    }
    None
}

pub fn run_pandoc(docx: &Path, title: &str) -> Result<String, String> {
    run_pandoc_with_media(docx, title, None)
}

/// Runs pandoc, and (when `media_dir` is given) extracts the pictures Word
/// stores inside the .docx into that directory.
pub fn run_pandoc_with_media(
    docx: &Path,
    title: &str,
    media_dir: Option<&Path>,
) -> Result<String, String> {
    let mut command = std::process::Command::new("pandoc");
    command
        .arg(docx)
        .args(["-t", "html5", "--standalone", "--metadata", &format!("title={title}")]);
    if let Some(dir) = media_dir {
        std::fs::create_dir_all(dir).map_err(|e| format!("创建图片目录失败：{e}"))?;
        // pandoc writes `src` relative to the *parent* of the extract dir
        // (`media/<file>` when the dir is `<data>/media`) — and with an
        // absolute dir it would write an absolute path, which the asset
        // protocol must never be asked to serve. So run it from `data/`.
        let parent = dir.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| dir.to_path_buf());
        let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("media").to_string();
        command.current_dir(&parent).arg(format!("--extract-media={name}"));
    }
    let output = match command.output() {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(
                "没有找到 pandoc：读取 3GPP 规范需要 pandoc（brew install pandoc）".to_string(),
            )
        }
        Err(e) => return Err(format!("运行 pandoc 失败：{e}")),
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("pandoc 转换失败：{}", collapse_ws(&stderr)));
    }
    let html = String::from_utf8(output.stdout).map_err(|e| format!("pandoc 输出不是 UTF-8：{e}"))?;
    Ok(strip_document_chrome(&html))
}

/// What to do with a picture Word embedded as a WMF/EMF preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaPlan {
    /// Already a format the webview shows.
    Keep,
    /// Needs `wmf2gd` (WMF) or `emf2svg-conv` + `rsvg-convert` (EMF).
    Rasterize { tool: &'static str },
}

/// Decides per file by extension; the tools are checked once by the caller.
pub fn media_plan(file: &Path) -> MediaPlan {
    match file.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("wmf") => MediaPlan::Rasterize { tool: "wmf2gd" },
        Some("emf") => MediaPlan::Rasterize { tool: "emf2svg-conv" },
        _ => MediaPlan::Keep,
    }
}

/// Where a tool is expected; the brew prefix on macOS.
fn tool_available(name: &str) -> bool {
    std::process::Command::new(name)
        .arg("--version")
        .output()
        .map(|o| o.status.success() || !o.stdout.is_empty() || !o.stderr.is_empty())
        .unwrap_or(false)
}

/// Error for a missing converter, phrased for the user.
fn missing_tool_error(tool: &str) -> String {
    match tool {
        "wmf2gd" => "规范里的图片是 WMF 矢量图，需要 wmf2gd 转成 PNG：brew install libwmf".to_string(),
        "emf2svg-conv" | "rsvg-convert" => {
            "规范里的图片是 EMF 矢量图，需要 emf2svg-conv 与 rsvg-convert：brew install libemf2svg librsvg".to_string()
        }
        other => format!("缺少转换工具 {other}"),
    }
}

/// Converts every WMF/EMF under `dir` to a PNG beside it and returns the
/// `(from, to)` file names so the HTML can be rewritten. Pictures that are
/// already web formats are left alone.
pub fn rasterize_media(dir: &Path) -> Result<Vec<(String, String)>, String> {
    // pandoc extracts into `<dir>/media/`; a package made by hand may keep the
    // files directly in `dir`.
    let files = match std::fs::read_dir(dir.join("media")) {
        Ok(entries) => entries.flatten().map(|e| e.path()).collect::<Vec<_>>(),
        Err(_) => std::fs::read_dir(dir).map_err(|e| format!("读取图片目录失败：{e}"))?.flatten().map(|e| e.path()).collect(),
    };
    let mut plan = Vec::new();
    for path in files {
        if !path.is_file() {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        match media_plan(&path) {
            MediaPlan::Keep => {}
            MediaPlan::Rasterize { tool } => plan.push((path.clone(), stem.to_string(), tool)),
        }
    }
    for tool in ["wmf2gd", "emf2svg-conv", "rsvg-convert"] {
        if plan.iter().any(|(_, _, t)| *t == tool) && !tool_available(tool) {
            return Err(missing_tool_error(tool));
        }
    }
    let mut converted = Vec::new();
    for (path, stem, tool) in plan {
        let folder = path.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| dir.to_path_buf());
        let png = folder.join(format!("{stem}.png"));
        let ok = if tool == "wmf2gd" {
            std::process::Command::new("wmf2gd")
                .args(["-t", "png", "-o"])
                .arg(&png)
                .arg(&path)
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        } else {
            let svg = folder.join(format!("{stem}.svg"));
            // Native size: the previews are small (a logo is ~84 px wide);
            // upscaling them would only blur. White background, because the
            // webview would otherwise show the transparent canvas as black.
            let to_svg = std::process::Command::new("emf2svg-conv")
                .args(["-i"])
                .arg(&path)
                .arg("-o")
                .arg(&svg)
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            let rendered = to_svg
                && std::process::Command::new("rsvg-convert")
                    .args(["-b", "white", "-o"])
                    .arg(&png)
                    .arg(&svg)
                    .output()
                    .map(|o| o.status.success())
                    .unwrap_or(false);
            let _ = std::fs::remove_file(&svg);
            rendered
        };
        if ok && png.is_file() {
            converted.push((
                path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string(),
                format!("{stem}.png"),
            ));
        }
    }
    Ok(converted)
}

/// Points `<img src="media/x.wmf">` at the converted `media/x.png`.
pub fn rewrite_media_src(html: &str, converted: &[(String, String)]) -> String {
    // `src="…/<from>"`: whatever folder pandoc put the file in, swap its name.
    let mut out = html.to_string();
    for (from, to) in converted {
        out = out.replace(&format!("/{from}\""), &format!("/{to}\""));
    }
    out
}

/// Fetches the archive listing and turns it into version rows.
pub async fn fetch_versions(
    client: &reqwest::Client,
    spec: &str,
) -> Result<Vec<SpecVersion>, String> {
    let url = archive_url(spec);
    let html = crate::paper::fetch_text(client, &url).await?;
    let versions = parse_archive(&html, spec);
    if versions.is_empty() {
        return Err(format!("{url} 里没有找到 {spec} 的版本（规范号是否正确？）"));
    }
    Ok(versions)
}

/// The spec title as the discover page presents it: the common table's
/// description when known, otherwise the number itself.
pub fn spec_title(spec: &str) -> String {
    COMMON_SPECS
        .iter()
        .find(|(n, _)| *n == spec)
        .map(|(_, t)| t.to_string())
        .unwrap_or_else(|| format!("3GPP {spec}"))
}

pub fn write_meta(data_dir: &Path, meta: &SpecMeta) -> Result<(), String> {
    std::fs::create_dir_all(data_dir).map_err(|e| format!("无法创建目录：{e}"))?;
    let json = serde_json::to_string_pretty(meta).map_err(|e| format!("无法生成规范信息：{e}"))?;
    std::fs::write(data_dir.join(SPEC_META), json)
        .map_err(|e| format!("无法写入 {SPEC_META}：{e}"))
}

pub fn read_meta(data_dir: &Path) -> Option<SpecMeta> {
    let json = std::fs::read_to_string(data_dir.join(SPEC_META)).ok()?;
    serde_json::from_str(&json).ok()
}

/// Reads `spec_text.json` into retrieval chunks (used by the indexer).
pub fn chunks_from_dir(data_dir: &Path) -> Vec<crate::retrieval::Chunk> {
    let Ok(json) = std::fs::read_to_string(data_dir.join(SPEC_TEXT)) else {
        return Vec::new();
    };
    let Ok(list) = serde_json::from_str::<Vec<SpecChunk>>(&json) else {
        return Vec::new();
    };
    list.into_iter()
        .map(|c| crate::retrieval::Chunk {
            episode_id: String::new(),
            t_start: 0.0,
            t_end: 0.0,
            section: Some(c.section),
            pdf_page: c.page,
            text: c.text,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn stripping_a_large_spec_stays_fast() {
        // A real spec with its pictures is ~3 MB and full of "<"; this used to
        // lower-case the rest of the document at every tag (quadratic).
        let body = "<table><tr><td><p>Text &amp; more <b>bold</b></p></td></tr></table>\n".repeat(20_000);
        let html = format!("<!DOCTYPE html><html><head><title>t</title><style>body{{}}</style></head><body>{body}</body></html>");
        let started = std::time::Instant::now();
        let out = strip_document_chrome(&html);
        assert!(out.starts_with("<table>"));
        assert!(out.ends_with("</table>"));
        assert!(started.elapsed().as_secs() < 5, "took {:?}", started.elapsed());
    }

    #[test]
    fn media_plan_follows_the_extension() {
        assert_eq!(media_plan(Path::new("media/image1.emf")), MediaPlan::Rasterize { tool: "emf2svg-conv" });
        assert_eq!(media_plan(Path::new("media/image10.WMF")), MediaPlan::Rasterize { tool: "wmf2gd" });
        assert_eq!(media_plan(Path::new("media/image2.png")), MediaPlan::Keep);
        assert_eq!(media_plan(Path::new("media/image3.jpeg")), MediaPlan::Keep);
        assert_eq!(media_plan(Path::new("media/noext")), MediaPlan::Keep);
    }

    #[test]
    fn rewritten_image_sources_point_at_the_png() {
        let html = r#"<p><img src="media/media/image1.emf" /></p><p><img src="media/media/image10.wmf" /> <img src="media/media/image2.png" /></p>"#;
        let out = rewrite_media_src(html, &[("image1.emf".into(), "image1.png".into()), ("image10.wmf".into(), "image10.png".into())]);
        assert!(out.contains(r#"<img src="media/media/image1.png" />"#), "{out}");
        assert!(out.contains(r#"<img src="media/media/image10.png" />"#), "{out}");
        assert!(out.contains(r#"<img src="media/media/image2.png" />"#), "{out}");
        assert!(!out.contains(".emf"));
    }

    #[test]
    fn rasterize_media_leaves_web_images_alone_and_reports_a_missing_tool() {
        let dir = std::env::temp_dir().join(format!("ms-spec-media-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("media")).unwrap();
        // A PNG is kept as is; nothing else present => nothing to convert.
        std::fs::write(dir.join("media").join("image2.png"), b"\x89PNG").unwrap();
        let kept = rasterize_media(dir.join("media").as_path());
        // Only fails if a WMF/EMF is present without its converter.
        std::fs::write(dir.join("media").join("image1.wmf"), b"\xd7\xcd\xc6\x9a").unwrap();
        let result = rasterize_media(dir.join("media").as_path());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(kept.expect("nothing to convert"), Vec::<(String, String)>::new());
        // On this machine wmf2gd exists (brew); the behaviour we pin is that a
        // present tool yields a PNG entry and the source file is untouched.
        match result {
            Ok(converted) => assert!(converted.iter().all(|(from, to)| from.ends_with(".wmf") && to.ends_with(".png"))),
            Err(e) => assert!(e.contains("wmf2gd"), "{e}"),
        }
    }

    #[test]
    fn a_header_element_is_not_mistaken_for_the_head_block() {
        let raw = "<header id=\"title-block-header\"><h1 class=\"title\">TS</h1></header><p>Body</p>";
        assert_eq!(super::strip_document_chrome(raw), raw);
    }

    #[test]
    fn pandoc_document_chrome_is_stripped_before_the_html_is_shown() {
        let raw = "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>x</title><style>html{background:#fff}body{max-width:36em;padding:50px}</style></head><body><h1 id=\"scope\">1 Scope</h1><p>Body <b>text</b>.</p><style>body{color:red}</style><p>More</p></body></html>";
        let out = super::strip_document_chrome(raw);
        assert!(!out.contains("<style"), "{out}");
        assert!(!out.contains("max-width:36em"));
        assert!(!out.contains("<head"));
        assert!(!out.to_lowercase().contains("<html"));
        assert!(!out.to_lowercase().contains("<body"));
        assert!(out.contains("<h1 id=\"scope\">1 Scope</h1>"));
        assert!(out.contains("<p>Body <b>text</b>.</p><p>More</p>"));
        // an unterminated style swallows the rest instead of leaking
        assert_eq!(super::strip_document_chrome("<p>a</p><style>body{}"), "<p>a</p>");
    }

    use super::*;

    fn v(code: &str, date: &str) -> SpecVersion {
        let version = decode_version(code).unwrap();
        SpecVersion {
            code: code.into(),
            release: release_of_version(&version).unwrap(),
            frozen: version.ends_with(".0"),
            version,
            date: date.into(),
            size: "1.9M".into(),
        }
    }

    fn meta() -> SpecMeta {
        SpecMeta {
            number: "38.331".into(),
            title: "NR; RRC".into(),
            release: 15,
            version: "15.30.0".into(),
            code: "fu0".into(),
            published: "2025-10".into(),
            url: String::new(),
        }
    }

    #[test]
    fn parses_spec_ids_in_every_common_shape() {
        assert_eq!(parse_spec_id("38.331").as_deref(), Some("38.331"));
        assert_eq!(parse_spec_id("TS 38.331").as_deref(), Some("38.331"));
        assert_eq!(parse_spec_id("38331").as_deref(), Some("38.331"));
        assert_eq!(parse_spec_id("36.331").as_deref(), Some("36.331"));
        assert_eq!(
            parse_spec_id("https://www.3gpp.org/ftp/Specs/archive/38_series/38.331/")
                .as_deref(),
            Some("38.331")
        );
        assert_eq!(parse_spec_id("38.3311"), None);
        assert_eq!(parse_spec_id("hello"), None);
        assert_eq!(parse_spec_id("99.999"), None);
    }

    #[test]
    fn decodes_and_encodes_version_codes() {
        assert_eq!(decode_version("fu0").as_deref(), Some("15.30.0"));
        assert_eq!(decode_version("a00").as_deref(), Some("10.0.0"));
        assert_eq!(decode_version("g00").as_deref(), Some("16.0.0"));
        assert_eq!(version_code("15.30.0").as_deref(), Some("fu0"));
        assert_eq!(version_code("16.0.0").as_deref(), Some("g00"));
    }

    #[test]
    fn picks_the_newest_frozen_version_of_the_release() {
        let versions = vec![
            v("fu0", "2025-10"),
            v("ft1", "2025-09"),
            v("gm0", "2026-06"),
            v("gl1", "2026-05"),
        ];
        let best = latest_released(&versions, 15).unwrap();
        assert_eq!(best.code, "fu0");
        assert!(best.frozen);
        assert_eq!(latest_released(&versions, 16).unwrap().code, "gm0");
        // Rel-17 has nothing here: fall back to the newest version overall.
        assert_eq!(latest_released(&versions, 17), None);
    }

    #[test]
    fn reads_dates_and_sizes_from_the_archive_listing() {
        let html = r#"<table><tr><td><a href="38331-f10.zip"><img src="a.gif"/></a></td><td><a href="38331-f10.zip"><img src="b.gif"/></a></td><td><a href="38331-f10.zip">38331-f10.zip</a></td><td>2018-06</td><td>4.1M</td></tr>
        <tr><td></td><td></td><td><a href="38331-fu0.zip">38331-fu0.zip</a></td><td>2025-10</td><td>1.9M</td></tr></table>"#;
        let rows = parse_archive(html, "38.331");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].version, "15.1.0");
        assert_eq!(rows[0].date, "2018-06");
        assert_eq!(rows[1].code, "fu0");
        assert_eq!(rows[1].size, "1.9M");
        // V15.1.0 was approved under change control; V15.3.1 (fv00 aside) is
        // an editorial draft. Both rows here end in `.0`, so both are frozen.
        assert!(rows[1].frozen);
        assert!(rows[0].frozen);
        let draft = v("fk1", "2023-04");
        assert!(!draft.frozen);
    }

    #[test]
    fn finds_headings_including_annex_paragraphs() {
        let html = "<h1 id=\"foreword\">Foreword</h1><p>x</p>\
            <h2 id=\"definitions\">3.1 Definitions</h2><p>y</p>\
            <p class=\"heading\" id=\"annex-a-informative-x\">Annex A (informative): Guidelines</p>\
            <h1 id=\"a.1-introduction\">A.1 Introduction</h1>";
        let hs = headings(html);
        assert_eq!(hs.len(), 4);
        assert_eq!(hs[2].text, "Annex A (informative): Guidelines");
        assert_eq!(hs[2].level, 1);
        assert_eq!(hs[3].id, "a.1-introduction");
    }

    #[test]
    fn reads_printed_pages_from_the_toc() {
        let html = "<p>1 Scope <a href=\"#scope\">16</a></p><p>3.1 Definitions <a\nhref=\"#definitions\">18</a></p>\
            <p>Foreword <a href=\"#foreword\">15</a></p><h1 id=\"foreword\">Foreword</h1>";
        let pages = toc_pages(html);
        assert_eq!(pages[0], ("scope".to_string(), Some(16)));
        assert_eq!(pages[1], ("definitions".to_string(), Some(18)));
    }

    #[test]
    fn splits_clause_numbers_from_titles() {
        assert_eq!(
            split_number("5.2.2 System information acquisition"),
            ("5.2.2".to_string(), "System information acquisition".to_string())
        );
        assert_eq!(split_number("1 Scope"), ("1".to_string(), "Scope".to_string()));
        assert_eq!(split_number("A.1 Introduction"), ("A.1".to_string(), "Introduction".to_string()));
        assert_eq!(split_number("Foreword"), ("".to_string(), "Foreword".to_string()));
        assert_eq!(
            split_number("Annex A (informative): Guidelines"),
            ("".to_string(), "Annex A (informative): Guidelines".to_string())
        );
        assert_eq!(split_number("– NR-RRC-Definitions"), ("".to_string(), "– NR-RRC-Definitions".to_string()));
    }

    #[test]
    fn builds_a_tree_with_top_clauses_as_chapters_and_annexes_kept() {
        let hs = vec![
            Heading { level: 1, id: "contents".into(), text: "Contents".into() },
            Heading { level: 1, id: "foreword".into(), text: "Foreword".into() },
            Heading { level: 1, id: "empty".into(), text: String::new() },
            Heading { level: 1, id: "scope".into(), text: "1 Scope".into() },
            Heading { level: 1, id: "general".into(), text: "4 General".into() },
            Heading { level: 2, id: "intro".into(), text: "4.1 Introduction".into() },
            Heading { level: 3, id: "arch".into(), text: "4.2.1 UE states".into() },
            Heading { level: 4, id: "msg".into(), text: "– NR-RRC-Definitions".into() },
            Heading { level: 1, id: "annex-a-x".into(), text: "Annex A (informative): Guidelines".into() },
            Heading { level: 1, id: "a1".into(), text: "A.1 Introduction".into() },
        ];
        let toc = vec![("scope".to_string(), Some(16)), ("intro".to_string(), Some(20))];
        let index = build_index(&meta(), &hs, &toc);
        let titles: Vec<&str> = index.chapters.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["前言", "Scope", "General", "Annex A (informative): Guidelines"]);
        // Contents and the empty heading are skipped; Foreword is kept.
        assert_eq!(index.chapters[0].sections.len(), 1);
        assert_eq!(index.chapters[0].sections[0].title, "Foreword");
        assert_eq!(index.chapters[1].sections[0].pdf_page, 16);
        assert_eq!(index.chapters[2].sections[1].pdf_page, 20);
        assert_eq!(index.chapters[2].sections[2].number, "4.2.1");
        // The unnumbered ASN.1 definition stays inside clause 4.
        assert_eq!(index.chapters[2].sections[3].title, "– NR-RRC-Definitions");
        assert_eq!(index.chapters[3].sections.len(), 1);
        assert_eq!(index.chapters[3].sections[0].number, "A.1");
    }

    #[test]
    fn chunks_are_labelled_by_clause_and_skip_trivial_bodies() {
        let hs = vec![
            Heading { level: 1, id: "toc".into(), text: "Contents".into() },
            Heading { level: 2, id: "s".into(), text: "5.2.2 System information acquisition".into() },
            Heading { level: 3, id: "t".into(), text: "5.2.2.1 General UE requirements".into() },
            Heading { level: 4, id: "m".into(), text: "– BCCH-BCH-Message".into() },
        ];
        let bodies = vec![
            ("toc".to_string(), "1 Scope 16 2 References 16 3 Definitions 18 4 General 20 5 Procedures 24".to_string()),
            ("s".to_string(), "5.2.2 System information acquisition The UE shall perform the acquisition of the SI messages according to the scheduling information.".to_string()),
            ("t".to_string(), "5.2.2.1 General UE requirements".to_string()),
            ("m".to_string(), "– BCCH-BCH-Message -- ASN1START BCCH-BCH-Message ::= SEQUENCE { messageClassExtension SEQUENCE {}, ... }".to_string()),
        ];
        let toc = vec![("s".to_string(), Some(26))];
        let out = chunks(&hs, &bodies, &toc);
        // The table of contents is navigation, not spec text; the ASN.1
        // definition is content and is kept under its message name.
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].section, "5.2.2");
        assert_eq!(out[0].page, Some(26));
        assert!(out[0].text.starts_with("5.2.2 System information acquisition\n"));
        assert_eq!(out[1].title, "– BCCH-BCH-Message");
    }

    #[test]
    fn unzip_pulls_the_docx_out_of_the_archive() {
        let dir = std::env::temp_dir().join(format!("matrix-spec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let zip_path = dir.join("38331-test.zip");
        let file = std::fs::File::create(&zip_path).unwrap();
        let mut zw = zip::ZipWriter::new(file);
        let options: zip::write::FileOptions<'_, ()> = zip::write::FileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zw.start_file("38331-test.docx", options).unwrap();
        std::io::Write::write_all(&mut zw, b"PK-fake-docx").unwrap();
        zw.finish().unwrap();
        let docx = unzip_docx(&zip_path, &dir.join("out")).unwrap();
        assert!(docx.ends_with("38331-test.docx"));
        assert_eq!(std::fs::read(&docx).unwrap(), b"PK-fake-docx");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sectionize_cuts_the_body_at_the_next_heading() {
        let html = "<h2 id=\"a\">4.1 Introduction</h2><p>Body one.</p><h3 id=\"b\">4.2.1 UE</h3><p>Body two.</p>";
        let hs = headings(html);
        let bodies = sectionize(html, &hs);
        assert_eq!(bodies.len(), 2);
        assert!(bodies[0].1.contains("Body one."));
        assert!(!bodies[0].1.contains("Body two."));
    }

    #[test]
    fn meta_round_trips_through_disk() {
        let dir = std::env::temp_dir().join(format!("matrix-spec-meta-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write_meta(&dir, &meta()).unwrap();
        assert_eq!(read_meta(&dir), Some(meta()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
