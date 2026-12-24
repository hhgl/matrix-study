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
    /// preference | learning | hypothesis | verified（缺省 learning）。
    #[serde(default)]
    pub kind: String,
    /// active | paused | invalidated（缺省 active）。
    #[serde(default)]
    pub state: String,
    /// 进入 paused/invalidated 时的原因（用户纠正、来源失效等）。
    #[serde(default)]
    pub state_reason: String,
    #[serde(default)]
    pub pinned: bool,
}

pub(crate) const KINDS: [&str; 4] = ["preference", "learning", "hypothesis", "verified"];
pub(crate) const STATES: [&str; 3] = ["active", "paused", "invalidated"];

pub(crate) fn kind_label(kind: &str) -> &'static str {
    match kind {
        "preference" => "用户偏好",
        "hypothesis" => "研究假设",
        "verified" => "已核实结论",
        _ => "学习记录",
    }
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

/// 跨会话回忆开关开启时的附加范围：其它会话的记忆 scope（不含当前会话）。
/// 返回空即「没有可跨会话召回的内容」；来源授权过滤在 recall 内照常生效，
/// 所以引用未加载论文的旧会话记忆不会因此漏进来。
pub(crate) fn cross_session_scopes(
    store: &SessionStore,
    conversation_id: &str,
) -> Result<Vec<String>, String> {
    store.distinct_conversation_scopes(&scope_conversation(conversation_id))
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
    kind: &str,
) -> Result<AgentMemory, String> {
    let (title, content) = checked(title, content)?;
    let kind = normalize_kind(kind)?;
    let stamp = next_stamp(store)?;
    let existing = store
        .agent_memories(Some(scope))?
        .into_iter()
        .find(|memory| memory.title.eq_ignore_ascii_case(&title));
    let memory = if let Some(mut existing) = existing {
        existing.content = content;
        existing.kind = kind;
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
            kind,
            state: "active".into(),
            state_reason: String::new(),
            pinned: false,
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

/// 资料撤销：一篇论文（课程）被移除后，引用它的记忆全部标记失效。
/// 命中范围：scope = paper:{id}，或 source_ids 精确包含该 id（不做前缀近似）。
/// 已失效的记忆保留原失效原因（纠正历史不被覆盖）。
pub(crate) fn invalidate_for_course(
    store: &SessionStore,
    course_id: &str,
    title: &str,
) -> Result<usize, String> {
    let reason = format!("资料已移除：{title}");
    store.invalidate_agent_memories_for_course(course_id.trim(), &reason)
}

/// 专题笔记本被删除时，只失效该笔记本范围内的记忆；论文本体仍在，论文范围不动。
pub(crate) fn invalidate_for_notebook(
    store: &SessionStore,
    notebook_id: &str,
    title: &str,
) -> Result<usize, String> {
    let reason = format!("笔记本已删除：{title}");
    store.invalidate_agent_memories_for_notebook(notebook_id.trim(), &reason)
}


fn normalize_kind(kind: &str) -> Result<String, String> {
    let kind = kind.trim();
    if kind.is_empty() {
        return Ok("learning".into());
    }
    if !KINDS.contains(&kind) {
        return Err(format!(
            "不支持的记忆类型：{kind}（可选：preference、learning、hypothesis、verified）"
        ));
    }
    Ok(kind.to_string())
}

fn find(store: &SessionStore, id: &str) -> Result<AgentMemory, String> {
    store
        .agent_memories(None)?
        .into_iter()
        .find(|memory| memory.id == id.trim())
        .ok_or_else(|| "记忆不存在。".to_string())
}

/// 更新生命周期状态：active（恢复）、paused（暂停）、invalidated（失效/纠正）。
/// 失效记录保留原文与原因，作为纠正历史，不再进入召回。
pub(crate) fn set_state(
    store: &SessionStore,
    id: &str,
    state: &str,
    reason: &str,
) -> Result<AgentMemory, String> {
    let state = state.trim();
    if !STATES.contains(&state) {
        return Err(format!(
            "不支持的记忆状态：{state}（可选：active、paused、invalidated）"
        ));
    }
    let mut memory = find(store, id)?;
    memory.state = state.to_string();
    memory.state_reason = reason.trim().to_string();
    memory.updated_at = next_stamp(store)?;
    store.save_agent_memory(&memory)?;
    Ok(memory)
}

pub(crate) fn set_pinned(store: &SessionStore, id: &str, pinned: bool) -> Result<AgentMemory, String> {
    let mut memory = find(store, id)?;
    memory.pinned = pinned;
    memory.updated_at = next_stamp(store)?;
    store.save_agent_memory(&memory)?;
    Ok(memory)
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
    pool.retain(|memory| memory.state == "active");
    let query = query.trim();
    let rank = |memory: &AgentMemory, score: usize| {
        (!memory.pinned, std::cmp::Reverse(score), std::cmp::Reverse(memory.updated_at))
    };
    if query.is_empty() {
        pool.sort_by(|a, b| rank(a, 0).cmp(&rank(b, 0)));
        pool.truncate(limit);
        return Ok(pool);
    }
    // FTS5 召回：bm25 相关度 + 置顶优先。索引缺失/查询异常时回退词项扫描。
    let expr = crate::retrieval::match_expr(query);
    if !expr.is_empty() {
        if let Ok(ids) = store.search_agent_memory_ids(scopes, &expr) {
            if !ids.is_empty() {
                let by_id: std::collections::HashMap<&str, &AgentMemory> =
                    pool.iter().map(|m| (m.id.as_str(), m)).collect();
                let mut ordered: Vec<(bool, usize, &AgentMemory)> = ids
                    .iter()
                    .enumerate()
                    .filter_map(|(order, id)| {
                        by_id.get(id.as_str()).map(|m| (!m.pinned, order, *m))
                    })
                    .collect();
                ordered.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
                return Ok(ordered
                    .into_iter()
                    .take(limit)
                    .map(|(_, _, memory)| memory.clone())
                    .collect());
            }
        }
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
    scored.sort_by(|a, b| rank(&a.1, a.0).cmp(&rank(&b.1, b.0)));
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
            "- [{}] [{}] {}：{}{}\n",
            memory.id,
            kind_label(&memory.kind),
            memory.title,
            content,
            ellipsis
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

#[tauri::command]
pub fn set_agent_memory_state(
    state: tauri::State<'_, AppState>,
    id: String,
    new_state: String,
    reason: Option<String>,
) -> Result<AgentMemory, String> {
    set_state(
        &state.open_store()?,
        &id,
        &new_state,
        reason.as_deref().unwrap_or(""),
    )
}

#[tauri::command]
pub fn set_agent_memory_pinned(
    state: tauri::State<'_, AppState>,
    id: String,
    pinned: bool,
) -> Result<AgentMemory, String> {
    set_pinned(&state.open_store()?, &id, pinned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> SessionStore {
        let dir = tempfile::tempdir().unwrap();
        SessionStore::open(&dir.path().join("study.db")).unwrap()
    }

    fn lifecycle_fixture() -> AgentMemory {
        AgentMemory {
            id: "mem-x".into(),
            scope: "paper:p1".into(),
            title: "标题".into(),
            content: "内容".into(),
            source_ids: vec![],
            created_at: 1,
            updated_at: 1,
            kind: "learning".into(),
            state: "active".into(),
            state_reason: String::new(),
            pinned: false,
        }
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
        let first = remember(&store, "paper:p1", "损失函数", "对比损失", &["p1".into()], "").unwrap();
        let second = remember(&store, "paper:p1", "损失函数", "对比损失，温度 0.1", &["p2".into()], "").unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(second.created_at, first.created_at);
        assert!(second.updated_at > first.updated_at);
        assert!(second.content.contains("温度 0.1"));
        assert_eq!(second.source_ids, vec!["p1".to_string(), "p2".to_string()]);
        assert_eq!(list(&store, Some("paper:p1")).unwrap().len(), 1);

        assert!(remember(&store, "paper:p1", "x", "  ", &[], "").is_err());
        assert!(remember(&store, "paper:p1", "x", &"字".repeat(MAX_CONTENT_CHARS + 1), &[], "").is_err());
    }

    #[test]
    fn recall_stays_inside_the_requested_scopes_and_ranks_title_matches_first() {
        let store = store();
        remember(&store, "paper:p1", "训练目标", "交叉熵损失", &["p1".into()], "").unwrap();
        remember(&store, "paper:p1", "数据", "训练集有 800 万条", &["p1".into()], "").unwrap();
        remember(&store, "paper:p2", "训练目标", "另一篇论文的目标", &["p2".into()], "").unwrap();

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
        remember(&store, scope, "原文", "训练目标", &a, "").unwrap();
        remember(&store, scope, "训练目标", "混合结论", &both, "").unwrap();
        remember(&store, scope, "训练目标未知", "旧记录", &[], "").unwrap();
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
            content: "长".repeat(RECALL_IN_PROMPT_CHARS + 20),
            ..lifecycle_fixture()
        };
        let block = prompt_block(&[memory]);
        assert!(block.contains("[mem-x] [学习记录] 标题："));
        assert!(block.contains('…'));
        assert!(block.contains("不能当作原文引用"));
    }

    #[test]
    fn forget_removes_a_memory_and_reports_whether_it_existed() {
        let store = store();
        let memory = remember(&store, "conversation:c1", "t", "content", &[], "").unwrap();
        assert!(forget(&store, &memory.id).unwrap());
        assert!(!forget(&store, &memory.id).unwrap());
    }

    #[test]
    fn course_withdrawal_invalidates_dependent_memories_with_exact_id_match() {
        let store = store();
        remember(&store, "paper:p1", "论文记忆", "结论", &["p1".into()], "").unwrap();
        remember(&store, "conversation:c1", "对话记忆", "结论", &["p1".into()], "").unwrap();
        remember(&store, "paper:p10", "相似前缀", "无关", &["p10".into()], "").unwrap();
        remember(&store, "paper:p2", "其它论文", "无关", &["p2".into()], "").unwrap();
        let already = remember(&store, "paper:p1", "已失效", "旧证据", &["p1".into()], "").unwrap();
        set_state(&store, &already.id, "invalidated", "用户纠正").unwrap();

        let hit = invalidate_for_course(&store, "p1", "论文A").unwrap();
        assert_eq!(hit, 2, "paper scope + source_ids, 前缀相似与其它论文不算");

        let all = list(&store, None).unwrap();
        let by_title = |t: &str| all.iter().find(|m| m.title == t).unwrap();
        for title in ["论文记忆", "对话记忆"] {
            let memory = by_title(title);
            assert_eq!(memory.state, "invalidated", "{title}");
            assert!(memory.state_reason.contains("论文A"), "{title}: {}", memory.state_reason);
        }
        assert_eq!(by_title("相似前缀").state, "active");
        assert_eq!(by_title("其它论文").state, "active");
        assert_eq!(by_title("已失效").state_reason, "用户纠正", "已有失效原因不被覆盖");
    }

    #[test]
    fn memory_recall_is_fts_backed_after_reopen_and_sync() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("study.db");
        let store = crate::store::SessionStore::open(&path).unwrap();
        remember(&store, "paper:p1", "滑动窗口", "SlidingWindow 机制要点", &["p1".into()], "").unwrap();
        drop(store);

        // 全新连接（模拟重启后）：迁移重建出的 fts 仍可命中
        let store = crate::store::SessionStore::open(&path).unwrap();
        let hit = recall(&store, &["paper:p1".into()], "sliding window", 5).unwrap();
        assert_eq!(hit.len(), 1, "重启后 FTS 重建仍可召回");
        assert_eq!(hit[0].title, "滑动窗口");

        // 新增/删除记忆保持 fts 同步
        remember(&store, "paper:p1", "谱定理", "spectral theorem 推论", &["p1".into()], "").unwrap();
        let hit = recall(&store, &["paper:p1".into()], "spectral", 5).unwrap();
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].title, "谱定理");

        let id = hit[0].id.clone();
        forget(&store, &id).unwrap();
        let hit = recall(&store, &["paper:p1".into()], "spectral", 5).unwrap();
        assert!(hit.is_empty(), "删除后 fts 不再命中");
    }

    #[test]
    fn fts_recall_orders_by_relevance_and_keeps_pinned_first() {
        let store = store();
        remember(&store, "paper:p1", "矩阵", "矩阵分解的相关笔记", &["p1".into()], "").unwrap();
        remember(&store, "paper:p1", "谱定理", "矩阵 矩阵 矩阵 谱定理详述", &["p1".into()], "").unwrap();
        let pinned = remember(&store, "paper:p1", "置顶但相关度低", "矩阵一提", &["p1".into()], "").unwrap();
        set_pinned(&store, &pinned.id, true).unwrap();

        let hit = recall(&store, &["paper:p1".into()], "矩阵", 5).unwrap();
        assert!(hit.len() >= 3);
        assert_eq!(hit[0].id, pinned.id, "置顶永远最前");
        assert_eq!(hit[1].title, "谱定理", "bm25 相关度次序");
        assert_eq!(hit[2].title, "矩阵");
    }

    #[test]
    fn migration_rebuilds_fts_for_memories_created_before_v25() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("study.db");
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE agent_memories (
                    id TEXT PRIMARY KEY, scope TEXT NOT NULL, title TEXT NOT NULL DEFAULT '',
                    content TEXT NOT NULL, source_ids TEXT NOT NULL DEFAULT '[]',
                    created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
                    kind TEXT NOT NULL DEFAULT 'learning', state TEXT NOT NULL DEFAULT 'active',
                    state_reason TEXT NOT NULL DEFAULT '', pinned INTEGER NOT NULL DEFAULT 0);
                 INSERT INTO agent_memories (id, scope, title, content, source_ids, created_at, updated_at)
                   VALUES ('m1', 'paper:p1', '滑动窗口', 'SlidingWindow 机制要点', '[\"p1\"]', 1, 2);
                 PRAGMA user_version = 24;",
            )
            .unwrap();
        }
        let store = crate::store::SessionStore::open(&path).unwrap();
        assert_eq!(store.schema_version().unwrap(), crate::store::SCHEMA_VERSION);
        let hit = recall(&store, &["paper:p1".into()], "sliding window", 5).unwrap();
        assert_eq!(hit.len(), 1, "迁移重建后 FTS 可召回存量记忆");
        assert_eq!(hit[0].id, "m1");
    }

    #[test]
    fn notebook_withdrawal_only_hits_that_notebook_scope() {
        let store = store();
        remember(&store, "notebook:nb1", "专题记忆", "结论", &[], "").unwrap();
        remember(&store, "paper:p1", "论文记忆", "结论", &[], "").unwrap();

        let hit = invalidate_for_notebook(&store, "nb1", "专题X").unwrap();
        assert_eq!(hit, 1);
        let all = list(&store, None).unwrap();
        assert_eq!(all.iter().find(|m| m.title == "专题记忆").unwrap().state, "invalidated");
        assert_eq!(all.iter().find(|m| m.title == "论文记忆").unwrap().state, "active");
    }

    #[test]
    fn cross_session_recall_only_when_opted_in_and_still_source_filtered() {
        let store = store();
        // 其它会话的记忆：引用 p1（当前已加载）、引用 p3（未加载）、无来源（按
        // P0 口径「未知来源不是通用偏好」永远不注入）。
        remember(&store, "conversation:cA", "滑窗定义", "sliding window = 滑动窗口", &["p1".into()], "").unwrap();
        remember(&store, "conversation:cA", "未授权结论", "引用未加载论文", &["p3".into()], "").unwrap();
        remember(&store, "conversation:cA", "无来源旧条目", "管理界面可见但不注入", &[], "").unwrap();
        // 本会话记忆。
        remember(&store, "conversation:cB", "本会话记录", "局部结论", &["p1".into()], "").unwrap();

        // 关（默认）：只召回本会话范围。
        let base = scopes("cB", None, &["p1".into()]);
        let hits = recall(&store, &base, "滑窗", RECALL_LIMIT).unwrap();
        assert!(hits.iter().all(|hit| hit.scope == "conversation:cB"), "{hits:?}");

        // 开：扩展到其它会话 scope；引用当前已加载论文的可召回。
        let extended = cross_session_scopes(&store, "cB").unwrap();
        assert_eq!(extended, vec!["conversation:cA".to_string()]);
        let mut all_scopes = base.clone();
        all_scopes.extend(extended);
        let hits = recall(&store, &all_scopes, "滑窗", RECALL_LIMIT).unwrap();
        assert_eq!(hits.len(), 1, "只召回引用已加载论文的跨会话记忆");
        assert_eq!(hits[0].title, "滑窗定义");

        // 自己的会话 scope 不会出现在跨会话列表里；反向看只含 cB。
        assert_eq!(cross_session_scopes(&store, "cA").unwrap(), vec!["conversation:cB".to_string()]);
    }

    #[test]
    fn remember_validates_kind_and_defaults_to_learning() {
        let store = store();
        let memory = remember(&store, "paper:p1", "术语", "内容", &[], "").unwrap();
        assert_eq!(memory.kind, "learning");
        let preference = remember(&store, "paper:p1", "偏好", "深色界面", &[], "preference").unwrap();
        assert_eq!(preference.kind, "preference");
        for kind in ["cat", "结论"] {
            let err = remember(&store, "paper:p1", "x", "内容", &[], kind).unwrap_err();
            assert!(err.contains("不支持的记忆类型"), "{err}");
        }
    }

    #[test]
    fn lifecycle_updates_state_and_pinned_and_recall_respects_them() {
        let store = store();
        let plain = remember(&store, "paper:p1", "结论甲", "验证过的结论", &["p1".into()], "verified").unwrap();
        let pinned = remember(&store, "paper:p1", "结论乙", "另一条结论", &["p1".into()], "verified").unwrap();
        set_pinned(&store, &pinned.id, true).unwrap();

        let hits = recall(&store, &["paper:p1".into()], "结论", RECALL_LIMIT).unwrap();
        assert_eq!(hits[0].id, pinned.id, "pinned first");

        set_state(&store, &pinned.id, "paused", "等资料更新").unwrap();
        set_state(&store, &plain.id, "invalidated", "用户纠正：结论有误").unwrap();
        let rest = recall(&store, &["paper:p1".into()], "结论", RECALL_LIMIT).unwrap();
        assert!(rest.is_empty(), "paused and invalidated leave recall");

        set_state(&store, &pinned.id, "active", "").unwrap();
        let resumed = recall(&store, &["paper:p1".into()], "结论", RECALL_LIMIT).unwrap();
        assert_eq!(resumed.len(), 1);
        assert_eq!(resumed[0].id, pinned.id);

        let err = set_state(&store, &pinned.id, "gone", "").unwrap_err();
        assert!(err.contains("不支持的记忆状态"), "{err}");
        assert!(set_pinned(&store, "mem-x", true).is_err(), "unknown id");
    }

    #[test]
    fn prompt_block_labels_memory_kinds() {
        let preference = AgentMemory {
            kind: "preference".into(),
            ..lifecycle_fixture()
        };
        let hypothesis = AgentMemory {
            kind: "hypothesis".into(),
            ..lifecycle_fixture()
        };
        let block = prompt_block(&[preference, hypothesis]);
        assert!(block.contains("[用户偏好]"), "{block}");
        assert!(block.contains("[研究假设]"), "{block}");
    }
}
