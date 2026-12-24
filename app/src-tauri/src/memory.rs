//! Long-term memory for the research agent.
//!
//! Follows the Anthropic memory-tool pattern (a small store the model writes to
//! and reads from) on top of our own SQLite file, plus scoped recall injected
//! into the agent prompt. Scopes keep memories where they were learned:
//! `conversation:<id>`, `notebook:<id>`, `paper:<id>`.

use serde::{Deserialize, Serialize};

use crate::service::AppState;
use crate::store::SessionStore;

/// A memory title is a label, not a paragraph.
pub(crate) const MAX_TITLE_CHARS: usize = 80;
/// One memory stays short on purpose; long material belongs in the answer.
pub(crate) const MAX_CONTENT_CHARS: usize = 1200;
/// Memories injected into a prompt / returned by `search_memory`.
pub(crate) const RECALL_LIMIT: usize = 5;
const RECALL_IN_PROMPT_CHARS: usize = 320;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentMemory {
    pub id: String,
    pub scope: String,
    #[serde(default)]
    pub title: String,
    pub content: String,
    #[serde(default)]
    pub source_ids: Vec<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

pub(crate) fn scope_conversation(conversation_id: &str) -> String {
    format!("conversation:{}", conversation_id.trim())
}

pub(crate) fn scope_notebook(notebook_id: &str) -> String {
    format!("notebook:{}", notebook_id.trim())
}

pub(crate) fn scope_paper(source_id: &str) -> String {
    format!("paper:{}", source_id.trim())
}

/// Every scope a conversation may recall from, most specific first.
pub(crate) fn scopes(
    conversation_id: &str,
    notebook_id: Option<&str>,
    source_ids: &[String],
) -> Vec<String> {
    let mut out = vec![scope_conversation(conversation_id)];
    if let Some(notebook) = notebook_id.map(str::trim).filter(|value| !value.is_empty()) {
        out.push(scope_notebook(notebook));
    }
    for id in source_ids {
        let id = id.trim();
        if id.is_empty() {
            continue;
        }
        let scope = scope_paper(id);
        if !out.contains(&scope) {
            out.push(scope);
        }
    }
    out
}

/// Where `save_memory` writes by default.
pub(crate) fn primary_scope(
    conversation_id: &str,
    notebook_id: Option<&str>,
    source_ids: &[String],
) -> String {
    if let Some(notebook) = notebook_id.map(str::trim).filter(|value| !value.is_empty()) {
        return scope_notebook(notebook);
    }
    let distinct: Vec<&str> = source_ids
        .iter()
        .map(|id| id.trim())
        .filter(|id| !id.is_empty())
        .collect();
    if distinct.len() == 1 {
        return scope_paper(distinct[0]);
    }
    scope_conversation(conversation_id)
}

fn checked(title: &str, content: &str) -> Result<(String, String), String> {
    let content = content.trim();
    if content.is_empty() {
        return Err("记忆内容不能为空。".into());
    }
    if content.chars().count() > MAX_CONTENT_CHARS {
        return Err(format!("记忆过长（上限 {MAX_CONTENT_CHARS} 字）。"));
    }
    let mut title = title.trim().to_string();
    if title.chars().count() > MAX_TITLE_CHARS {
        return Err(format!("记忆标题过长（上限 {MAX_TITLE_CHARS} 字）。"));
    }
    if title.is_empty() {
        title = content
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .chars()
            .take(24)
            .collect();
    }
    Ok((title, content.to_string()))
}

fn next_stamp(store: &SessionStore) -> Result<i64, String> {
    let latest = store
        .agent_memories(None)?
        .iter()
        .map(|memory| memory.updated_at)
        .max()
        .unwrap_or(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    Ok(now.max(latest + 1))
}

/// Save (or update in place, when the same scope already has this title).
pub(crate) fn remember(
    store: &SessionStore,
    scope: &str,
    title: &str,
    content: &str,
    source_ids: &[String],
) -> Result<AgentMemory, String> {
    let (title, content) = checked(title, content)?;
    let stamp = next_stamp(store)?;
    let existing = store
        .agent_memories(Some(scope))?
        .into_iter()
        .find(|memory| memory.title.eq_ignore_ascii_case(&title));
    let memory = if let Some(mut existing) = existing {
        existing.content = content;
        for id in source_ids {
            if !existing.source_ids.contains(id) {
                existing.source_ids.push(id.clone());
            }
        }
        existing.updated_at = stamp;
        existing
    } else {
        AgentMemory {
            id: format!("mem-{stamp}"),
            scope: scope.to_string(),
            title,
            content,
            source_ids: source_ids.to_vec(),
            created_at: stamp,
            updated_at: stamp,
        }
    };
    store.save_agent_memory(&memory)?;
    Ok(memory)
}

pub(crate) fn list(
    store: &SessionStore,
    scope: Option<&str>,
) -> Result<Vec<AgentMemory>, String> {
    store.agent_memories(scope.map(str::trim).filter(|value| !value.is_empty()))
}

pub(crate) fn forget(store: &SessionStore, id: &str) -> Result<bool, String> {
    store.delete_agent_memory(id.trim())
}

/// Relevant memories from the given scopes, ranked by term overlap.
pub(crate) fn recall(
    store: &SessionStore,
    scopes: &[String],
    query: &str,
    limit: usize,
) -> Result<Vec<AgentMemory>, String> {
    let mut pool: Vec<AgentMemory> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for scope in scopes {
        for memory in store.agent_memories(Some(scope))? {
            // Conversation/notebook membership alone does not authorize the
            // documents behind a memory. Both automatic and tool recall use
            // the selected paper scopes; reject legacy unknown provenance.
            if !memory.source_ids.is_empty()
                && memory.source_ids.iter().all(|id| {
                    !id.trim().is_empty() && scopes.contains(&scope_paper(id))
                })
                && seen.insert(memory.id.clone())
            {
                pool.push(memory);
            }
        }
    }
    let query = query.trim();
    if query.is_empty() {
        pool.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        pool.truncate(limit);
        return Ok(pool);
    }
    let terms = crate::agent::terms_of(query);
    let mut scored: Vec<(usize, AgentMemory)> = pool
        .into_iter()
        .filter_map(|memory| {
            let title = memory.title.to_lowercase();
            let body = memory.content.to_lowercase();
            let score: usize = terms
                .iter()
                .map(|term| {
                    usize::from(title.contains(term)) * 2 + usize::from(body.contains(term))
                })
                .sum();
            (score > 0).then_some((score, memory))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.updated_at.cmp(&a.1.updated_at)));
    Ok(scored.into_iter().take(limit).map(|(_, memory)| memory).collect())
}

/// The memory block injected into the agent prompt.
pub(crate) fn prompt_block(memories: &[AgentMemory]) -> String {
    if memories.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "长期记忆（用户此前要求记住的研读笔记；只作线索，不能当作原文引用，如与原文冲突以原文为准；可用 search_memory 查找更多、用 save_memory 补充）：\n",
    );
    for memory in memories {
        let length = memory.content.chars().count();
        let content: String = memory.content.chars().take(RECALL_IN_PROMPT_CHARS).collect();
        let ellipsis = if length > RECALL_IN_PROMPT_CHARS { "…" } else { "" };
        out.push_str(&format!(
            "- [{}] {}：{}{}\n",
            memory.id, memory.title, content, ellipsis
        ));
    }
    out
}

#[tauri::command]
pub fn list_agent_memories(
    state: tauri::State<'_, AppState>,
    scope: Option<String>,
) -> Result<Vec<AgentMemory>, String> {
    list(&state.open_store()?, scope.as_deref())
}

#[tauri::command]
pub fn delete_agent_memory(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<bool, String> {
    forget(&state.open_store()?, &id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> SessionStore {
        let dir = tempfile::tempdir().unwrap();
        SessionStore::open(&dir.path().join("study.db")).unwrap()
    }

    #[test]
    fn scopes_include_the_conversation_notebook_and_each_paper() {
        let list = scopes("c1", Some("n1"), &["p1".into(), "p2".into(), "p1".into()]);
        assert_eq!(
            list,
            vec!["conversation:c1", "notebook:n1", "paper:p1", "paper:p2"]
        );
        assert_eq!(primary_scope("c1", Some("n1"), &["p1".into()]), "notebook:n1");
        assert_eq!(primary_scope("c1", None, &["p1".into()]), "paper:p1");
        assert_eq!(
            primary_scope("c1", None, &["p1".into(), "p2".into()]),
            "conversation:c1"
        );
    }

    #[test]
    fn remember_updates_the_same_title_in_place_and_bounds_the_text() {
        let store = store();
        let first = remember(&store, "paper:p1", "损失函数", "对比损失", &["p1".into()]).unwrap();
        let second = remember(&store, "paper:p1", "损失函数", "对比损失，温度 0.1", &["p2".into()]).unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(second.created_at, first.created_at);
        assert!(second.updated_at > first.updated_at);
        assert!(second.content.contains("温度 0.1"));
        assert_eq!(second.source_ids, vec!["p1".to_string(), "p2".to_string()]);
        assert_eq!(list(&store, Some("paper:p1")).unwrap().len(), 1);

        assert!(remember(&store, "paper:p1", "x", "  ", &[]).is_err());
        assert!(remember(&store, "paper:p1", "x", &"字".repeat(MAX_CONTENT_CHARS + 1), &[]).is_err());
    }

    #[test]
    fn recall_stays_inside_the_requested_scopes_and_ranks_title_matches_first() {
        let store = store();
        remember(&store, "paper:p1", "训练目标", "交叉熵损失", &["p1".into()]).unwrap();
        remember(&store, "paper:p1", "数据", "训练集有 800 万条", &["p1".into()]).unwrap();
        remember(&store, "paper:p2", "训练目标", "另一篇论文的目标", &["p2".into()]).unwrap();

        let hits = recall(&store, &["paper:p1".into()], "这篇论文的训练目标是什么", RECALL_LIMIT).unwrap();
        assert!(!hits.is_empty());
        assert!(hits.iter().all(|hit| hit.scope == "paper:p1"));
        assert_eq!(hits[0].title, "训练目标");
        assert!(recall(&store, &["paper:p1".into()], "完全不相关的问题", RECALL_LIMIT).unwrap().is_empty());
    }

    #[test]
    fn scoped_recall_filters_dependencies_before_ranking_even_for_empty_queries() {
        let store = store();
        let scope = "notebook:n";
        let a = vec!["a".into()];
        let both = vec!["a".into(), "b".into()];
        remember(&store, scope, "原文", "训练目标", &a).unwrap();
        remember(&store, scope, "训练目标", "混合结论", &both).unwrap();
        remember(&store, scope, "训练目标未知", "旧记录", &[]).unwrap();
        for query in ["训练目标", ""] {
            let hits = recall(&store, &scopes("c", Some("n"), &a), query, 1).unwrap();
            assert_eq!(hits[0].title, "原文");
        }
        assert_eq!(recall(&store, &scopes("c", Some("n"), &both), "", 5).unwrap().len(), 2);
    }

    #[test]
    fn prompt_block_lists_memories_and_truncates_long_content() {
        assert!(prompt_block(&[]).is_empty());
        let memory = AgentMemory {
            id: "mem-1".into(),
            scope: "paper:p1".into(),
            title: "方法".into(),
            content: "长".repeat(RECALL_IN_PROMPT_CHARS + 20),
            source_ids: vec![],
            created_at: 1,
            updated_at: 1,
        };
        let block = prompt_block(&[memory]);
        assert!(block.contains("[mem-1] 方法："));
        assert!(block.contains('…'));
        assert!(block.contains("不能当作原文引用"));
    }

    #[test]
    fn forget_removes_a_memory_and_reports_whether_it_existed() {
        let store = store();
        let memory = remember(&store, "conversation:c1", "t", "content", &[]).unwrap();
        assert!(forget(&store, &memory.id).unwrap());
        assert!(!forget(&store, &memory.id).unwrap());
    }
}
