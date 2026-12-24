//! Per-request input and output budgets, independent of wire protocol.

use crate::llm;

pub(crate) const DEFAULT_WINDOW: usize = 32_768;
pub(crate) const CHAT_TARGET: usize = 8_000;
pub(crate) const CHAT_OUTPUT: u32 = 8_192;

pub(crate) fn limits(window: usize, target: usize, requested_output: u32) -> (usize, u32) {
    let output = requested_output.min((window / 4) as u32);
    let safety_margin = (window / 16).clamp(128, 2048);
    (target.min(window.saturating_sub(output as usize + safety_margin)), output)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WindowOverride {
    pub base_url: String,
    pub model: String,
    pub context_window: usize,
}

pub(crate) fn configured_window(config: &[WindowOverride], base_url: &str, model: &str) -> usize {
    config.iter().rev().find(|entry| {
        entry.base_url.trim_end_matches('/') == base_url.trim_end_matches('/')
            && entry.model == model
            && (4096..=4_194_304).contains(&entry.context_window)
    }).map_or(DEFAULT_WINDOW, |entry| entry.context_window)
}

pub(crate) fn fit_chat(input: &mut llm::ChatInput, system: &str, ratio: f64, cap: usize) -> Result<(), String> {
    while llm::chat_input_tokens(input, system, ratio) > cap {
        if input.past_qa.pop().is_some() { continue; }
        if input.history.len() > 2 {
            // Remove through the message before the next user prompt; do not
            // expose a detached assistant reply as the start of the history.
            let next = input.history.iter().enumerate().skip(1)
                .find(|(_, msg)| msg.role == "user").map_or(input.history.len(), |(i, _)| i);
            input.history.drain(..next);
            continue;
        }
        if input.retrieved.pop().is_some() { continue; }
        if input.compaction_summary.take().is_some() { continue; }
        if !input.history.is_empty() {
            input.history.clear();
            continue;
        }
        if input.transcript_context.take().is_some() { continue; }
        return Err("当前问题、截图和系统指令超出此模型的输入预算，请缩短问题、减少截图或切换模型。".into());
    }
    Ok(())
}

pub(crate) fn is_context_overflow(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    if lower.starts_with("http ") && !lower.starts_with("http 400 ") && !lower.starts_with("http 422 ") {
        return false;
    }
    ["context_length_exceeded", "maximum context length", "prompt is too long", "context window exceeded"].iter()
        .any(|marker| lower.contains(marker))
}

pub(crate) fn overflow_retry_cap(error: &str, used: usize, cap: usize, published: bool, retried: bool) -> Option<usize> {
    let smaller = used.min(cap).saturating_mul(3) / 4;
    (!published && !retried && smaller > 0 && is_context_overflow(error)).then_some(smaller)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unpublished_context_errors_can_retry_at_a_strictly_smaller_budget() {
        let overflow = "HTTP 400 Bad Request: {\"error\":{\"code\":\"context_length_exceeded\"}}";
        assert_eq!(overflow_retry_cap(overflow, 4000, 8000, false, false), Some(3000));
        assert_eq!(overflow_retry_cap(overflow, 4000, 8000, true, false), None);
        assert_eq!(overflow_retry_cap(overflow, 4000, 8000, false, true), None);
        assert_eq!(overflow_retry_cap("HTTP 413: image too large", 4000, 8000, false, false), None);
        assert_eq!(overflow_retry_cap("HTTP 429: maximum context length", 4000, 8000, false, false), None);
        assert_eq!(overflow_retry_cap("prompt is too long: 9000 tokens > 8192 maximum", 4000, 8000, false, false), Some(3000));
    }

    #[test]
    fn window_overrides_belong_to_the_exact_gateway_and_model() {
        let config: Vec<WindowOverride> = serde_json::from_str(r#"[
            {"baseUrl":"https://a.example/v1/","model":"m","contextWindow":8192},
            {"baseUrl":"https://b.example/v1","model":"m","contextWindow":131072},
            {"baseUrl":"https://a.example/v1","model":"m","contextWindow":12}
        ]"#).unwrap();
        assert_eq!(configured_window(&config, "https://a.example/v1", "m"), 8192);
        assert_eq!(configured_window(&config, "https://b.example/v1/", "m"), 131072);
        assert_eq!(configured_window(&config, "https://a.example/v1", "n"), DEFAULT_WINDOW);
    }

    #[test]
    fn small_window_reduces_output_reserve_and_caps_input() {
        assert_eq!(limits(8_192, 48_000, 8192), (5_632, 2048));
    }

    #[test]
    fn refitting_for_small_window_keeps_question_and_attachment_without_mutating_original() {
        let original = llm::ChatInput {
            question: "解释截图里的式子".into(),
            images: vec![llm::Image { media_type: "image/png".into(), data_base64: "AAAA".into() }],
            transcript_context: Some("字幕".repeat(3000)),
            ..Default::default()
        };
        let mut small = original.clone();
        fit_chat(&mut small, "助教", 1.6, 3000).unwrap();
        assert_eq!(small.question, original.question);
        assert_eq!(small.images[0].data_base64, "AAAA");
        assert!(small.transcript_context.is_none());
        assert!(original.transcript_context.is_some());
        assert!(fit_chat(&mut small, "助教", 1.6, 100).is_err());
    }

    #[test]
    fn large_window_honors_the_task_target_instead_of_filling_the_window() {
        assert_eq!(limits(131_072, 8_000, 8192), (8000, 8192));
    }
}
