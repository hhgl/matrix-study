//! Context budgeting for the research agent.
//!
//! The agent reads papers through tools, so its transcript grows quickly.
//! Following Anthropic's context-management guidance (compaction + tool-result
//! clearing), older tool rounds are folded into a summary, and results of even
//! older rounds are replaced by short placeholders. Everything here is pure so
//! the policy can be unit-tested without a model.

use serde_json::Value;

use crate::meter;

/// The newest rounds are kept verbatim when older rounds are folded.
pub(crate) const KEEP_ROUNDS: usize = 2;
/// Per tool result cap inside the folded transcript sent to the summariser.
const FOLD_RESULT_CHARS: usize = 1200;
/// Whole transcript cap sent to the summariser.
const FOLD_TOTAL_CHARS: usize = 16_000;

pub(crate) const COMPACT_SYSTEM: &str = "你在压缩研究助手的一段论文研读过程。下面是较早的工具调用记录（技能加载、目录、检索、章节阅读等）。\
请输出中文摘要，供后续回答继续使用：保留已查到的关键事实、数字、公式或定义、章节/页码线索与 [S#] 引用编号；\
保留尚未查完的问题；删除重复阅读和工具噪声。摘要控制在 900 字以内，只输出摘要正文。";

fn is_tool_use_message(value: &Value) -> bool {
    value["role"] == "assistant"
        && value["content"]
            .as_array()
            .is_some_and(|blocks| blocks.iter().any(|block| block["type"] == "tool_use"))
}

fn is_tool_result_message(value: &Value) -> bool {
    value["role"] == "user"
        && value["content"]
            .as_array()
            .is_some_and(|blocks| blocks.iter().any(|block| block["type"] == "tool_result"))
}

/// Character count of one API request (system + serialised messages + tools),
/// used both for token estimation and usage calibration.
pub(crate) fn request_chars(system: &str, messages: &[Value], tools: Option<&[Value]>) -> usize {
    let mut chars = system.chars().count() + messages.len() * meter::MESSAGE_OVERHEAD;
    for message in messages {
        chars += serde_json::to_string(message)
            .map(|text| text.chars().count())
            .unwrap_or_else(|_| message.to_string().chars().count());
    }
    if let Some(defs) = tools {
        chars += serde_json::to_string(defs)
            .map(|text| text.chars().count())
            .unwrap_or(0);
    }
    chars
}

pub(crate) fn estimate_tokens(chars: usize, ratio: f64) -> usize {
    let ratio = if ratio > 0.1 {
        ratio
    } else {
        meter::DEFAULT_CHARS_PER_TOKEN
    };
    (chars as f64 / ratio).ceil() as usize
}

pub(crate) fn fits_request(system: &str, messages: &[Value], tools: Option<&[Value]>, ratio: f64, input_cap: usize) -> bool {
    estimate_tokens(request_chars(system, messages, tools), ratio) <= input_cap
}

/// Pairs of (assistant tool_use index, user tool_result index) in order.
pub(crate) fn tool_rounds(messages: &[Value]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < messages.len() {
        if is_tool_use_message(&messages[i]) && is_tool_result_message(&messages[i + 1]) {
            out.push((i, i + 1));
            i += 2;
        } else {
            i += 1;
        }
    }
    out
}

/// Range `[start, end)` of messages forming the rounds older than the newest
/// `keep_rounds` rounds. `None` when there is nothing to fold.
pub(crate) fn fold_range(messages: &[Value], keep_rounds: usize) -> Option<(usize, usize)> {
    let rounds = tool_rounds(messages);
    if rounds.len() <= keep_rounds {
        return None;
    }
    let first_kept = rounds.len() - keep_rounds;
    Some((rounds[0].0, rounds[first_kept].0))
}

/// Plain-text transcript of the folded messages for the summariser.
pub(crate) fn fold_transcript(messages: &[Value]) -> String {
    let mut out = String::new();
    for message in messages {
        let role = message["role"].as_str().unwrap_or("user");
        match &message["content"] {
            Value::String(text) => {
                out.push_str(&format!("{}：{}\n", role, text));
            }
            Value::Array(blocks) => {
                for block in blocks {
                    match block["type"].as_str().unwrap_or("") {
                        "text" => {
                            out.push_str(&format!(
                                "{}：{}\n",
                                role,
                                block["text"].as_str().unwrap_or("")
                            ));
                        }
                        "tool_use" => {
                            let input: String = block["input"]
                                .to_string()
                                .chars()
                                .take(300)
                                .collect();
                            out.push_str(&format!(
                                "工具调用 {}：{}\n",
                                block["name"].as_str().unwrap_or(""),
                                input
                            ));
                        }
                        "tool_result" => {
                            let content = match &block["content"] {
                                Value::String(text) => text.clone(),
                                other => other.to_string(),
                            };
                            let short: String = content.chars().take(FOLD_RESULT_CHARS).collect();
                            out.push_str(&format!("工具结果：{}\n", short));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if out.chars().count() > FOLD_TOTAL_CHARS {
        let kept: String = out.chars().take(FOLD_TOTAL_CHARS).collect();
        return format!("{kept}\n…（更长内容已截断）");
    }
    out
}

/// Replace the content of tool_results in rounds older than `keep_rounds` with
/// a short placeholder. Returns how many results were cleared.
pub(crate) fn clear_old_tool_results(messages: &mut [Value], keep_rounds: usize) -> usize {
    let rounds = tool_rounds(messages);
    let cut = rounds.len().saturating_sub(keep_rounds);
    let mut cleared = 0;
    for &(_, result_index) in &rounds[..cut] {
        if let Some(blocks) = messages[result_index]["content"].as_array_mut() {
            for block in blocks {
                if block["type"] == "tool_result" {
                    if block["content"]
                        .as_str()
                        .is_some_and(|text| text.starts_with("[工具结果已清理"))
                    {
                        continue;
                    }
                    let length = match &block["content"] {
                        Value::String(text) => text.chars().count(),
                        other => other.to_string().chars().count(),
                    };
                    let placeholder = format!(
                        "[工具结果已清理（原 {length} 字）：如需引用请重新调用工具检索。]"
                    );
                    block["content"] = Value::String(placeholder);
                    cleared += 1;
                }
            }
        }
    }
    cleared
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn round(index: usize, result: &str) -> Vec<Value> {
        vec![
            json!({"role": "assistant", "content": [
                {"type": "tool_use", "id": format!("t{index}"), "name": "read_section", "input": {"source": "S1", "section": format!("§{index}")}}
            ]}),
            json!({"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": format!("t{index}"), "content": result}
            ]}),
        ]
    }

    fn seeded(rounds: usize) -> Vec<Value> {
        let mut messages = vec![json!({"role": "user", "content": "问题"})];
        for index in 0..rounds {
            messages.extend(round(index, &format!("结果{index}")));
        }
        messages
    }

    #[test]
    fn tool_rounds_finds_assistant_and_result_pairs_only() {
        let messages = seeded(3);
        let rounds = tool_rounds(&messages);
        assert_eq!(rounds.len(), 3);
        assert_eq!(rounds[0], (1, 2));
        assert_eq!(rounds[2], (5, 6));
    }

    #[test]
    fn fold_range_keeps_the_newest_rounds_verbatim() {
        let messages = seeded(4);
        assert_eq!(fold_range(&messages, 2), Some((1, 5)));
        assert_eq!(fold_range(&messages, 4), None);
        assert_eq!(fold_range(&seeded(1), 2), None);
    }

    #[test]
    fn fold_transcript_includes_tool_inputs_and_results_with_caps() {
        let long = "字".repeat(FOLD_RESULT_CHARS + 50);
        let messages = round(0, &long);
        let transcript = fold_transcript(&messages);
        assert!(transcript.contains("工具调用 read_section"));
        assert!(transcript.contains("§0"));
        assert!(transcript.contains("工具结果："));
        assert!(transcript.contains('…') || transcript.matches('字').count() <= FOLD_RESULT_CHARS + 10);
    }

    #[test]
    fn clear_old_tool_results_keeps_the_newest_round_untouched() {
        let mut messages = seeded(3);
        let cleared = clear_old_tool_results(&mut messages, 1);
        assert_eq!(cleared, 2);
        let first = messages[2]["content"][0]["content"].as_str().unwrap();
        assert!(first.contains("工具结果已清理"));
        let last = messages[6]["content"][0]["content"].as_str().unwrap();
        assert_eq!(last, "结果2");
        // Running again changes nothing.
        assert_eq!(clear_old_tool_results(&mut messages, 1), 0);
    }

    #[test]
    fn request_chars_grows_with_messages_and_tools() {
        let messages = seeded(2);
        let base = request_chars("sys", &messages, None);
        let with_tools = request_chars("sys", &messages, Some(&[json!({"name": "x"})]));
        assert!(with_tools > base);
        assert!(request_chars("sys", &messages, None) > request_chars("sys", &messages[..1], None));
    }

    #[test]
    fn estimate_tokens_matches_the_calibrated_ratio() {
        assert_eq!(estimate_tokens(160, 1.6), 100);
        assert_eq!(estimate_tokens(0, 0.0), 0);
    }
}
