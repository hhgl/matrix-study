//! 划词标注：把一段被选中的文字变成「译文 + 解释」，用于 PDF 右侧页边批注。
//!
//! 只做协议层（prompt / JSON 解析 / 数据结构），网络与缓存留在 `service`。

use serde::{Deserialize, Serialize};

/// One annotation shown in the margin next to the selection.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TextAnnotation {
    #[serde(default)]
    pub translation: String,
    #[serde(default)]
    pub explanation: String,
}

pub const MAX_CHARS: usize = 2000;

pub const ANNOTATE_SYSTEM: &str = "你是学术阅读助手。用户会给出一段论文或教材中的原文，\
请同时给出中文译文和一个简短解释。译文要求：准确、通畅，术语首次出现时在括号里保留英文原词，\
公式与符号原样保留。解释要求：用 2-3 句话说清这段话在文中的意思、作用或上下文（必要时点出\
关键概念），不要复述译文，不要评价。只输出一个 JSON 对象，形如 \
{\"translation\":\"…\",\"explanation\":\"…\"}，不要加代码块或任何其他文字。";

pub fn annotate_prompt(text: &str) -> String {
    format!("请标注下面这段原文：\n\n{text}")
}

/// Lenient parse: models sometimes wrap the JSON in prose or code fences.
pub fn parse_annotation(raw: &str) -> Result<TextAnnotation, String> {
    let start = raw.find('{').ok_or_else(|| "回答里没有 JSON 对象".to_string())?;
    let end = raw.rfind('}').ok_or_else(|| "回答里的 JSON 不完整".to_string())?;
    if end <= start {
        return Err("回答里的 JSON 不完整".to_string());
    }
    let slice = &raw[start..=end];
    let mut parsed: TextAnnotation =
        serde_json::from_str(slice).map_err(|err| format!("标注 JSON 解析失败：{err}"))?;
    parsed.translation = parsed.translation.trim().to_string();
    parsed.explanation = parsed.explanation.trim().to_string();
    if parsed.translation.is_empty() && parsed.explanation.is_empty() {
        return Err("标注内容为空".to_string());
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_plain_json_reply() {
        let got = parse_annotation(
            r#"{"translation":"滑动窗口注意力","explanation":"一种降低 KV 缓存占用的注意力变体。"}"#,
        )
        .unwrap();
        assert_eq!(got.translation, "滑动窗口注意力");
        assert!(got.explanation.contains("KV"));
    }

    #[test]
    fn tolerates_code_fences_and_prose() {
        let raw = "好的：\n```json\n{\"translation\":\"矩阵\",\"explanation\":\"线性映射的表示。\"}\n```";
        let got = parse_annotation(raw).unwrap();
        assert_eq!(got.translation, "矩阵");
    }

    #[test]
    fn rejects_a_reply_without_json() {
        assert!(parse_annotation("抱歉，我无法完成。").is_err());
    }

    #[test]
    fn rejects_an_empty_annotation() {
        assert!(parse_annotation(r#"{"translation":"","explanation":""}"#).is_err());
    }

    #[test]
    fn prompt_carries_the_passage() {
        assert!(annotate_prompt("self-attention").contains("self-attention"));
    }
}
