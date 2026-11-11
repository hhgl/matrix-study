//! Compaction: fold the oldest part of a conversation into a summary.
//!
//! DSH triggers this on context pressure (not on session end) and only accepts a
//! summary that actually shrinks the input. The pure planning/rendering lives
//! here; the model call and persistence live in `service`.

use crate::store::StoredMessage;

/// One planned compaction: summarise `[from_seq, to_seq]`, keep everything after.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub from_seq: i64,
    pub to_seq: i64,
    /// Messages newer than this stay verbatim.
    pub keep_after_seq: i64,
}

/// Minimum messages kept verbatim after a compaction (one exchange + the new turn).
pub const MIN_KEPT: usize = 4;

/// Plans a compaction of the *oldest* messages while keeping a recent tail.
///
/// `target_keep_chars` is how much text should remain verbatim (derived from the
/// model's retain ratio). Returns None when there is nothing worth folding:
/// fewer than `MIN_KEPT + 1` messages, or the tail already fits the budget.
pub fn plan(messages: &[StoredMessage], target_keep_chars: usize) -> Option<Plan> {
    if messages.len() <= MIN_KEPT {
        return None;
    }
    // Walk from the newest backwards, accumulating kept text.
    let mut kept_chars = 0usize;
    let mut cut = messages.len(); // first index kept
    for msg in messages.iter().rev() {
        let cost = msg.content.chars().count();
        if kept_chars + cost > target_keep_chars && messages.len() - cut >= MIN_KEPT {
            break;
        }
        kept_chars += cost;
        cut -= 1;
    }
    if cut == 0 {
        return None; // everything already fits
    }
    Some(Plan {
        from_seq: messages[0].seq,
        to_seq: messages[cut - 1].seq,
        keep_after_seq: messages[cut].seq,
    })
}

/// Wraps a summary so the model can tell it apart from real turns (DSH uses the
/// same tag). Also states that the originals are still retrievable.
pub fn render_summary(summary: &str) -> String {
    let body = summary.trim();
    format!(
        "<compacted-summary>早前对话摘要（原始消息仍保留在本地，可检索）：\n{body}\n</compacted-summary>"
    )
}

/// The prompt block for a compaction summary.
pub fn prompt_block(summary: &str) -> String {
    format!("【早前对话摘要】\n{}\n\n", render_summary(summary))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(seq: i64, role: &str, chars: usize) -> StoredMessage {
        StoredMessage {
            seq,
            role: role.into(),
            content: "字".repeat(chars),
            images_json: None,
            citations_json: None,
            created_at: seq,
        }
    }

    #[test]
    fn plans_to_fold_the_oldest_messages() {
        let msgs: Vec<_> = (0..10).map(|i| msg(i, if i % 2 == 0 { "user" } else { "assistant" }, 100)).collect();
        let plan = plan(&msgs, 400).expect("should compact");
        assert_eq!(plan.from_seq, 0);
        assert!(plan.to_seq < 9, "must leave a tail");
        assert_eq!(plan.keep_after_seq, plan.to_seq + 1);
    }

    #[test]
    fn keeps_at_least_the_minimum_tail() {
        let msgs: Vec<_> = (0..20).map(|i| msg(i, "user", 500)).collect();
        let plan = plan(&msgs, 10).expect("should compact");
        assert!(msgs.len() as i64 - plan.keep_after_seq >= MIN_KEPT as i64, "{plan:?}");
    }

    #[test]
    fn does_not_plan_when_everything_already_fits() {
        let msgs: Vec<_> = (0..6).map(|i| msg(i, "user", 10)).collect();
        assert!(plan(&msgs, 10_000).is_none());
    }

    #[test]
    fn does_not_plan_on_a_short_conversation() {
        let msgs: Vec<_> = (0..3).map(|i| msg(i, "user", 1000)).collect();
        assert!(plan(&msgs, 10).is_none());
    }

    #[test]
    fn renders_a_tagged_summary_block() {
        let block = prompt_block("讲了分块矩阵和秩。");
        assert!(block.contains("<compacted-summary>"));
        assert!(block.contains("分块矩阵和秩"));
        assert!(block.contains("可检索"));
    }
}
