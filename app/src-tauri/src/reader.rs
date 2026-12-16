//! Whole-paper bilingual reader (对照读本).
//!
//! Follows the nature-reader output contract:
//! `paper.md` + `source_map.json` + `translation_notes.md` + `assets/`.
//! The reader is built from the stored text layer (`paper_text.json`), the
//! paper metadata, and the PDF's embedded raster images. Translations reuse
//! the document translation cache (`document-v2` fingerprint keys).

use crate::paper::{PaperMeta, SectionText};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const READER_DIR: &str = "reader";
pub const PAPER_MD: &str = "paper.md";
pub const SOURCE_MAP: &str = "source_map.json";
pub const TRANSLATION_NOTES: &str = "translation_notes.md";
pub const BUNDLE_FILE: &str = "bundle.json";
pub const ASSETS_DIR: &str = "assets";
pub const FIGURES_DIR: &str = "assets/figures";

/// Progress event sent to the UI while a reader is generated.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReaderEvent {
    /// `prepare` | `translate` | `save` | `done`
    pub stage: String,
    pub message: String,
    pub done: usize,
    pub total: usize,
    pub block_id: String,
    pub text: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ReaderPaper {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub venue: String,
    #[serde(default)]
    pub source_type: String,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub source_path: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ReaderBlock {
    pub id: String,
    #[serde(default)]
    pub page: i64,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub order: usize,
    #[serde(default)]
    pub original_text: String,
    #[serde(default)]
    pub translation: String,
    #[serde(default)]
    pub bbox: [f64; 4],
    #[serde(default)]
    pub confidence: String,
    #[serde(default)]
    pub refs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insert_after: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ReaderPage {
    pub page: i64,
    #[serde(default)]
    pub block_ids: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ReaderFigure {
    pub id: String,
    #[serde(default)]
    pub page: i64,
    #[serde(default)]
    pub caption_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_path: Option<String>,
    #[serde(default)]
    pub bbox: [f64; 4],
    #[serde(default)]
    pub placement_hint: String,
    #[serde(default)]
    pub placed_after: String,
    #[serde(default)]
    pub alt_text: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ReaderEquation {
    pub id: String,
    #[serde(default)]
    pub page: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equation_number: Option<String>,
    #[serde(default)]
    pub latex: String,
    #[serde(default)]
    pub bbox: [f64; 4],
    #[serde(default)]
    pub confidence: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_path: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ReaderGlossary {
    #[serde(default)]
    pub term: String,
    #[serde(default)]
    pub translation: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ReaderDocument {
    #[serde(default)]
    pub paper: ReaderPaper,
    #[serde(default)]
    pub blocks: Vec<ReaderBlock>,
    #[serde(default)]
    pub pages: Vec<ReaderPage>,
    #[serde(default)]
    pub figures: Vec<ReaderFigure>,
    #[serde(default)]
    pub equations: Vec<ReaderEquation>,
    #[serde(default)]
    pub glossary: Vec<ReaderGlossary>,
}

/// `source_map.json` plus the prose translation notes and metadata used by
/// the in-app view. `bundle.json` stores this whole shape.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ReaderBundle {
    #[serde(flatten)]
    pub document: ReaderDocument,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub generated_at: i64,
    #[serde(default)]
    pub draft: bool,
}

pub struct AssetFile {
    /// Path relative to the reader directory (`assets/figures/F001.png`).
    pub path: String,
    pub bytes: Vec<u8>,
    pub content_type: String,
}

pub struct BuiltReader {
    pub document: ReaderDocument,
    pub assets: Vec<AssetFile>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug)]
struct CaptionLabel {
    kind: CaptionKind,
    number: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CaptionKind {
    Figure,
    Table,
}

#[derive(Clone, Debug)]
struct Draft {
    kind: &'static str,
    original: String,
    page: i64,
    caption: Option<CaptionLabel>,
    equation_number: Option<String>,
    confidence: String,
}

/// Builds the reader document (ids, figures, equations, images, page index)
/// from the stored paper text. No network; translation is applied later.
pub fn build_document(
    meta: &PaperMeta,
    sections: &[SectionText],
    images: &[ExtractedImage],
    page_texts: &[String],
    source_path: &str,
    glossary: Vec<ReaderGlossary>,
) -> BuiltReader {
    let drafts = collect_drafts(sections);
    let mut blocks: Vec<ReaderBlock> = Vec::with_capacity(drafts.len());
    let mut captions: HashMap<String, CaptionLabel> = HashMap::new();
    let mut equation_numbers: HashMap<String, String> = HashMap::new();
    let mut s_count = 0usize;
    let mut c_count = 0usize;
    let mut t_count = 0usize;
    let mut e_count = 0usize;
    for draft in drafts {
        let (id, _) = match draft.kind {
            "caption" => {
                c_count += 1;
                (format!("C{c_count:03}"), draft.kind)
            }
            "table" => {
                t_count += 1;
                (format!("T{t_count:03}"), draft.kind)
            }
            "equation" => {
                e_count += 1;
                (format!("E{e_count:03}"), draft.kind)
            }
            _ => {
                s_count += 1;
                (format!("S{s_count:03}"), draft.kind)
            }
        };
        if let Some(label) = draft.caption {
            captions.insert(id.clone(), label);
        }
        if let Some(number) = draft.equation_number {
            equation_numbers.insert(id.clone(), number);
        }
        let order = blocks.len() + 1;
        blocks.push(ReaderBlock {
            id,
            page: draft.page.max(1),
            kind: draft.kind.to_string(),
            order,
            original_text: draft.original,
            translation: String::new(),
            bbox: [0.0; 4],
            confidence: draft.confidence,
            refs: Vec::new(),
            insert_after: None,
        });
    }
    if !page_texts.is_empty() {
        refine_block_pages(&mut blocks, page_texts);
    }

    let mut figures: Vec<ReaderFigure> = Vec::new();
    let mut equations: Vec<ReaderEquation> = Vec::new();
    let mut previous = String::new();
    let mut f_count = 0usize;
    let mut e_fig_count = 0usize;
    for block in blocks.iter_mut() {
        if block.kind == "caption" {
            if let Some(label) = captions.get(&block.id).cloned() {
                if label.kind == CaptionKind::Figure {
                    f_count += 1;
                    let fid = format!("F{f_count:03}");
                    figures.push(ReaderFigure {
                        id: fid.clone(),
                        page: block.page,
                        caption_id: block.id.clone(),
                        image_path: None,
                        bbox: [0.0; 4],
                        placement_hint: format!("p.{} {}", block.page, block.id),
                        placed_after: previous.clone(),
                        alt_text: format!("Fig. {}", label.number),
                    });
                    block.refs.push(fid);
                }
            }
        } else if block.kind == "equation" {
            e_fig_count += 1;
            let eid = format!("E{e_fig_count:03}");
            equations.push(ReaderEquation {
                id: eid.clone(),
                page: block.page,
                equation_number: equation_numbers.get(&block.id).cloned(),
                latex: block.original_text.clone(),
                bbox: [0.0; 4],
                confidence: block.confidence.clone(),
                image_path: None,
            });
            block.refs.push(eid);
        }
        previous = block.id.clone();
    }

    let visuals = attach_images(&mut figures, images);
    let pages = {
        let mut map: BTreeMap<i64, Vec<String>> = BTreeMap::new();
        for block in &blocks {
            map.entry(block.page.max(1)).or_default().push(block.id.clone());
        }
        map.into_iter()
            .map(|(page, block_ids)| ReaderPage { page, block_ids })
            .collect()
    };
    let source_type = if meta.has_html {
        "arxiv-html".to_string()
    } else if !meta.arxiv_id.trim().is_empty() {
        "arxiv-pdf".to_string()
    } else {
        "pdf".to_string()
    };
    let document = ReaderDocument {
        paper: ReaderPaper {
            title: meta.title.clone(),
            venue: meta.venue.clone(),
            source_type,
            language: "en".to_string(),
            source_path: source_path.to_string(),
        },
        blocks,
        pages,
        figures,
        equations,
        glossary,
    };
    BuiltReader {
        document,
        assets: visuals.assets,
        warnings: visuals.warnings,
    }
}

struct Visuals {
    assets: Vec<AssetFile>,
    warnings: Vec<String>,
}

fn attach_images(figures: &mut [ReaderFigure], images: &[ExtractedImage]) -> Visuals {
    let mut used = vec![false; images.len()];
    let mut assets = Vec::new();
    let mut warnings = Vec::new();
    for figure in figures.iter_mut() {
        let chosen = images
            .iter()
            .enumerate()
            .find(|(i, img)| !used[*i] && img.page == figure.page)
            .map(|(i, _)| i);
        if let Some(index) = chosen {
            used[index] = true;
            let image = &images[index];
            let path = format!("{}/{}.{}", FIGURES_DIR, figure.id, image.ext);
            figure.image_path = Some(path.clone());
            assets.push(AssetFile {
                path,
                bytes: image.data.clone(),
                content_type: if image.ext == "png" {
                    "image/png".to_string()
                } else {
                    "image/jpeg".to_string()
                },
            });
        } else {
            warnings.push(format!(
                "{}（p.{}）没有可用的位图：保留图注，图像请参见 PDF 原页（可能是矢量图）。",
                figure.id, figure.page
            ));
        }
    }
    for (index, image) in images.iter().enumerate() {
        if !used[index] {
            warnings.push(format!(
                "p.{} 的嵌入图片（{}×{}）未能对应到图注，未纳入读本。",
                image.page, image.width, image.height
            ));
        }
    }
    Visuals { assets, warnings }
}

/// The text blocks that should be translated (headings, paragraphs, captions,
/// table rows). Equations stay in LaTeX.
pub fn translatable_indices(document: &ReaderDocument) -> Vec<usize> {
    document
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| {
            matches!(block.kind.as_str(), "heading" | "paragraph" | "caption" | "table" | "table_row")
                && !block.original_text.trim().is_empty()
        })
        .map(|(index, _)| index)
        .collect()
}

fn collect_drafts(sections: &[SectionText]) -> Vec<Draft> {
    let mut drafts: Vec<Draft> = Vec::new();
    let mut caption_index: HashMap<String, usize> = HashMap::new();
    let mut seen: HashSet<String> = HashSet::new();
    for section in sections {
        let page = section.page.max(1);
        let title = section.title.trim();
        let heading_full = {
            let number = section.number.trim();
            if title.is_empty() {
                String::new()
            } else if number.is_empty() {
                title.to_string()
            } else {
                format!("{number} {title}")
            }
        };
        if !heading_full.is_empty() {
            push_draft(
                &mut drafts,
                &mut caption_index,
                &mut seen,
                Draft {
                    kind: "heading",
                    original: heading_full.clone(),
                    page,
                    caption: None,
                    equation_number: None,
                    confidence: "high".to_string(),
                },
            );
        }
        let mut lines: Vec<String> = section
            .text
            .split('\n')
            .map(|line| line.replace('\u{a0}', " ").trim().to_string())
            .filter(|line| !line.is_empty())
            .collect();
        if let Some(first) = lines.first_mut() {
            if !heading_full.is_empty() {
                if let Some(rest) = strip_prefix_ci(first, &heading_full) {
                    *first = rest.trim().to_string();
                } else if let Some(rest) = strip_prefix_ci(first, title) {
                    *first = rest.trim().to_string();
                }
            }
        }
        lines.retain(|line| !line.is_empty());
        let mut i = 0usize;
        while i < lines.len() {
            let line = lines[i].clone();
            if let Some((latex, number)) = parse_standalone_equation(&line) {
                push_draft(
                    &mut drafts,
                    &mut caption_index,
                    &mut seen,
                    Draft {
                        kind: "equation",
                        original: latex,
                        page,
                        caption: None,
                        equation_number: number,
                        confidence: "high".to_string(),
                    },
                );
                i += 1;
                continue;
            }
            if let Some((start, body_start, label)) = find_caption_marker(&line) {
                let prefix = line[..start].trim();
                if !prefix.is_empty() {
                    let kind = if label.kind == CaptionKind::Table {
                        "table"
                    } else {
                        "paragraph"
                    };
                    push_draft(
                        &mut drafts,
                        &mut caption_index,
                        &mut seen,
                        Draft {
                            kind,
                            original: prefix.to_string(),
                            page,
                            caption: None,
                            equation_number: None,
                            confidence: "high".to_string(),
                        },
                    );
                }
                let mut caption_text = line[start..].trim().to_string();
                if line[body_start..].trim().is_empty() && i + 1 < lines.len() {
                    let next = lines[i + 1].trim();
                    if !next.is_empty() {
                        caption_text.push(' ');
                        caption_text.push_str(next);
                        i += 1;
                    }
                }
                push_draft(
                    &mut drafts,
                    &mut caption_index,
                    &mut seen,
                    Draft {
                        kind: "caption",
                        original: caption_text,
                        page,
                        caption: Some(label),
                        equation_number: None,
                        confidence: "high".to_string(),
                    },
                );
                i += 1;
                continue;
            }
            push_draft(
                &mut drafts,
                &mut caption_index,
                &mut seen,
                Draft {
                    kind: "paragraph",
                    original: line,
                    page,
                    caption: None,
                    equation_number: None,
                    confidence: "high".to_string(),
                },
            );
            i += 1;
        }
    }
    drafts
}

fn push_draft(
    drafts: &mut Vec<Draft>,
    caption_index: &mut HashMap<String, usize>,
    seen: &mut HashSet<String>,
    draft: Draft,
) {
    if let Some(label) = &draft.caption {
        let key = format!(
            "{}-{}",
            if label.kind == CaptionKind::Figure { "F" } else { "T" },
            label.number.to_lowercase()
        );
        if let Some(&index) = caption_index.get(&key) {
            let body = caption_body(&draft.original);
            let existing = &mut drafts[index];
            if !body.is_empty() && !existing.original.contains(&body) {
                existing.original.push('\n');
                existing.original.push_str(&body);
            }
            return;
        }
        caption_index.insert(key, drafts.len());
        drafts.push(draft);
        return;
    }
    let key = normalize_text(&draft.original);
    if key.chars().count() >= 8 {
        if seen.contains(&key) {
            return;
        }
        seen.insert(key);
    }
    drafts.push(draft);
}

fn caption_body(original: &str) -> String {
    match find_caption_marker(original) {
        Some((_, body_start, _)) => original[body_start..].trim().to_string(),
        None => original.trim().to_string(),
    }
}

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let prefix = prefix.trim();
    if prefix.is_empty() || text.len() < prefix.len() || !text.is_char_boundary(prefix.len()) {
        return None;
    }
    if text[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(text[prefix.len()..].trim_start_matches([' ', '\t', ':', '.']))
    } else {
        None
    }
}

fn normalize_text(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
        }
    }
    out
}

fn refine_block_pages(blocks: &mut [ReaderBlock], page_texts: &[String]) {
    let pages: Vec<String> = page_texts.iter().map(|text| normalize_text(text)).collect();
    for block in blocks.iter_mut() {
        let normalized = normalize_text(&block.original_text);
        if normalized.chars().count() < 24 {
            continue;
        }
        let needle: String = normalized.chars().take(32).collect();
        if needle.chars().count() < 24 {
            continue;
        }
        if let Some(index) = pages.iter().position(|page| page.contains(&needle)) {
            block.page = (index + 1) as i64;
        }
    }
}

fn strip_equation_number(line: &str) -> (String, Option<String>) {
    let trimmed = line.trim();
    if !trimmed.ends_with(')') {
        return (trimmed.to_string(), None);
    }
    let Some(open) = trimmed.rfind('(') else {
        return (trimmed.to_string(), None);
    };
    let inner = &trimmed[open + 1..trimmed.len() - 1];
    let valid = !inner.is_empty()
        && inner.chars().all(|ch| ch.is_ascii_digit() || ch == '.' || ch == '-')
        && open > 0
        && trimmed[..open].ends_with(char::is_whitespace);
    if !valid {
        return (trimmed.to_string(), None);
    }
    (trimmed[..open].trim().to_string(), Some(inner.to_string()))
}

fn parse_standalone_equation(line: &str) -> Option<(String, Option<String>)> {
    let (rest, number) = strip_equation_number(line);
    let trimmed = rest.trim();
    let inner = if trimmed.starts_with("$$") && trimmed.ends_with("$$") && trimmed.len() >= 4 {
        &trimmed[2..trimmed.len() - 2]
    } else if trimmed.starts_with("\\[") && trimmed.ends_with("\\]") && trimmed.len() >= 4 {
        &trimmed[2..trimmed.len() - 2]
    } else if trimmed.starts_with('$')
        && trimmed.ends_with('$')
        && trimmed.len() >= 3
        && !trimmed[1..trimmed.len() - 1].contains('$')
    {
        &trimmed[1..trimmed.len() - 1]
    } else {
        return None;
    };
    let latex = inner.trim();
    if latex.is_empty() || latex.contains('\n') {
        return None;
    }
    Some((latex.to_string(), number))
}

fn find_caption_marker(line: &str) -> Option<(usize, usize, CaptionLabel)> {
    let lower = line.to_ascii_lowercase();
    let bytes = line.as_bytes();
    let mut from = 0usize;
    while from < lower.len() {
        let mut best: Option<(usize, &str, CaptionKind)> = None;
        for (keyword, kind) in [
            ("figure", CaptionKind::Figure),
            ("fig.", CaptionKind::Figure),
            ("table", CaptionKind::Table),
        ] {
            if let Some(rel) = lower[from..].find(keyword) {
                let pos = from + rel;
                if best.is_none_or(|(current, _, _)| pos < current) {
                    best = Some((pos, keyword, kind));
                }
            }
        }
        let Some((pos, keyword, kind)) = best else {
            break;
        };
        let next_from = pos + 1;
        if pos > 0 && bytes[pos - 1].is_ascii_alphanumeric() {
            from = next_from;
            continue;
        }
        let mut index = pos + keyword.len();
        while index < bytes.len() && (bytes[index] == b' ' || bytes[index] == b'\t') {
            index += 1;
        }
        let digits_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == digits_start {
            from = next_from;
            continue;
        }
        while index < bytes.len() && bytes[index].is_ascii_alphabetic() {
            index += 1;
        }
        let number = line[digits_start..index].to_string();
        while index < bytes.len() && bytes[index] == b' ' {
            index += 1;
        }
        if index >= bytes.len() || (bytes[index] != b':' && bytes[index] != b'.') {
            from = next_from;
            continue;
        }
        let separator = bytes[index];
        let mut body_start = index + 1;
        while body_start < bytes.len() && bytes[body_start] == b' ' {
            body_start += 1;
        }
        let prefix = line[..pos].trim();
        if separator == b'.' && !prefix.is_empty() {
            from = next_from;
            continue;
        }
        return Some((pos, body_start, CaptionLabel { kind, number }));
    }
    None
}

pub fn render_markdown(document: &ReaderDocument) -> String {
    let mut out = String::new();
    out.push_str(&format!("# {}\n\n", document.paper.title.trim()));
    let mut meta: Vec<String> = Vec::new();
    if !document.paper.venue.trim().is_empty() {
        meta.push(document.paper.venue.clone());
    }
    if !document.paper.source_type.trim().is_empty() {
        meta.push(format!("来源：{}", document.paper.source_type));
    }
    if !document.paper.language.trim().is_empty() {
        meta.push(format!("语言：{}", document.paper.language));
    }
    out.push_str(&format!("> 对照读本{}\n\n", if meta.is_empty() { String::new() } else { format!(" · {}", meta.join(" · ")) }));
    if document.equations.len() >= 3 {
        out.push_str("## 公式索引\n\n");
        for equation in &document.equations {
            let number = equation
                .equation_number
                .as_deref()
                .map(|value| format!("公式 ({value}) "))
                .unwrap_or_default();
            out.push_str(&format!(
                "- **{}** {}(p.{}): `{}`\n",
                equation.id, number, equation.page, equation.latex
            ));
        }
        out.push('\n');
    }
    if !document.glossary.is_empty() {
        out.push_str("## 术语表\n\n| 术语 | 译名 | 说明 |\n| --- | --- | --- |\n");
        for term in &document.glossary {
            out.push_str(&format!(
                "| {} | {} | {} |\n",
                term.term.replace('|', "\\|"),
                term.translation.replace('|', "\\|"),
                term.note.replace('|', "\\|")
            ));
        }
        out.push('\n');
    }
    let figures: HashMap<&str, &ReaderFigure> =
        document.figures.iter().map(|figure| (figure.id.as_str(), figure)).collect();
    for block in &document.blocks {
        match block.kind.as_str() {
            "heading" => {
                out.push_str(&format!(
                    "<a id=\"{id}\"></a>\n## {original}\n\n**Source:** p.{page} {id}\n\n**Original:** {original}\n\n**中文:** {translation}\n\n",
                    id = block.id,
                    original = block.original_text.trim(),
                    page = block.page,
                    translation = block.translation.trim()
                ));
            }
            "paragraph" | "table" | "table_row" => {
                out.push_str(&format!(
                    "<a id=\"{id}\"></a>\n**Source:** p.{page} {id}\n\n**Original:** {original}\n\n**中文:** {translation}\n\n",
                    id = block.id,
                    original = block.original_text.trim(),
                    page = block.page,
                    translation = block.translation.trim()
                ));
            }
            "caption" => {
                let figure_id = block.refs.iter().find(|reference| reference.starts_with('F'));
                if let Some(figure) = figure_id.and_then(|id| figures.get(id.as_str())) {
                    let title = short_title(&block.translation, &block.original_text, &figure.alt_text);
                    out.push_str(&format!(
                        "<a id=\"{fid}\"></a>\n<a id=\"{cid}\"></a>\n### {alt} {title}\n\n**Placed near:** {hint}\n**Source:** p.{page} {cid}\n\n",
                        fid = figure.id,
                        cid = block.id,
                        alt = figure.alt_text,
                        hint = figure.placement_hint,
                        page = block.page
                    ));
                    match &figure.image_path {
                        Some(path) => {
                            out.push_str(&format!("![{}]({})\n\n", figure.alt_text, path));
                        }
                        None => {
                            out.push_str("*（未提取到图片，请参见 PDF 原页）*\n\n");
                        }
                    }
                    out.push_str(&format!(
                        "**Original caption:** {}\n\n**中文图注:** {}\n\n",
                        block.original_text.trim(),
                        block.translation.trim()
                    ));
                } else {
                    out.push_str(&format!(
                        "<a id=\"{id}\"></a>\n**Source:** p.{page} {id}\n\n**Original:** {original}\n\n**中文:** {translation}\n\n",
                        id = block.id,
                        original = block.original_text.trim(),
                        page = block.page,
                        translation = block.translation.trim()
                    ));
                }
            }
            "equation" => {
                let number = document
                    .equations
                    .iter()
                    .find(|equation| equation.id == block.id)
                    .and_then(|equation| equation.equation_number.as_deref());
                out.push_str(&format!(
                    "<a id=\"{id}\"></a>\n**Source:** p.{page} {id}\n\n$$\n{latex}\n$$\n\n",
                    id = block.id,
                    page = block.page,
                    latex = block.original_text.trim()
                ));
                if let Some(number) = number {
                    out.push_str(&format!("公式 ({number})\n\n"));
                }
            }
            _ => {
                out.push_str(&format!(
                    "<a id=\"{id}\"></a>\n**Source:** p.{page} {id}\n\n{original}\n\n",
                    id = block.id,
                    page = block.page,
                    original = block.original_text.trim()
                ));
            }
        }
    }
    if !document.pages.is_empty() {
        out.push_str("## 页码索引\n\n");
        for page in &document.pages {
            out.push_str(&format!("- p.{}：{}\n", page.page, page.block_ids.join("、")));
        }
        out.push('\n');
    }
    out
}

fn short_title(translation: &str, original: &str, fallback: &str) -> String {
    let source = if !translation.trim().is_empty() { translation.trim() } else { original.trim() };
    let mut title = String::new();
    for ch in source.chars() {
        if title.chars().count() >= 36 {
            title.push('…');
            break;
        }
        if ch == '\n' {
            break;
        }
        if ch == '.' && title.chars().count() > 12 {
            break;
        }
        title.push(ch);
    }
    let title = title.trim();
    if title.is_empty() {
        fallback.to_string()
    } else {
        title.to_string()
    }
}

/// Chinese translation notes that accompany the bundle.
pub fn translation_notes(
    document: &ReaderDocument,
    translatable: usize,
    translated: usize,
    model: &str,
    warnings: &[String],
    extra_notes: &[String],
) -> String {
    let draft = translated < translatable;
    let mut out = String::new();
    out.push_str("# 翻译说明\n\n");
    out.push_str(&format!("- 论文：{}\n", document.paper.title.trim()));
    out.push_str(&format!("- 文本来源：{}（{}）\n", document.paper.source_type, document.paper.source_path));
    if !model.trim().is_empty() {
        out.push_str(&format!("- 翻译模型：{model}\n"));
    }
    out.push_str(&format!(
        "- 范围：全文 {} 节，{} 个块（正文 / 图注 / 表格行 / 公式）。\n",
        document.pages.len(),
        document.blocks.len()
    ));
    out.push_str(&format!("- 已完成翻译：{translated}/{translatable} 个可译块。\n"));
    if draft {
        out.push_str(&format!(
            "- 状态：草稿（draft）。仍有 {} 个可译块没有译文，可点「重新生成」重试（已成功的块会命中缓存）。\n",
            translatable - translated
        ));
    } else {
        out.push_str("- 状态：完整。\n");
    }
    out.push_str("\n## 翻译与保留策略\n\n");
    out.push_str("- 逐块对照：保留英文原文，中文译文紧随其后；标题、段落、图注与表格行都参与翻译。\n");
    out.push_str("- 公式：保留原始 LaTeX，不做意译；行内公式保留在原文中。\n");
    out.push_str("- 图片：只提取 PDF 内嵌位图；矢量图不会自动渲染，相应图注仍保留并在下方列出。\n");
    out.push_str("- 术语：若已生成论文速览，其术语表会进入「术语表」小节；否则该节为空。\n");
    out.push_str("- 公式已知问题：若原文中的公式命令缺少反斜杠（例如 `Wtimes k`、`f_{theta}`），说明该论文的文本层在早期导入时被转义损坏；请以 PDF 原文为准，或重新导入论文。\n");
    if !warnings.is_empty() {
        out.push_str("\n## 未能纳入的图片\n\n");
        for warning in warnings {
            out.push_str(&format!("- {warning}\n"));
        }
    }
    if !extra_notes.is_empty() {
        out.push_str("\n## 其他说明\n\n");
        for note in extra_notes {
            out.push_str(&format!("- {note}\n"));
        }
    }
    out
}

pub fn save_bundle(dir: &Path, bundle: &ReaderBundle, assets: &[AssetFile]) -> Result<(), String> {
    let reader_dir = dir.join(READER_DIR);
    let assets_dir = reader_dir.join(ASSETS_DIR);
    if assets_dir.exists() {
        fs::remove_dir_all(&assets_dir).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(reader_dir.join(FIGURES_DIR)).map_err(|e| e.to_string())?;
    for asset in assets {
        let target = reader_dir.join(&asset.path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&target, &asset.bytes).map_err(|e| e.to_string())?;
    }
    let markdown = render_markdown(&bundle.document);
    fs::write(reader_dir.join(PAPER_MD), markdown).map_err(|e| e.to_string())?;
    let source_map = serde_json::to_string_pretty(&bundle.document).map_err(|e| e.to_string())?;
    fs::write(reader_dir.join(SOURCE_MAP), source_map).map_err(|e| e.to_string())?;
    fs::write(reader_dir.join(TRANSLATION_NOTES), &bundle.notes).map_err(|e| e.to_string())?;
    let bundle_json = serde_json::to_string_pretty(bundle).map_err(|e| e.to_string())?;
    fs::write(reader_dir.join(BUNDLE_FILE), bundle_json).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn load_bundle(dir: &Path) -> Result<Option<ReaderBundle>, String> {
    let reader_dir = dir.join(READER_DIR);
    let bundle_path = reader_dir.join(BUNDLE_FILE);
    if bundle_path.is_file() {
        let text = fs::read_to_string(&bundle_path).map_err(|e| e.to_string())?;
        let bundle = serde_json::from_str(&text).map_err(|e| format!("读本缓存损坏：{e}"))?;
        return Ok(Some(bundle));
    }
    let source_map_path = reader_dir.join(SOURCE_MAP);
    if !source_map_path.is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(&source_map_path).map_err(|e| e.to_string())?;
    let document: ReaderDocument = serde_json::from_str(&text).map_err(|e| format!("读本缓存损坏：{e}"))?;
    let notes = fs::read_to_string(reader_dir.join(TRANSLATION_NOTES)).unwrap_or_default();
    Ok(Some(ReaderBundle {
        document,
        notes,
        model: String::new(),
        generated_at: 0,
        draft: false,
    }))
}

/// Copies the reader contract files (paper.md, source_map.json,
/// translation_notes.md, assets/) into `destination`. Returns file count.
pub fn export_bundle(dir: &Path, destination: &Path) -> Result<usize, String> {
    let reader_dir = dir.join(READER_DIR);
    if !reader_dir.join(SOURCE_MAP).is_file() {
        return Err("还没有生成对照读本".to_string());
    }
    fs::create_dir_all(destination).map_err(|e| e.to_string())?;
    let mut count = 0usize;
    for name in [PAPER_MD, SOURCE_MAP, TRANSLATION_NOTES] {
        let source = reader_dir.join(name);
        if source.is_file() {
            fs::copy(&source, destination.join(name)).map_err(|e| e.to_string())?;
            count += 1;
        }
    }
    let source_assets = reader_dir.join(ASSETS_DIR);
    if source_assets.is_dir() {
        count += copy_dir(&source_assets, &destination.join(ASSETS_DIR))?;
    }
    Ok(count)
}

fn copy_dir(source: &Path, destination: &Path) -> Result<usize, String> {
    fs::create_dir_all(destination).map_err(|e| e.to_string())?;
    let mut count = 0usize;
    for entry in fs::read_dir(source).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let target = destination.join(entry.file_name());
        if path.is_dir() {
            count += copy_dir(&path, &target)?;
        } else {
            fs::copy(&path, &target).map_err(|e| e.to_string())?;
            count += 1;
        }
    }
    Ok(count)
}

/// An embedded raster image extracted from a PDF page.
pub struct ExtractedImage {
    pub page: i64,
    pub width: i64,
    pub height: i64,
    pub data: Vec<u8>,
    pub ext: String,
}

/// Extracts embedded raster images (JPEG and Flate-compressed RGB/Gray) from
/// the PDF, grouped by page. Vector art is not rendered and is skipped.
pub fn extract_images(pdf_path: &Path) -> Vec<ExtractedImage> {
    let mut out = Vec::new();
    let Ok(document) = lopdf::Document::load(pdf_path) else {
        return out;
    };
    let pages = document.get_pages();
    for (page_number, page_id) in pages {
        let Ok(images) = document.get_page_images(page_id) else {
            continue;
        };
        for image in images {
            if image.width < 48 || image.height < 48 {
                continue;
            }
            let filters = image.filters.clone().unwrap_or_default();
            let Some((data, ext)) = decode_image(&image, &filters, &document) else {
                continue;
            };
            out.push(ExtractedImage {
                page: page_number as i64,
                width: image.width,
                height: image.height,
                data,
                ext: ext.to_string(),
            });
        }
    }
    out
}

fn decode_image(
    image: &lopdf::xobject::PdfImage<'_>,
    filters: &[String],
    document: &lopdf::Document,
) -> Option<(Vec<u8>, &'static str)> {
    let has_dct = filters.iter().any(|filter| filter.eq_ignore_ascii_case("DCTDecode") || filter.eq_ignore_ascii_case("DCT"));
    if has_dct || image.content.starts_with(&[0xFF, 0xD8, 0xFF]) {
        if image.content.starts_with(&[0xFF, 0xD8]) {
            return Some((image.content.to_vec(), "jpg"));
        }
        return None;
    }
    if filters.iter().any(|filter| filter.eq_ignore_ascii_case("JPXDecode")) {
        return None;
    }
    let flate = filters
        .iter()
        .any(|filter| filter.eq_ignore_ascii_case("FlateDecode") || filter.eq_ignore_ascii_case("Fl"));
    let unsupported = filters
        .iter()
        .any(|filter| !filter.eq_ignore_ascii_case("FlateDecode") && !filter.eq_ignore_ascii_case("Fl"));
    if unsupported || image.bits_per_component.unwrap_or(8) != 8 {
        return None;
    }
    let components = image_components(image, document)?;
    let raw = if flate {
        let mut decoder = flate2::read::ZlibDecoder::new(image.content);
        let mut buffer = Vec::new();
        decoder.read_to_end(&mut buffer).ok()?;
        buffer
    } else {
        image.content.to_vec()
    };
    let png = png_from_raw(image.width, image.height, components, &raw)?;
    Some((png, "png"))
}

fn image_components(image: &lopdf::xobject::PdfImage<'_>, document: &lopdf::Document) -> Option<u8> {
    let color_space = image.origin_dict.get(b"ColorSpace").ok()?;
    match color_space {
        lopdf::Object::Name(name) => match name.as_slice() {
            b"DeviceRGB" | b"CalRGB" => Some(3),
            b"DeviceGray" | b"CalGray" => Some(1),
            _ => None,
        },
        lopdf::Object::Array(array) => {
            let first = array.first()?.as_name().ok()?;
            match first {
                b"DeviceRGB" | b"CalRGB" => Some(3),
                b"DeviceGray" | b"CalGray" => Some(1),
                b"ICCBased" => {
                    let id = array.get(1)?.as_reference().ok()?;
                    let dictionary = document.get_dictionary(id).ok()?;
                    let value = dictionary.get(b"N").ok()?.as_i64().ok()?;
                    u8::try_from(value).ok()
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn png_from_raw(width: i64, height: i64, components: u8, raw: &[u8]) -> Option<Vec<u8>> {
    let width = u32::try_from(width).ok()?;
    let height = u32::try_from(height).ok()?;
    if width == 0 || height == 0 || width > 20_000 || height > 20_000 {
        return None;
    }
    let need = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(components as usize)?;
    if need == 0 || raw.len() < need {
        return None;
    }
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(match components {
            1 => png::ColorType::Grayscale,
            3 => png::ColorType::Rgb,
            _ => return None,
        });
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&raw[..need]).ok()?;
        writer.finish().ok()?;
    }
    Some(out)
}

/// Directory holding the reader output for a paper data dir.
pub fn reader_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(READER_DIR)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paper::PaperMeta;

    fn meta() -> PaperMeta {
        PaperMeta {
            title: "Demo Paper".to_string(),
            venue: "NeurIPS".to_string(),
            has_html: true,
            ..Default::default()
        }
    }

    #[test]
    fn math_alttext_keeps_latex_backslashes() {
        let text = crate::paper::html_to_text(
            r#"<p>Let <math alttext="\frac{a}{b}">x</math> be fixed.</p>"#,
        );
        assert!(text.contains(r"$\frac{a}{b}$"), "{text}");
    }

    #[test]
    fn caption_marker_ignores_reference_sentences() {
        assert!(find_caption_marker("As shown in Fig. 1, it works.").is_none());
        assert!(find_caption_marker("Figure 4 compares the results with Llama 1.").is_none());
        assert!(find_caption_marker("In Table 3, we observe the gains.").is_none());
        let (start, _, label) = find_caption_marker("2 Architectural details Figure 1: Sliding window.").unwrap();
        assert_eq!(start, "2 Architectural details ".len());
        assert_eq!(label.kind, CaptionKind::Figure);
        assert_eq!(label.number, "1");
        let (_, _, label) = find_caption_marker("Table 5:").unwrap();
        assert_eq!(label.kind, CaptionKind::Table);
    }

    #[test]
    fn standalone_equations_keep_their_number() {
        let (latex, number) = parse_standalone_equation(r"$$\frac{a}{b}$$ (2.1)").unwrap();
        assert_eq!(latex, r"\frac{a}{b}");
        assert_eq!(number.as_deref(), Some("2.1"));
        assert!(parse_standalone_equation("$8192$ vocab_size $32000$ Table 1: Model architecture.").is_none());
        let (latex, number) = parse_standalone_equation("$x = 1$").unwrap();
        assert_eq!(latex, "x = 1");
        assert_eq!(number, None);
    }

    #[test]
    fn builds_blocks_figures_and_equations_from_sections() {
        let sections = vec![
            SectionText {
                number: "1".to_string(),
                title: "Introduction".to_string(),
                text: "1 Introduction We introduce $x$.\nFigure 1: Overview of the method.\nAs shown in Fig. 1, it works.".to_string(),
                page: 1,
            },
            SectionText {
                number: "2".to_string(),
                title: "Method".to_string(),
                text: "2 Method\nFigure 3:\nPre-fill and chunking.\nTable 1: Results.\n$\\frac{a}{b}$ (1)".to_string(),
                page: 2,
            },
            SectionText {
                number: "2.1".to_string(),
                title: "Repeated".to_string(),
                text: "2.1 Repeated\nWe introduce $x$.\nFigure 1: Overview of the method.".to_string(),
                page: 2,
            },
        ];
        let built = build_document(&meta(), &sections, &[], &[], "paper.pdf", Vec::new());
        let document = built.document;
        let kinds: Vec<&str> = document.blocks.iter().map(|block| block.kind.as_str()).collect();
        assert_eq!(kinds[0], "heading");
        assert_eq!(document.blocks[0].id, "S001");
        assert_eq!(document.blocks[0].original_text, "1 Introduction");
        // Caption 1 keeps its first line; the duplicate caption from the
        // overlapping subsection is merged by label instead of repeated.
        let figure_captions: Vec<&ReaderBlock> = document
            .blocks
            .iter()
            .filter(|block| block.kind == "caption" && block.original_text.starts_with("Figure 1"))
            .collect();
        assert_eq!(figure_captions.len(), 1);
        assert_eq!(document.figures.len(), 2);
        assert_eq!(document.figures[0].caption_id, figure_captions[0].id);
        assert_eq!(document.figures[0].alt_text, "Fig. 1");
        assert_eq!(document.equations.len(), 1);
        assert_eq!(document.equations[0].latex, r"\frac{a}{b}");
        assert_eq!(document.equations[0].equation_number.as_deref(), Some("1"));
        let continuation = document
            .blocks
            .iter()
            .find(|block| block.original_text.starts_with("Figure 3"))
            .unwrap();
        assert!(continuation.original_text.contains("Pre-fill and chunking"));
        let table = document
            .blocks
            .iter()
            .find(|block| block.original_text.starts_with("Table 1"))
            .unwrap();
        assert_eq!(table.kind, "caption");
        assert!(document.pages.iter().any(|page| page.page == 1));
        // The repeated sentence from the overlapping subsection is deduplicated.
        assert_eq!(
            document.blocks.iter().filter(|block| block.original_text.contains("We introduce")).count(),
            1
        );
        assert_eq!(built.warnings.len(), 2);
        assert!(built.warnings[0].contains("F001"));
    }

    #[test]
    fn markdown_and_source_map_follow_the_contract() {
        let sections = vec![SectionText {
            number: "1".to_string(),
            title: "Introduction".to_string(),
            text: "1 Introduction Body text.\nFigure 1: A caption.".to_string(),
            page: 1,
        }];
        let images = vec![ExtractedImage {
            page: 1,
            width: 2,
            height: 2,
            data: png_from_raw(2, 2, 3, &[255u8; 12]).unwrap(),
            ext: "png".to_string(),
        }];
        let mut built = build_document(&meta(), &sections, &images, &[], "paper.pdf", Vec::new());
        assert_eq!(built.document.figures[0].image_path.as_deref(), Some("assets/figures/F001.png"));
        assert_eq!(built.assets.len(), 1);
        built
            .document
            .blocks
            .iter_mut()
            .find(|block| block.kind == "caption")
            .unwrap()
            .translation = "图注译文".to_string();
        let markdown = render_markdown(&built.document);
        assert!(markdown.contains("<a id=\"S002\"></a>"), "{markdown}");
        assert!(markdown.contains("**Original caption:** Figure 1: A caption."), "{markdown}");
        assert!(markdown.contains("**中文图注:** 图注译文"), "{markdown}");
        assert!(markdown.contains("![Fig. 1](assets/figures/F001.png)"), "{markdown}");
        assert!(markdown.contains("## 页码索引"), "{markdown}");
        let map = serde_json::to_value(&built.document).unwrap();
        assert_eq!(map["blocks"][0]["type"], "heading");
        assert_eq!(map["blocks"][0]["original_text"], "1 Introduction");
        assert_eq!(map["figures"][0]["caption_id"], "C001");
        assert_eq!(map["pages"][0]["page"], 1);
    }

    #[test]
    fn notes_report_draft_and_missing_images() {
        let sections = vec![SectionText {
            number: "1".to_string(),
            title: "Intro".to_string(),
            text: "Body.".to_string(),
            page: 1,
        }];
        let built = build_document(&meta(), &sections, &[], &[], "paper.pdf", Vec::new());
        let notes = translation_notes(
            &built.document,
            1,
            0,
            "glm-test",
            &["F001 没有可用位图".to_string()],
            &[],
        );
        assert!(notes.contains("草稿（draft）"), "{notes}");
        assert!(notes.contains("F001 没有可用位图"), "{notes}");
        assert!(notes.contains("glm-test"), "{notes}");
    }

    #[test]
    fn png_from_raw_validates_dimensions_and_signature() {
        let bytes = png_from_raw(2, 2, 3, &[255u8; 12]).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        assert!(png_from_raw(2, 2, 3, &[0u8; 3]).is_none());
        assert!(png_from_raw(0, 2, 3, &[0u8; 3]).is_none());
    }

    #[test]
    fn page_refinement_finds_a_normalized_needle() {
        let sections = vec![SectionText {
            number: "1".to_string(),
            title: "Introduction".to_string(),
            text: "1 Introduction We study the behavior of sliding window attention across layers.".to_string(),
            page: 1,
        }];
        let pages = vec![
            "page one has other words".to_string(),
            "1 Introduction We study the behavior of sliding window attention across layers.".to_string(),
        ];
        let built = build_document(&meta(), &sections, &[], &pages, "paper.pdf", Vec::new());
        let paragraph = built.document.blocks.iter().find(|block| block.kind == "paragraph").unwrap();
        assert_eq!(paragraph.page, 2);
    }
}
