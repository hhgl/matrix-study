use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::{
    paper_notebooks,
    research::{self, ResearchAnswer, ResearchMessage, ResearchMode},
    service::AppState,
};

fn storage_error(err: impl std::fmt::Display) -> String {
    format!("研究对话存储失败：{err}")
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Conversation {
    id: String,
    title: String,
    #[serde(default)]
    notebook_id: Option<String>,
    source_ids: Vec<String>,
    turns: Vec<Turn>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Turn {
    #[serde(default)]
    id: String,
    question: String,
    #[serde(default)]
    mode: ResearchMode,
    #[serde(default)]
    source_ids: Option<Vec<String>>,
    /// Skill used for this turn (user-picked or preloaded default), if any.
    #[serde(default)]
    skill: Option<String>,
    /// Tool steps the research agent took for this turn.
    #[serde(default)]
    steps: Vec<crate::agent::AgentStep>,
    /// Whether this turn was answered by the agent loop.
    #[serde(default)]
    agent: bool,
    #[serde(flatten)]
    answer: ResearchAnswer,
}

fn read(conn: &Connection, id: &str) -> Result<Option<Conversation>, String> {
    let payload: Option<String> = conn
        .query_row(
            "SELECT payload FROM research_conversations WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()
        .map_err(storage_error)?;
    payload
        .map(|json| serde_json::from_str(&json).map_err(storage_error))
        .transpose()
}

fn load(conn: &mut Connection, legacy: Vec<Conversation>) -> Result<Vec<Conversation>, String> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(storage_error)?;
    for (order, mut conversation) in legacy.into_iter().enumerate() {
        for (index, turn) in conversation.turns.iter_mut().enumerate() {
            if turn.id.is_empty() {
                turn.id = format!("legacy-{}-{index}", conversation.id);
            }
        }
        let payload = serde_json::to_string(&conversation).map_err(storage_error)?;
        tx.execute(
            "INSERT INTO research_conversations (id, payload, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO NOTHING",
            params![conversation.id, payload, -(order as i64)],
        )
        .map_err(storage_error)?;
    }
    let history = {
        let mut query = tx
            .prepare(
                "SELECT payload FROM research_conversations ORDER BY updated_at DESC, rowid DESC",
            )
            .map_err(storage_error)?;
        let rows = query
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(storage_error)?;
        rows.map(|row| serde_json::from_str(&row.map_err(storage_error)?).map_err(storage_error))
            .collect::<Result<Vec<_>, _>>()?
    };
    tx.commit().map_err(storage_error)?;
    Ok(history)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResearchRequest {
    conversation_id: String,
    request_id: String,
    notebook_id: Option<String>,
    question: String,
    source_ids: Vec<String>,
    #[serde(default)]
    mode: ResearchMode,
    #[serde(default)]
    notebooklm: Option<crate::notebooklm::Binding>,
    /// Agent/技能字段：旧前端不传时默认走智能体、不指定技能。
    #[serde(default)]
    skill: Option<String>,
    #[serde(default = "default_agent")]
    agent: bool,
}

fn default_agent() -> bool {
    true
}

fn append(
    conn: &mut Connection,
    request: ResearchRequest,
    answer: ResearchAnswer,
    steps: Vec<crate::agent::AgentStep>,
) -> Result<Conversation, String> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(storage_error)?;
    let mut conversation = read(&tx, &request.conversation_id)?.unwrap_or_else(|| Conversation {
        id: request.conversation_id,
        title: request.question.chars().take(45).collect(),
        notebook_id: request.notebook_id,
        source_ids: Vec::new(),
        turns: Vec::new(),
    });
    if !conversation
        .turns
        .iter()
        .any(|turn| turn.id == request.request_id)
    {
        conversation.source_ids = request.source_ids.clone();
        conversation.turns.push(Turn {
            id: request.request_id,
            question: request.question,
            mode: request.mode,
            source_ids: Some(request.source_ids),
            skill: request.skill,
            steps,
            agent: request.agent,
            answer,
        });
        let payload = serde_json::to_string(&conversation).map_err(storage_error)?;
        tx.execute(
            "INSERT INTO research_conversations (id, payload, updated_at)
             VALUES (?1, ?2, (SELECT COALESCE(MAX(updated_at), 0) + 1 FROM research_conversations))
             ON CONFLICT(id) DO UPDATE SET payload = excluded.payload, updated_at = excluded.updated_at",
            params![conversation.id, payload],
        ).map_err(storage_error)?;
    }
    tx.commit().map_err(storage_error)?;
    Ok(conversation)
}

#[tauri::command]
pub(crate) fn load_research_history(
    state: State<'_, AppState>,
    legacy: Vec<Conversation>,
) -> Result<Vec<Conversation>, String> {
    load(state.open_store()?.conn_mut(), legacy)
}

#[tauri::command]
pub(crate) async fn ask_research(
    state: State<'_, AppState>,
    mut request: ResearchRequest,
) -> Result<Conversation, String> {
    let conversation = read(state.open_store()?.conn(), &request.conversation_id)?;
    if conversation
        .as_ref()
        .is_some_and(|entry| entry.turns.iter().any(|turn| turn.id == request.request_id))
    {
        return conversation.ok_or_else(|| "找不到研究对话。".into());
    }
    if let Some(binding) = request.notebooklm.take() {
        let answer =
            crate::notebooklm::ask(&state, binding, &request.question, &request.source_ids).await?;
        request.agent = false;
        return append(state.open_store()?.conn_mut(), request, answer, Vec::new());
    }
    let history = conversation
        .iter()
        .flat_map(|entry| {
            entry
                .turns
                .iter()
                .rev()
                .filter(|turn| {
                    turn.source_ids
                        .as_ref()
                        .is_some_and(|ids| ids.iter().all(|id| request.source_ids.contains(id)))
                })
                .take(4)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
        })
        .flat_map(|turn| {
            [
                ResearchMessage {
                    role: "user".into(),
                    content: turn.question.clone(),
                },
                ResearchMessage {
                    role: "assistant".into(),
                    content: turn.answer.text.clone(),
                },
            ]
        })
        .collect();
    let topic = conversation
        .as_ref()
        .map(|entry| entry.notebook_id.as_deref())
        .unwrap_or(request.notebook_id.as_deref());
    let notes = if let Some(id) = topic {
        paper_notebooks::relevant_notes(
            state.open_store()?.conn(),
            id,
            &request.question,
            &request.source_ids,
        )?
    } else {
        Vec::new()
    };
    let (answer, steps) = if request.agent {
        let outcome = crate::agent::answer(
            &state,
            &request.question,
            request.source_ids.clone(),
            history,
            request.mode,
            notes,
            request.skill.as_deref(),
        )
        .await?;
        (outcome.answer, outcome.steps)
    } else {
        let answer = research::answer(
            &state,
            &request.question,
            request.source_ids.clone(),
            history,
            request.mode,
            notes,
        )
        .await?;
        (answer, Vec::new())
    };
    append(state.open_store()?.conn_mut(), request, answer, steps)
}

#[tauri::command]
pub(crate) fn save_research_note(
    state: State<'_, AppState>,
    conversation_id: String,
    turn_id: String,
    notebook_id: String,
    title: String,
    text: String,
) -> Result<(), String> {
    let mut store = state.open_store()?;
    let conversation = read(store.conn(), &conversation_id)?.ok_or("找不到研究对话。")?;
    let turn = conversation
        .turns
        .into_iter()
        .find(|turn| turn.id == turn_id)
        .ok_or("找不到研究回答。")?;
    paper_notebooks::add_research_note(
        store.conn_mut(),
        &notebook_id,
        &turn.id,
        title,
        text,
        turn.answer.citations,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::SessionStore;

    #[test]
    fn upgrades_v13_and_keeps_legacy_order_scope_and_idempotent_turns() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("study.db");
        let store = SessionStore::open(&path).unwrap();
        store
            .conn()
            .execute_batch("DROP TABLE research_conversations; PRAGMA user_version = 13;")
            .unwrap();
        drop(store);
        let mut store = SessionStore::open(&path).unwrap();
        let legacy = || {
            serde_json::from_str(r#"[
            {"id":"b","title":"最近","sourceIds":["p"],"turns":[{"question":"怎么做","text":"旧回答","citations":[],"unavailable":[]}]},
            {"id":"a","title":"较早","sourceIds":[],"turns":[]}
        ]"#).unwrap()
        };
        let imported = load(store.conn_mut(), legacy()).unwrap();
        assert_eq!(imported[0].id, "b");
        assert_eq!(imported[0].turns[0].id, "legacy-b-0");
        assert!(imported[0].turns[0].source_ids.is_none());

        for text in ["第一次回答", "重复请求"] {
            append(
                store.conn_mut(),
                ResearchRequest {
                    conversation_id: "b".into(),
                    request_id: "new-turn".into(),
                    notebook_id: None,
                    question: "新问题".into(),
                    source_ids: vec!["p2".into()],
                    mode: ResearchMode::General,
                    notebooklm: None,
                    skill: None,
                    agent: false,
                },
                ResearchAnswer {
                    text: text.into(),
                    citations: vec![],
                    evidence: vec![],
                    context: None,
                    provider: None,
                    unavailable: vec![],
                    coverage: vec![],
                },
                vec![],
            )
            .unwrap();
        }
        drop(store);
        let mut store = SessionStore::open(&path).unwrap();
        let loaded = load(store.conn_mut(), legacy()).unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].turns.len(), 2);
        assert_eq!(loaded[0].turns[1].answer.text, "第一次回答");
        assert_eq!(loaded[0].turns[1].source_ids.as_ref().unwrap(), &["p2"]);
    }
}
