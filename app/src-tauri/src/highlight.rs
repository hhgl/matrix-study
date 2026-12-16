//! 论文/教材里的高亮与笔记。
//!
//! A highlight is a selected passage plus a normalized rectangle on the page, so
//! it can be re-drawn at any zoom level. Notes are edited in place; the model is
//! deliberately small — this is a reading aid, not an annotation system.

use serde::{Deserialize, Serialize};

pub const MAX_TEXT_CHARS: usize = 4000;
pub const MAX_NOTE_CHARS: usize = 2000;
/// The colours the selection popover offers, in its order (warm to cool; the
/// default stays yellow).
pub const COLORS: [&str; 7] = [
    "red",
    "orange",
    "yellow",
    "green",
    "blue",
    "purple",
    "pink",
];

/// Normalized rectangle: 0.0–1.0 relative to the page box.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Highlight {
    pub id: String,
    pub course_id: String,
    pub pdf_page: i64,
    #[serde(default)]
    pub section: Option<String>,
    pub text: String,
    #[serde(default)]
    pub note: String,
    /// Machine annotation saved together with the highlight (translation + explanation).
    #[serde(default)]
    pub translation: String,
    #[serde(default)]
    pub explanation: String,
    /// The question the reader had about this passage.
    #[serde(default)]
    pub question: String,
    /// The AI's answer to that question, filed on the passage so the card shows
    /// both without the chat.
    #[serde(default)]
    pub answer: String,
    /// 精读：the sentence taken apart plus how to write like it (papers only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_reading: Option<crate::annotation::CloseReading>,
    pub color: String,
    pub rect: HighlightRect,
    pub created_at: i64,
}

fn clamp01(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Validate and normalize a new highlight. Unknown colors fall back to yellow and
/// rectangles are clamped into the page, so bad input can never make the frontend
/// draw outside the page.
pub fn new_highlight(
    course_id: &str,
    pdf_page: i64,
    section: Option<String>,
    text: &str,
    rect: HighlightRect,
    color: &str,
    created_at: i64,
) -> Result<Highlight, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("高亮内容为空".to_string());
    }
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err(format!("高亮内容过长（上限 {MAX_TEXT_CHARS} 字）"));
    }
    if pdf_page < 1 {
        return Err("页码必须从 1 开始".to_string());
    }
    if course_id.trim().is_empty() {
        return Err("缺少课程".to_string());
    }
    let x = clamp01(rect.x);
    let y = clamp01(rect.y);
    let width = clamp01(rect.width).min(1.0 - x);
    let height = clamp01(rect.height).min(1.0 - y);
    if width <= 0.0 || height <= 0.0 {
        return Err("高亮区域为空".to_string());
    }
    let color = normalize_color(color);
    Ok(Highlight {
        close_reading: None,
        id: format!("h-{created_at}"),
        course_id: course_id.to_string(),
        pdf_page,
        section,
        text: text.to_string(),
        note: String::new(),
        translation: String::new(),
        explanation: String::new(),
        question: String::new(),
        answer: String::new(),
        color: color.to_string(),
        rect: HighlightRect {
            x,
            y,
            width,
            height,
        },
        created_at,
    })
}

pub fn normalize_color(color: &str) -> &str {
    if COLORS.contains(&color) {
        color
    } else {
        "yellow"
    }
}

/// Recolour an annotation: the reader picks the colour before or after filing.
pub fn set_color(highlight: &mut Highlight, color: &str) {
    highlight.color = normalize_color(color).to_string();
}

/// Notes are editable after the fact; keep them bounded.
pub fn set_note(highlight: &mut Highlight, note: &str) -> Result<(), String> {
    let note = note.trim();
    if note.chars().count() > MAX_NOTE_CHARS {
        return Err(format!("笔记过长（上限 {MAX_NOTE_CHARS} 字）"));
    }
    highlight.note = note.to_string();
    Ok(())
}

/// Attach the generated annotation so it is submitted together with the highlight.
pub fn set_annotation(highlight: &mut Highlight, translation: &str, explanation: &str) {
    highlight.translation = translation.trim().to_string();
    highlight.explanation = explanation.trim().to_string();
}

/// 精读 saved with the highlight so the notes panel and the Markdown export
/// can show it without asking the model again.
pub fn set_close_reading(highlight: &mut Highlight, reading: &crate::annotation::CloseReading) {
    highlight.close_reading = Some(reading.clone());
}

/// The reader's own question about the passage (optional, saved with the rest).
pub fn set_question(highlight: &mut Highlight, question: &str) -> Result<(), String> {
    let question = question.trim();
    if question.chars().count() > MAX_NOTE_CHARS {
        return Err(format!("疑问过长（上限 {MAX_NOTE_CHARS} 字）"));
    }
    highlight.question = question.to_string();
    Ok(())
}

/// The longest answer kept on a passage; a longer one is refused whole.
pub const MAX_ANSWER_CHARS: usize = 20_000;

/// The reader's question and the AI's answer to it, filed on the passage.
pub fn set_answer(highlight: &mut Highlight, question: &str, answer: &str) -> Result<(), String> {
    let (question, answer) = checked_answer(question, answer)?;
    if !question.is_empty() {
        highlight.question = question;
    }
    highlight.answer = answer;
    Ok(())
}

/// A (question, answer) pair as it may be stored: trimmed and within bounds.
/// The question may be empty (the one already filed is kept then).
pub fn checked_answer(question: &str, answer: &str) -> Result<(String, String), String> {
    let question = question.trim();
    if question.chars().count() > MAX_NOTE_CHARS {
        return Err(format!("疑问过长（上限 {MAX_NOTE_CHARS} 字）"));
    }
    let answer = answer.trim();
    if answer.chars().count() > MAX_ANSWER_CHARS {
        return Err(format!("回答过长（上限 {MAX_ANSWER_CHARS} 字）"));
    }
    Ok((question.to_string(), answer.to_string()))
}

/// Markdown export of a paper's highlights, grouped by page.
pub fn to_markdown(title: &str, highlights: &[Highlight]) -> String {
    let mut out = String::new();
    out.push_str(&format!("# {title} · 高亮与笔记\n\n"));
    if highlights.is_empty() {
        out.push_str("（还没有高亮）\n");
        return out;
    }
    let mut pages: Vec<i64> = highlights.iter().map(|h| h.pdf_page).collect();
    pages.sort_unstable();
    pages.dedup();
    for page in pages {
        out.push_str(&format!("## 第 {page} 页\n\n"));
        for h in highlights.iter().filter(|h| h.pdf_page == page) {
            out.push_str(&format!("> {}\n\n", h.text.replace('\n', " ")));
            if let Some(section) = &h.section {
                out.push_str(&format!("- 位置：§{section} · p.{page}\n"));
            }
            if !h.question.is_empty() {
                out.push_str(&format!("- 疑问：{}\n", h.question.replace('\n', " ")));
            }
            if !h.answer.is_empty() {
                out.push_str(&format!("- AI 回答：{}\n", h.answer.replace('\n', " ")));
            }
            if !h.translation.is_empty() {
                out.push_str(&format!("- 译文：{}\n", h.translation.replace('\n', " ")));
            }
            if !h.explanation.is_empty() {
                out.push_str(&format!("- 解释：{}\n", h.explanation.replace('\n', " ")));
            }
            if !h.note.is_empty() {
                out.push_str(&format!("- 笔记：{}\n", h.note.replace('\n', " ")));
            }
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passage(color: &str) -> Highlight {
        new_highlight(
            "paper-a",
            1,
            None,
            "We propose X.",
            HighlightRect { x: 0.0, y: 0.0, width: 0.5, height: 0.02 },
            color,
            1,
        )
        .unwrap()
    }

    #[test]
    fn an_answer_is_filed_with_its_question_and_bounded() {
        let mut h = passage("yellow");
        assert_eq!(h.answer, "");
        set_answer(&mut h, "为什么？", " 因为 X。 ").unwrap();
        assert_eq!(h.question, "为什么？");
        assert_eq!(h.answer, "因为 X。");
        // A highlight saved before answers existed still loads.
        let mut json = serde_json::to_value(&h).unwrap();
        json.as_object_mut().unwrap().remove("answer");
        let old: Highlight = serde_json::from_value(json).unwrap();
        assert_eq!(old.answer, "");
        // Too long an answer is refused whole, never cut.
        let long = "a".repeat(MAX_ANSWER_CHARS + 1);
        assert!(set_answer(&mut h, "q", &long).is_err());
        assert_eq!(h.answer, "因为 X。", "the refused call changed nothing");
    }

    #[test]
    fn markdown_export_shows_the_answer_under_its_question() {
        let mut h = passage("blue");
        set_answer(&mut h, "为何", "因为 X。").unwrap();
        let md = to_markdown("t", &[h]);
        assert!(md.contains("- 疑问：为何\n- AI 回答：因为 X。\n"), "{md}");
    }

    #[test]
    fn recolouring_accepts_the_known_colours_only() {
        let mut h = passage("yellow");
        set_color(&mut h, "blue");
        assert_eq!(h.color, "blue");
        set_color(&mut h, "neon");
        assert_eq!(h.color, "yellow", "an unknown colour falls back like a new highlight");
    }

    fn rect(x: f64, y: f64, width: f64, height: f64) -> HighlightRect {
        HighlightRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn keeps_the_selected_text_and_normalizes_the_rectangle() {
        let h = new_highlight(
            "demo",
            3,
            Some("2.1".into()),
            "  Sliding Window Attention  ",
            rect(-0.2, 0.5, 0.4, 0.3),
            "green",
            42,
        )
        .unwrap();
        assert_eq!(h.text, "Sliding Window Attention");
        assert_eq!(h.section.as_deref(), Some("2.1"));
        assert_eq!(h.id, "h-42");
        assert_eq!(h.color, "green");
        assert_eq!(h.rect.x, 0.0);
        assert!((h.rect.width - 0.4).abs() < 1e-9);
    }

    #[test]
    fn clamps_a_rectangle_that_would_overflow_the_page() {
        let h = new_highlight(
            "demo",
            1,
            None,
            "text",
            rect(0.8, 0.9, 0.5, 0.5),
            "yellow",
            1,
        )
        .unwrap();
        assert!((h.rect.width - 0.2).abs() < 1e-9);
        assert!((h.rect.height - 0.1).abs() < 1e-9);
    }

    #[test]
    fn accepts_every_colour_the_selection_popover_offers() {
        for color in COLORS {
            let h = new_highlight("demo", 1, None, "x", rect(0.1, 0.1, 0.2, 0.1), color, 1)
                .unwrap();
            assert_eq!(h.color, color);
        }
        assert_eq!(COLORS.len(), 7);
    }

    #[test]
    fn falls_back_to_yellow_for_unknown_colors() {
        let h = new_highlight("demo", 1, None, "x", rect(0.1, 0.1, 0.2, 0.1), "nope", 1)
            .unwrap();
        assert_eq!(h.color, "yellow");
    }

    #[test]
    fn rejects_empty_text_and_bad_pages() {
        assert!(new_highlight("demo", 1, None, "   ", rect(0.1, 0.1, 0.2, 0.2), "yellow", 1)
            .is_err());
        assert!(new_highlight("demo", 0, None, "x", rect(0.1, 0.1, 0.2, 0.2), "yellow", 1)
            .is_err());
        assert!(new_highlight("", 1, None, "x", rect(0.1, 0.1, 0.2, 0.2), "yellow", 1).is_err());
    }

    #[test]
    fn notes_are_bounded() {
        let mut h =
            new_highlight("demo", 1, None, "x", rect(0.1, 0.1, 0.2, 0.2), "yellow", 1).unwrap();
        set_note(&mut h, "  为什么这里要用 SWA？  ").unwrap();
        assert_eq!(h.note, "为什么这里要用 SWA？");
        assert!(set_note(&mut h, &"字".repeat(MAX_NOTE_CHARS + 1)).is_err());
    }

    #[test]
    fn markdown_keeps_the_generated_annotation_and_the_note() {
        let mut h = new_highlight(
            "demo",
            2,
            Some("1.2".to_string()),
            "sliding window attention",
            rect(0.1, 0.2, 0.3, 0.02),
            "yellow",
            7,
        )
        .unwrap();
        set_annotation(&mut h, "滑动窗口注意力", "限制注意力范围以节省缓存。");
        set_note(&mut h, "我的理解：用窗口换显存").unwrap();
        let md = to_markdown("论文", &[h]);
        assert!(md.contains("- 译文：滑动窗口注意力"));
        assert!(md.contains("- 解释：限制注意力范围以节省缓存。"));
        assert!(md.contains("- 笔记：我的理解：用窗口换显存"));
    }

    #[test]
    fn exports_markdown_grouped_by_page() {
        let mut a =
            new_highlight("demo", 2, Some("1.1".into()), "first", rect(0.1, 0.1, 0.2, 0.2), "yellow", 1)
                .unwrap();
        set_note(&mut a, "重点").unwrap();
        let b = new_highlight("demo", 1, None, "second", rect(0.2, 0.2, 0.2, 0.2), "blue", 2)
            .unwrap();
        let md = to_markdown("Mistral 7B", &[a, b]);
        assert!(md.starts_with("# Mistral 7B · 高亮与笔记"));
        let first = md.find("## 第 1 页").unwrap();
        let second = md.find("## 第 2 页").unwrap();
        assert!(first < second);
        assert!(md.contains("- 笔记：重点"));
        assert!(md.contains("- 位置：§1.1 · p.2"));
    }
}
