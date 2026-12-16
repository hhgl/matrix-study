//! Paper reading card: a 16-section structured deep-reading note generated from
//! the paper's own text. It follows the shape of the `nature-paper-card` skill's
//! fixed schema, but the app produces it directly and never runs that skill's
//! Python scripts — the source boundary is therefore "structure-grounded": the
//! model may cite section numbers, never page numbers it has not seen.

use serde::{Deserialize, Serialize};

use crate::paper::{PaperMeta, SectionText};

/// The 16 fixed sections of a reading card (number, Chinese heading).
pub const SECTIONS: [(&str, &str); 16] = [
    ("01", "基本信息"),
    ("02", "一句话总结"),
    ("03", "研究问题"),
    ("04", "研究背景与发展脉络"),
    ("05", "论文指出的核心痛点"),
    ("06", "核心思想"),
    ("07", "方法总览"),
    ("08", "核心模块拆解"),
    ("09", "关键公式与符号"),
    ("10", "实验设计与证据链"),
    ("11", "结论的正确解读"),
    ("12", "作者明确承认的局限"),
    ("13", "批判性分析"),
    ("14", "学到的知识"),
    ("15", "与已有知识的联系"),
    ("16", "研究设想"),
];

/// Body-text budget for the card prompt (the card needs more than the overview).
const CARD_BODY_CHARS: usize = 12_000;
const CARD_SECTION_CHARS: usize = 3_500;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperCard {
    /// The complete Markdown card, starting at the "01" heading.
    #[serde(default)]
    pub markdown: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub created_at: i64,
}

pub const CARD_SYSTEM: &str = concat!(
    "你是资深研究者，负责把一篇论文整理成结构化研读卡片。只依据给定的标题、摘要与正文片段，",
    "不得编造数值、实验条件、作者未声称的结论、未给出的图表或外部文献。",
    "证据定位只允许写章节号（如「§3.2」），不要写页码；来源未提供的细节写「原文未说明」，",
    "不适用于本论文的章节写「不适用」。用中文输出，公式保留 LaTeX。",
    "只输出 Markdown 正文：从「## 01 基本信息」开始，按 01–16 编号顺序输出全部 16 节，",
    "每节标题用二级标题（## 编号 标题），不要外层代码块，不要额外前言。"
);

/// Prompt for the 16-section card: metadata + outline + a larger body slice.
pub fn card_prompt(meta: &PaperMeta, sections: &[SectionText]) -> String {
    let mut out = String::new();
    out.push_str(&format!("标题：{}\n", meta.title));
    if !meta.authors.is_empty() {
        out.push_str(&format!("作者：{}\n", meta.authors.join("; ")));
    }
    if let Some(year) = meta.year {
        out.push_str(&format!("年份：{year}\n"));
    }
    if !meta.venue.is_empty() {
        out.push_str(&format!("Venue：{}\n", meta.venue));
    }
    out.push_str(&format!("摘要：{}\n\n", meta.abstract_.trim()));
    out.push_str("章节结构：\n");
    for section in sections.iter().take(40) {
        out.push_str(&format!("- {} {}\n", section.number, section.title));
    }
    out.push_str("\n正文片段（只读到这些，其余未提供的写「原文未说明」）：\n");
    let mut budget = CARD_BODY_CHARS;
    let mut included = 0usize;
    for section in sections {
        if budget == 0 {
            break;
        }
        let text = section.text.trim();
        if text.is_empty() {
            continue;
        }
        let take: String = text.chars().take(budget.min(CARD_SECTION_CHARS)).collect();
        budget = budget.saturating_sub(take.chars().count());
        included += 1;
        out.push_str(&format!("### §{} {}\n{}\n\n", section.number, section.title, take));
    }
    out.push_str(&format!(
        "以上片段覆盖了 {} 个章节（正文合计上限 {CARD_BODY_CHARS} 字）。\n\n",
        included
    ));
    out.push_str("请按以下 16 节输出研读卡片（标题必须完全一致，按顺序）：\n");
    for (number, title) in SECTIONS {
        out.push_str(&format!("## {number} {title}\n"));
    }
    out.push_str(
        "\n写作要求：\n\
         1. 每一节都用「## 编号 标题」开头；内容用短段落、列表或表格。\n\
         2. 证据链（10）、公式（09）、模块（08）必须标注出处章节号，如 §3.2，不要写页码；没看到的写「原文未说明」。\n\
         3. 区分原文结论与你的分析：属于推断的句子前标 [分析]。\n\
         4. 12 节只写作者自己承认的局限；13 节写你的批判性评价与可能的替代设计。\n\
         5. 16 节给出 1–3 个可检验的研究设想，并说明所需证据或对照。\n\
         6. 不要输出 JSON，不要输出代码块，不要复述整篇论文。\n"
    );
    out
}

fn strip_code_fence(raw: &str) -> String {
    let trimmed = raw.trim();
    if !trimmed.starts_with("```") {
        return trimmed.to_string();
    }
    let inner = trimmed
        .split_once('\n')
        .map(|(_, rest)| rest)
        .unwrap_or(trimmed);
    inner
        .rsplit_once("```")
        .map(|(body, _)| body)
        .unwrap_or(inner)
        .trim()
        .to_string()
}

/// Parses the card Markdown and checks that all 16 numbered headings appear
/// in order. Tolerates stray prose before the first heading and fences.
pub fn parse_card(raw: &str) -> Result<String, String> {
    let text = strip_code_fence(raw);
    let start = text
        .lines()
        .position(|line| heading_number(line) == Some(1))
        .ok_or_else(|| "模型没有按 16 节结构输出研读卡片（缺少「01 基本信息」标题）".to_string())?;
    let body = text.lines().skip(start).collect::<Vec<_>>().join("\n");
    let mut expected = 1usize;
    let mut missing: Vec<String> = Vec::new();
    for line in body.lines() {
        if let Some(number) = heading_number(line) {
            if number == expected && number <= 16 {
                expected += 1;
            }
        }
    }
    if expected <= 16 {
        for (number, title) in SECTIONS.iter().skip(expected - 1) {
            missing.push(format!("{number} {title}"));
        }
        return Err(format!(
            "研读卡片缺少或错序的章节：{}",
            missing.join("、")
        ));
    }
    let body = body.trim();
    if body.chars().count() < 300 {
        return Err("研读卡片内容过短，无法作为完整研读卡片".to_string());
    }
    Ok(body.to_string())
}

/// Returns the section number of a Markdown heading line (`## 07 方法总览`).
fn heading_number(line: &str) -> Option<usize> {
    let trimmed = line.trim_start();
    if !trimmed.starts_with('#') {
        return None;
    }
    let rest = trimmed.trim_start_matches('#').trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() || digits.len() > 2 {
        return None;
    }
    let after = &rest[digits.len()..];
    if after.is_empty() {
        return None;
    }
    let next = after.chars().next().unwrap();
    if !(next == ' ' || next == '\t' || next == '.' || next == '、' || next == ':') {
        return None;
    }
    let number: usize = digits.parse().ok()?;
    (1..=SECTIONS.len()).contains(&number).then_some(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta() -> PaperMeta {
        PaperMeta {
            title: "Mistral 7B".into(),
            authors: vec!["Albert Q. Jiang".into()],
            abstract_: "We introduce Mistral 7B.".into(),
            year: Some(2023),
            ..PaperMeta::default()
        }
    }

    fn sections() -> Vec<SectionText> {
        vec![SectionText {
            number: "2".into(),
            title: "Architecture".into(),
            text: "Sliding window attention.".into(),
            page: 2,
        }]
    }

    fn full_card() -> String {
        let mut out = String::new();
        for (number, title) in SECTIONS {
            out.push_str(&format!("## {number} {title}\n\n"));
            out.push_str(&"本节的正文依据论文原文陈述，未提供的细节写作原文未说明。".repeat(2));
            out.push_str("\n\n");
        }
        out
    }

    #[test]
    fn prompt_lists_all_sixteen_sections_and_uses_section_citations() {
        let prompt = card_prompt(&meta(), &sections());
        for (number, title) in SECTIONS {
            assert!(prompt.contains(&format!("## {number} {title}")), "{number} {title}");
        }
        assert!(prompt.contains("§2 Architecture"));
        assert!(prompt.contains("不要写页码"));
    }

    #[test]
    fn parses_a_full_card_and_drops_prose_before_it() {
        let raw = format!("好的，以下是研读卡片：\n\n{}", full_card());
        let card = parse_card(&raw).unwrap();
        assert!(card.starts_with("## 01 基本信息"));
        assert!(card.contains("## 16 研究设想"));
    }

    #[test]
    fn accepts_a_fenced_card_and_heading_variants() {
        let raw = format!("```markdown\n{}\n```", full_card());
        assert!(parse_card(&raw).is_ok());
        let raw = full_card().replace("## 07 方法总览", "### 7. 方法总览");
        assert!(parse_card(&raw).is_ok());
    }

    #[test]
    fn rejects_a_card_with_missing_or_out_of_order_sections() {
        let raw = full_card().replace("## 09 关键公式与符号", "");
        let error = parse_card(&raw).unwrap_err();
        assert!(error.contains("09"), "{error}");
        let raw = full_card().replace("## 03 研究问题", "## 04 研究问题");
        let error = parse_card(&raw).unwrap_err();
        assert!(error.contains("03"), "{error}");
        assert!(parse_card("这里没有标题").is_err());
    }
}
