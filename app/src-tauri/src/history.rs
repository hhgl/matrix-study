//! Turns stored messages into the prompt-visible history, under a budget.
//!
//! Pure functions only: no DB, no network, so the trimming rules are cheap to test.

use crate::llm::ChatTurn;
use crate::store::StoredMessage;

/// Drop non-conversational rows (system notes, future `kind`s) and empty text.
pub fn to_turns(messages: &[StoredMessage]) -> Vec<ChatTurn> {
    messages
        .iter()
        .filter(|m| matches!(m.role.as_str(), "user" | "assistant"))
        .filter(|m| !m.content.trim().is_empty())
        .map(|m| ChatTurn {
            role: m.role.clone(),
            content: m.content.clone(),
        })
        .collect()
}

/// Keep the newest turns that fit `max_chars` (1 char ≈ 1 token for Chinese),
/// never returning more than `max_turns`. Always keeps the newest turn even if
/// it alone is larger than the budget: dropping it would leave the model
/// answering without the question it just got asked.
pub fn trim(messages: &[StoredMessage], max_chars: usize, max_turns: usize) -> Vec<ChatTurn> {
    let turns = to_turns(messages);
    if turns.is_empty() || max_turns == 0 {
        return Vec::new();
    }
    let mut kept: Vec<ChatTurn> = Vec::new();
    let mut used = 0usize;
    for turn in turns.iter().rev() {
        let cost = turn.content.chars().count();
        // always keep the newest turn, even if it blows the budget on its own
        if !kept.is_empty() && (used + cost > max_chars || kept.len() >= max_turns) {
            break;
        }
        used += cost;
        kept.push(turn.clone());
    }
    kept.reverse();
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(seq: i64, role: &str, content: &str) -> StoredMessage {
        StoredMessage {
            seq,
            role: role.into(),
            content: content.into(),
            images_json: None,
            citations_json: None,
            created_at: seq,
        }
    }

    #[test]
    fn to_turns_skips_non_conversational_rows() {
        let rows = vec![
            msg(0, "user", "q1"),
            msg(1, "system", "summary"),
            msg(2, "assistant", "a1"),
            msg(3, "user", ""),
        ];
        let turns = to_turns(&rows);
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[0].content, "q1");
        assert_eq!(turns[1].role, "assistant");
    }

    #[test]
    fn trim_keeps_everything_under_budget() {
        let rows = vec![msg(0, "user", "a"), msg(1, "assistant", "b"), msg(2, "user", "c")];
        let turns = trim(&rows, 100, 10);
        assert_eq!(turns.len(), 3);
        assert_eq!(turns[2].content, "c", "chronological order, newest last");
    }

    #[test]
    fn trim_drops_oldest_first_when_over_budget() {
        let rows = vec![
            msg(0, "user", "x".repeat(50).as_str()),
            msg(1, "assistant", "y".repeat(50).as_str()),
            msg(2, "user", "z".repeat(50).as_str()),
        ];
        let turns = trim(&rows, 60, 10);
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].content, "z".repeat(50));
    }

    #[test]
    fn trim_keeps_the_newest_turn_even_if_it_alone_exceeds_budget() {
        let rows = vec![msg(0, "user", &"x".repeat(500))];
        let turns = trim(&rows, 10, 10);
        assert_eq!(turns.len(), 1);
    }

    #[test]
    fn trim_respects_max_turns() {
        let rows: Vec<_> = (0..10).map(|i| msg(i, "user", "hi")).collect();
        let turns = trim(&rows, 10_000, 4);
        assert_eq!(turns.len(), 4);
        assert_eq!(turns[3].content, "hi");
    }

    #[test]
    fn trim_of_empty_history_is_empty() {
        assert!(trim(&[], 100, 10).is_empty());
    }
}
