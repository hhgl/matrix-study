use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use tauri::{Emitter, State};

use crate::{
    paper_notebooks,
    research::{self, ResearchAnswer, ResearchMessage, ResearchMode},
    service::AppState,
};

fn storage_error(err: impl std::fmt::Display) -> String {
    format!("研究对话存储失败：{err}")
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Conversation {
    pub(crate) id: String,
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) notebook_id: Option<String>,
    pub(crate) source_ids: Vec<String>,
    pub(crate) turns: Vec<Turn>,
    /// Compressed summary of turns older than the recent window.
    #[serde(default)]
    pub(crate) summary: String,
    /// Number of leading turns already folded into `summary`.
    #[serde(default)]
    pub(crate) summary_upto: usize,    /// Library (paper group) this conversation belongs to (empty = all).
    #[serde(default)]
    pub(crate) group_id: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Turn {
    #[serde(default)]
    pub(crate) id: String,
    pub(crate) question: String,
    #[serde(default)]
    pub(crate) mode: ResearchMode,
    #[serde(default)]
    pub(crate) source_ids: Option<Vec<String>>,
    /// Skill used for this turn (user-picked or preloaded default), if any.
    #[serde(default)]
    pub(crate) skill: Option<String>,
    /// Skills actually loaded for this turn — the picked one, the auto
    /// CloseReading preload, or any the model pulled via load_skill.
    #[serde(default)]
    pub(crate) skills_loaded: Vec<String>,
    /// Tool steps the research agent took for this turn.
    #[serde(default)]
    pub(crate) steps: Vec<crate::agent::AgentStep>,
    /// Whether this turn was answered by the agent loop.
    #[serde(default)]
    pub(crate) agent: bool,
    /// Run-state machine: running / completed / failed / interrupted.
    #[serde(default = "default_turn_status")]
    pub(crate) status: String,
    /// Failure message for failed/interrupted turns (empty otherwise).
    #[serde(default)]
    pub(crate) error: String,
    /// Wall-clock creation time in milliseconds (0 for legacy turns).
    #[serde(default)]
    pub(crate) created_at: u64,
    /// Post-answer follow-up questions (best-effort model guess at what the
    /// reader wants next); empty on failure/interrupt or when generation errs.
    #[serde(default)]
    pub(crate) suggested_questions: Vec<String>,
    #[serde(flatten)]
    pub(crate) answer: ResearchAnswer,
}

fn default_turn_status() -> String {
    STATUS_COMPLETED.into()
}

pub(crate) const STATUS_RUNNING: &str = "running";
pub(crate) const STATUS_COMPLETED: &str = "completed";
pub(crate) const STATUS_FAILED: &str = "failed";
pub(crate) const STATUS_INTERRUPTED: &str = "interrupted";
/// The exact message the agent loop returns when cancellation wins the race.
pub(crate) const CANCELLED_MESSAGE: &str = "已取消";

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

pub(crate) fn load(
    conn: &mut Connection,
    legacy: Vec<Conversation>,
) -> Result<Vec<Conversation>, String> {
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
    pub(crate) conversation_id: String,
    pub(crate) request_id: String,
    pub(crate) notebook_id: Option<String>,
    pub(crate) question: String,
    pub(crate) source_ids: Vec<String>,
    #[serde(default)]
    pub(crate) mode: ResearchMode,
    #[serde(default)]
    pub(crate) notebooklm: Option<crate::notebooklm::Binding>,
    /// Agent/技能字段：旧前端不传时默认走智能体、不指定技能。
    #[serde(default)]
    pub(crate) skill: Option<String>,
    #[serde(default = "default_agent")]
    pub(crate) agent: bool,
    /// Library (paper group) the conversation belongs to; empty = all documents.
    #[serde(default)]
    pub(crate) group_id: Option<String>,
}

fn default_agent() -> bool {
    true
}

const RECENT_TURNS: usize = 4;
const RESEARCH_SUMMARY_SYSTEM: &str = "你在压缩研究助手的早期对话。请把下面这段论文研读问答压缩成中文摘要，保留关键事实、结论、[S#] 引用编号与尚未解决的问题；摘要控制在 1200 字以内，只输出摘要正文。";

fn save(conn: &mut Connection, conversation: &Conversation) -> Result<(), String> {
    let payload = serde_json::to_string(conversation).map_err(storage_error)?;
    conn.execute(
        "INSERT INTO research_conversations (id, payload, updated_at)
         VALUES (?1, ?2, (SELECT COALESCE(MAX(updated_at), 0) + 1 FROM research_conversations))
         ON CONFLICT(id) DO UPDATE SET payload = excluded.payload, updated_at = excluded.updated_at",
        params![conversation.id, payload],
    )
    .map_err(storage_error)?;
    Ok(())
}

/// Fold turns outside the recent window into the conversation summary.
async fn compact_history(state: &AppState, conversation: &mut Conversation) -> Result<bool, String> {
    let total = conversation.turns.len();
    let recent_start = total.saturating_sub(RECENT_TURNS);
    if conversation.summary_upto >= recent_start || conversation.summary_upto >= total {
        return Ok(false);
    }
    let mut transcript = String::new();
    if !conversation.summary.trim().is_empty() {
        transcript.push_str(&format!(
            "已有摘要：\n{}\n\n需要合并的早期轮次：\n",
            conversation.summary.trim()
        ));
    }
    for turn in &conversation.turns[conversation.summary_upto..recent_start] {
        let answer: String = turn.answer.text.chars().take(1500).collect();
        transcript.push_str(&format!("用户：{}\n助手：{answer}\n\n", turn.question));
    }
    let endpoint = state.chat_endpoint()?;
    let summary = crate::llm::complete(
        &endpoint,
        RESEARCH_SUMMARY_SYSTEM,
        &transcript,
        1200,
    )
    .await?;
    let summary = summary.trim().to_string();
    if summary.is_empty() || summary.chars().count() >= transcript.chars().count() {
        return Ok(false);
    }
    conversation.summary = summary;
    conversation.summary_upto = recent_start;
    Ok(true)
}

fn empty_answer() -> ResearchAnswer {
    ResearchAnswer {
        text: String::new(),
        citations: Vec::new(),
        evidence: Vec::new(),
        context: None,
        provider: None,
        unavailable: Vec::new(),
        coverage: Vec::new(),
    }
}

/// NotebookLM 式推荐问题：回答完成后基于问题+回答节选推测 3 个后续问题。
/// 一次小模型调用（400 tokens 上限），任何错误都返回空列表——推荐问题
/// 永不阻塞或拖垮本轮回答本身。
async fn suggest_questions(
    state: &AppState,
    request: &ResearchRequest,
    answer_text: &str,
) -> Vec<String> {
    let Ok(endpoint) = state.chat_endpoint() else {
        return Vec::new();
    };
    let excerpt: String = answer_text.chars().take(1500).collect();
    let prompt = format!(
        "用户刚在文献问答里得到如下回答。\n用户的问题：{}\n回答（节选）：\n{}\n\n\
请推测读者接下来最想深入的 3 个问题。每行一个、以「- 」开头；\
问题要具体、能直接追问本轮文献的内容，不要重复用户已问过的问题，不要提「文献之外/资料之外」。\
只输出这 3 行。",
        request.question, excerpt
    );
    let Ok(raw) = crate::llm::complete(
        &endpoint,
        "你是文献阅读助手的提问生成器：只输出要求格式的推荐问题，不解释、不加前缀。",
        &prompt,
        512,
    )
    .await
    else {
        return Vec::new();
    };
    parse_suggestions(&raw)
}

/// True for lines that read like a question or a follow-up request: ends with
/// ？/?, carries an interrogative keyword, or opens with an imperative
/// follow-up verb (对比一下…/展开讲讲…). Filters model preambles ("以下是个
/// 推荐问题：" / "好的，以下是我的推荐。") so they don't consume one of the
/// three slots.
fn looks_like_question(line: &str) -> bool {
    if line.ends_with(['？', '?']) {
        return true;
    }
    const KEYS: [&str; 12] = [
        "什么", "怎么", "怎样", "如何", "为什么", "是否", "哪些", "哪个", "何时", "何以", "what", "why",
    ];
    let lower = line.to_lowercase();
    if KEYS.iter().any(|k| lower.contains(k)) {
        return true;
    }
    const IMPERATIVES: [&str; 10] = [
        "对比", "比较", "展开", "举例", "分析", "解释", "评估", "总结", "梳理", "谈谈",
    ];
    IMPERATIVES.iter().any(|k| line.starts_with(k))
}

/// Parses the `- 问题` / `1. 问题` line list; keeps plausible questions only.
fn parse_suggestions(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in raw.lines() {
        let mut line = line.trim().trim_start_matches(['-', '*', '•']).trim();
        // Strip a leading "1." / "2、" / "3)" numbering when present.
        let digits = line.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 {
            if let Some(stripped) = line[digits..].strip_prefix(['.', '、', ')']) {
                line = stripped.trim();
            }
        }
        let chars = line.chars().count();
        if chars < 6 || chars > 80 || !looks_like_question(line) {
            continue;
        }
        if !out.iter().any(|seen| seen == line) {
            out.push(line.to_string());
        }
        if out.len() == 3 {
            break;
        }
    }
    out
}

/// The placeholder persisted before any model call, so a crash mid-run leaves
/// a visible `running` turn (demoted to `interrupted` on next load).
fn running_turn(request: &ResearchRequest) -> Turn {
    Turn {
        id: request.request_id.clone(),
        question: request.question.clone(),
        mode: request.mode,
        source_ids: Some(request.source_ids.clone()),
        skill: request.skill.clone(),
        skills_loaded: Vec::new(),
        steps: Vec::new(),
        agent: request.agent,
        status: STATUS_RUNNING.into(),
        error: String::new(),
        created_at: now_millis(),
        suggested_questions: Vec::new(),
        answer: empty_answer(),
    }
}

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_millis() as u64)
        .unwrap_or(0)
}

/// Insert or replace a turn (keyed by turn id) and return the conversation.
fn upsert_turn(
    conn: &mut Connection,
    request: &ResearchRequest,
    mut turn: Turn,
) -> Result<Conversation, String> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(storage_error)?;
    let mut conversation = read(&tx, &request.conversation_id)?.unwrap_or_else(|| Conversation {
        id: request.conversation_id.clone(),
        title: request.question.chars().take(45).collect(),
        notebook_id: request.notebook_id.clone(),
        source_ids: Vec::new(),
        turns: Vec::new(),
        summary: String::new(),
        summary_upto: 0,
        group_id: request.group_id.clone(),
    });
    conversation.source_ids = request.source_ids.clone();
    // Legacy conversations adopt the library on their next turn.
    if conversation.group_id.is_none() {
        conversation.group_id = request.group_id.clone();
    }
    if let Some(existing) = conversation
        .turns
        .iter_mut()
        .find(|entry| entry.id == turn.id)
    {
        // Keep the question time: replacing a placeholder must not move the
        // timestamp the user saw when asking.
        if turn.created_at == 0 {
            turn.created_at = existing.created_at;
        }
        *existing = turn;
    } else {
        conversation.turns.push(turn);
    }
    let payload = serde_json::to_string(&conversation).map_err(storage_error)?;
    tx.execute(
        "INSERT INTO research_conversations (id, payload, updated_at)
         VALUES (?1, ?2, (SELECT COALESCE(MAX(updated_at), 0) + 1 FROM research_conversations))
         ON CONFLICT(id) DO UPDATE SET payload = excluded.payload, updated_at = excluded.updated_at",
        params![conversation.id, payload],
    )
    .map_err(storage_error)?;
    tx.commit().map_err(storage_error)?;
    Ok(conversation)
}

/// A turn stuck in `running` (crash/quit mid-run) becomes `interrupted`.
fn demote_stale_runs(history: &mut [Conversation]) -> usize {
    let mut demoted = 0;
    for conversation in history {
        for turn in &mut conversation.turns {
            if turn.status == STATUS_RUNNING {
                turn.status = STATUS_INTERRUPTED.into();
                turn.error = "应用在运行中被关闭".into();
                demoted += 1;
            }
        }
    }
    demoted
}

fn delete(conn: &mut Connection, id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM research_conversations WHERE id = ?1", params![id])
        .map_err(storage_error)?;
    Ok(())
}

/// NotebookLM 模型：一个文献库只有一条持续累计的对话。把同组的多条历史
/// 线程并进最新一条（轮次按 created_at 归并、摘要拼接），删掉其余行。
/// 返回合并掉的线程数。
fn merge_library_threads(history: &mut Vec<Conversation>) -> usize {
    let mut groups: Vec<(Option<String>, Vec<usize>)> = Vec::new();
    for (index, conversation) in history.iter().enumerate() {
        let key = conversation.group_id.clone();
        if let Some((_, members)) = groups.iter_mut().find(|(group, _)| *group == key) {
            members.push(index);
        } else {
            groups.push((key, vec![index]));
        }
    }
    let mut removed: Vec<String> = Vec::new();
    let mut changed: Vec<Conversation> = Vec::new();
    for (_, members) in groups.iter().filter(|(_, members)| members.len() > 1) {
        // history 按 updated_at 倒序：members[0] 是最新线程，作为合并目标。
        let mut target = history[members[0]].clone();
        let mut turns = target.turns.clone();
        let mut summaries = Vec::new();
        if !target.summary.is_empty() {
            summaries.push(target.summary.clone());
        }
        for &index in &members[1..] {
            let older = &history[index];
            turns.extend(older.turns.iter().cloned());
            if !older.summary.is_empty() {
                summaries.push(older.summary.clone());
            }
            removed.push(older.id.clone());
        }
        turns.sort_by_key(|turn| turn.created_at);
        target.turns = turns;
        target.summary = summaries.join("\n\n");
        changed.push(target);
    }
    if removed.is_empty() {
        return 0;
    }
    for id in &removed {
        history.retain(|conversation| conversation.id != *id);
    }
    for conversation in changed {
        if let Some(slot) = history.iter_mut().find(|entry| entry.id == conversation.id) {
            *slot = conversation;
        }
    }
    removed.len()
}

/// 加载全部会话并落库两类修复：陈旧 running 轮降级、同库多线程合并
/// （NotebookLM 模型）。返回 (history, merged_thread_count)。
fn load_and_merge(
    conn: &mut Connection,
    legacy: Vec<Conversation>,
) -> Result<(Vec<Conversation>, usize), String> {
    let mut history = load(conn, legacy)?;
    if demote_stale_runs(&mut history) > 0 {
        for conversation in &history {
            save(conn, conversation)?;
        }
    }
    let merged = merge_library_threads(&mut history);
    if merged > 0 {
        for conversation in &history {
            save(conn, conversation)?;
        }
        let live: Vec<&str> = history.iter().map(|conversation| conversation.id.as_str()).collect();
        let stale: Vec<String> = {
            let mut query = conn.prepare("SELECT id FROM research_conversations").map_err(storage_error)?;
            let rows = query.query_map([], |row| row.get::<_, String>(0)).map_err(storage_error)?;
            rows.filter_map(Result::ok).filter(|id| !live.contains(&id.as_str())).collect()
        };
        for id in &stale {
            delete(conn, id)?;
        }
    }
    Ok((history, merged))
}

#[tauri::command]
pub(crate) fn load_research_history(
    state: State<'_, AppState>,
    legacy: Vec<Conversation>,
) -> Result<Vec<Conversation>, String> {
    let mut store = state.open_store()?;
    let (history, _) = load_and_merge(store.conn_mut(), legacy)?;
    Ok(history)
}

const PROGRESS_EVENT: &str = "research-progress";

fn progress_payload(request: &ResearchRequest, step: &crate::agent::AgentStep) -> serde_json::Value {
    serde_json::json!({
        "conversationId": request.conversation_id,
        "requestId": request.request_id,
        "step": step,
    })
}

/// Run one research turn: idempotent re-entry, persisted running placeholder,
/// compaction step, agent/legacy/notebooklm answer, failure + cancel handling.
pub(crate) async fn run_turn(
    state: &AppState,
    request: &mut ResearchRequest,
    on_progress: &(dyn Fn(serde_json::Value) + Send + Sync),
) -> Result<Conversation, String> {
    let conversation = read(state.open_store()?.conn(), &request.conversation_id)?;
    // 已完成或正在运行的轮次直接返回；失败/中断的轮次用同一个 requestId 重跑并覆盖。
    if let Some(turn) = conversation
        .as_ref()
        .and_then(|entry| entry.turns.iter().find(|turn| turn.id == request.request_id))
    {
        if turn.status != STATUS_FAILED && turn.status != STATUS_INTERRUPTED {
            return conversation.ok_or_else(|| "找不到研究对话。".into());
        }
    }

    state.begin_research();

    let binding = request.notebooklm.take();
    if binding.is_some() {
        request.agent = false;
    }

    // 压缩早期对话；压缩本身也是一步，会实时展示并计入最终步骤。
    let mut context_steps: Vec<crate::agent::AgentStep> = Vec::new();
    let mut compacted = conversation;
    if request.agent {
        if let Some(entry) = compacted.as_mut() {
            if entry.turns.len() > RECENT_TURNS {
                let before = entry.summary_upto;
                if compact_history(state, entry).await.unwrap_or(false) {
                    let folded = entry.summary_upto - before;
                    let step = crate::agent::AgentStep {
                        kind: "context".into(),
                        name: "compact_history".into(),
                        input: String::new(),
                        summary: format!("将早期 {folded} 轮对话压缩为摘要"),
                    };
                    on_progress(progress_payload(request, &step));
                    context_steps.push(step);
                    let _ = save(state.open_store()?.conn_mut(), entry);
                }
            }
        }
    }

    // 先落一条「运行中」占位：应用中途退出时也能看到被中断的一轮。
    upsert_turn(state.open_store()?.conn_mut(), request, running_turn(request))?;

    let history_start = compacted
        .as_ref()
        .map(|entry| entry.summary_upto)
        .unwrap_or(0);
    let history_summary = compacted
        .as_ref()
        .map(|entry| entry.summary.clone())
        .unwrap_or_default();
    let history = compacted
        .iter()
        .flat_map(|entry| {
            entry.turns[history_start.min(entry.turns.len())..]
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
    let topic = compacted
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

    let result: Result<
        (ResearchAnswer, Vec<crate::agent::AgentStep>, Vec<String>),
        (String, Vec<crate::agent::AgentStep>),
    > = if let Some(binding) = binding {
        crate::notebooklm::ask(state, binding, &request.question, &request.source_ids)
            .await
            .map(|answer| (answer, Vec::new(), Vec::new()))
            .map_err(|message| (message, context_steps.clone()))
    } else if request.agent {
        let on_step = |step: &crate::agent::AgentStep| on_progress(progress_payload(request, step));
        crate::agent::answer(
            state,
            &request.question,
            request.source_ids.clone(),
            history,
            request.mode,
            notes,
            request.skill.as_deref(),
            &request.conversation_id,
            request.notebook_id.as_deref(),
            (!history_summary.trim().is_empty()).then_some(history_summary.as_str()),
            Some(&on_step),
        )
        .await
        .map(|outcome| (outcome.answer, outcome.steps, outcome.skills))
        .map_err(|failure| {
            let mut steps = context_steps.clone();
            steps.extend(failure.steps);
            (failure.message, steps)
        })
    } else {
        research::answer(
            state,
            &request.question,
            request.source_ids.clone(),
            history,
            request.mode,
            notes,
        )
        .await
        .map(|answer| (answer, Vec::new(), Vec::new()))
        .map_err(|message| (message, context_steps.clone()))
    };

    let (status, error, answer, steps, suggested_questions, skills_loaded) = match result {
        Ok((mut answer, mut steps, skills)) => {
            let mut all = context_steps.clone();
            all.append(&mut steps);
            // 研究回答可能带 [[GEN_IMAGE: ...]] 标记（system prompt 教学）。
            // 与论文聊天同一套管线：异步生成→下载→落盘 generated/，持久化前
            // 替换成 markdown；逐张发 progress step，让 UI 有可感知的过程。
            let cfg = state.image_gen_config();
            let markers = crate::imagegen::extract_markers(&answer.text);
            if !markers.is_empty() {
                let dir = state.generated_dir();
                let save = |bytes: &[u8]| crate::imagegen::save_png(&dir, bytes);
                let total = markers.len();
                for (idx, (full, prompt)) in markers.into_iter().enumerate() {
                    let step = crate::agent::AgentStep {
                        kind: "image".into(),
                        name: "generate_image".into(),
                        input: prompt.clone(),
                        summary: format!("生成配图 {}/{}", idx + 1, total),
                    };
                    on_progress(progress_payload(request, &step));
                    let markdown =
                        crate::imagegen::resolve_marker(&cfg, &prompt, &save).await;
                    answer.text = answer.text.replace(&full, &markdown);
                    all.push(step);
                }
            }
            // NotebookLM 式推荐问题：回答完成后基于问答推测 3 个后续问题。
            // 纯 best-effort，生成失败不影响本轮回答。
            let suggested = suggest_questions(state, request, &answer.text).await;
            (STATUS_COMPLETED, String::new(), answer, all, suggested, skills)
        }
        Err((message, failure_steps)) => {
            let mut all = context_steps.clone();
            all.extend(failure_steps);
            if message.trim() == CANCELLED_MESSAGE || message.trim().starts_with(CANCELLED_MESSAGE)
            {
                (STATUS_INTERRUPTED, CANCELLED_MESSAGE.into(), empty_answer(), all, Vec::new(), Vec::new())
            } else {
                (STATUS_FAILED, message, empty_answer(), all, Vec::new(), Vec::new())
            }
        }
    };

    let turn = Turn {
        id: request.request_id.clone(),
        question: request.question.clone(),
        mode: request.mode,
        source_ids: Some(request.source_ids.clone()),
        skill: request.skill.clone(),
        skills_loaded,
        steps,
        agent: request.agent,
        status: status.into(),
        error,
        // 0 = inherit the placeholder's creation time (the moment the user asked).
        created_at: 0,
        suggested_questions,
        answer,
    };
    upsert_turn(state.open_store()?.conn_mut(), request, turn)
}

#[tauri::command]
pub(crate) async fn ask_research(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    mut request: ResearchRequest,
) -> Result<Conversation, String> {
    let emitter = app.clone();
    run_turn(&state, &mut request, &move |payload| {
        let _ = emitter.emit(PROGRESS_EVENT, payload);
    })
    .await
}

#[tauri::command]
pub(crate) fn cancel_research(state: State<'_, AppState>) {
    state.request_research_cancel();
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

    fn request(question: &str, request_id: &str) -> ResearchRequest {
        ResearchRequest {
            conversation_id: "b".into(),
            request_id: request_id.into(),
            notebook_id: None,
            question: question.into(),
            source_ids: vec!["p2".into()],
            mode: ResearchMode::General,
            notebooklm: None,
            skill: None,
            group_id: None,
            agent: false,
        }
    }

    #[test]
    fn parse_suggestions_strips_markers_numbers_and_dedupes() {
        let raw = "- 为什么选择X而不是Y方案？\n1. Z 算法的复杂度是多少？\n\
                   2、这个方法的局限性在哪里？\n- 为什么选择X而不是Y方案？\n太短";
        let out = parse_suggestions(raw);
        assert_eq!(
            out,
            vec![
                "为什么选择X而不是Y方案？".to_string(),
                "Z 算法的复杂度是多少？".to_string(),
                "这个方法的局限性在哪里？".to_string(),
            ]
        );
    }

    /// A model preamble ("以下是三个推荐问题：") must not consume one of the
    /// three slots — otherwise the user sees 2 questions instead of 3.
    #[test]
    fn parse_suggestions_skips_preamble_lines() {
        let raw = "以下是三个推荐问题：\n- 展开讲讲世界模型中的双重不确定性？\n\
                   E-ARC 智能体架构是怎么运作的?\n好的，以下是我的推荐。\n\
                   离线强化学习在移动性鲁棒优化中的应用价值如何？";
        let out = parse_suggestions(raw);
        assert_eq!(out.len(), 3, "preamble lines must not eat question slots: {out:?}");
        assert!(out[0].contains("双重不确定性"));
    }

    /// Non-interrogative filler ("推荐问题（3 个）", a bare statement) is
    /// dropped even when long enough, but imperative follow-ups survive.
    #[test]
    fn parse_suggestions_requires_interrogative_shape() {
        let raw = "- 推荐问题（3 个）\n- 这个方法的局限性在哪里？\n- 对比一下A和B两种方案的差异";
        let out = parse_suggestions(raw);
        assert_eq!(
            out,
            vec![
                "这个方法的局限性在哪里？".to_string(),
                "对比一下A和B两种方案的差异".to_string(),
            ]
        );
    }

    fn answer(text: &str) -> ResearchAnswer {
        ResearchAnswer {
            text: text.into(),
            citations: vec![],
            evidence: vec![],
            context: None,
            provider: None,
            unavailable: vec![],
            coverage: vec![],
        }
    }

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
        assert_eq!(imported[0].turns[0].status, STATUS_COMPLETED);

        for text in ["第一次回答", "重复请求"] {
            upsert_turn(
                store.conn_mut(),
                &request("新问题", "new-turn"),
                Turn {
                    id: "new-turn".into(),
                    question: "新问题".into(),
                    mode: ResearchMode::General,
                    source_ids: Some(vec!["p2".into()]),
                    skill: None,
                    skills_loaded: Vec::new(),
                    steps: vec![],
                    agent: false,
                    status: STATUS_COMPLETED.into(),
                    error: String::new(),
                    created_at: 1_700_000_000_000,
                    suggested_questions: Vec::new(),
                    answer: answer(text),
                },
            )
            .unwrap();
        }
        drop(store);
        let mut store = SessionStore::open(&path).unwrap();
        let loaded = load(store.conn_mut(), legacy()).unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].turns.len(), 2);
        // 新语义：同 requestId 重跑会覆盖旧回答（失败/中断重试）。
        assert_eq!(loaded[0].turns[1].answer.text, "重复请求");
        assert_eq!(loaded[0].turns[1].source_ids.as_ref().unwrap(), &["p2"]);
    }

    #[test]
    fn merge_library_threads_consolidates_history_per_library() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("study.db");
        let mut store = SessionStore::open(&path).unwrap();
        let mut older = Conversation {
            id: "conv-old".into(),
            title: "旧线程".into(),
            notebook_id: None,
            source_ids: vec!["p".into()],
            turns: vec![Turn {
                id: "t-old".into(),
                question: "旧问题".into(),
                mode: ResearchMode::General,
                source_ids: Some(vec!["p".into()]),
                skill: None,
                skills_loaded: Vec::new(),
                steps: vec![],
                agent: true,
                status: STATUS_COMPLETED.into(),
                error: String::new(),
                created_at: 1_000,
                suggested_questions: Vec::new(),
                answer: ResearchAnswer {
                    text: "旧回答".into(),
                    provider: None,
                    citations: Vec::new(),
                    evidence: Vec::new(),
                    context: None,
                    unavailable: Vec::new(),
                    coverage: Vec::new(),
                },
            }],
            summary: "旧摘要".into(),
            summary_upto: 0,
            group_id: Some("g1".into()),
        };
        let mut newer = older.clone();
        newer.id = "conv-new".into();
        newer.title = "新线程".into();
        newer.summary = "新摘要".into();
        newer.turns = vec![Turn {
            id: "t-new".into(),
            question: "新问题".into(),
            mode: ResearchMode::General,
            source_ids: Some(vec!["p".into()]),
            skill: None,
            skills_loaded: Vec::new(),
            steps: vec![],
            agent: true,
            status: STATUS_COMPLETED.into(),
            error: String::new(),
            created_at: 1_250,
            suggested_questions: Vec::new(),
            answer: ResearchAnswer {
                text: "新回答".into(),
                provider: None,
                citations: Vec::new(),
                evidence: Vec::new(),
                context: None,
                unavailable: Vec::new(),
                coverage: Vec::new(),
            },
        }];
        let mut other = newer.clone();
        other.id = "conv-other".into();
        other.group_id = Some("g2".into());
        let mut loose = newer.clone();
        loose.id = "conv-loose".into();
        loose.group_id = None;
        for conversation in [&older, &newer, &other, &loose] {
            save(store.conn_mut(), conversation).unwrap();
        }
        let (history, merged) = load_and_merge(store.conn_mut(), Vec::new()).unwrap();
        assert_eq!(merged, 1, "只有 g1 组有两条线程需要合并");
        assert_eq!(history.len(), 3);
        let g1 = history.iter().find(|c| c.id == "conv-new").unwrap();
        assert_eq!(g1.title, "新线程");
        // 轮次按 created_at 跨线程归并：旧轮在前，新轮在后。
        assert_eq!(g1.turns.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["t-old", "t-new"]);
        assert!(g1.summary.contains("旧摘要"));
        assert!(g1.summary.contains("新摘要"));
        // 合并结果落库：旧线程行已删除。
        let (reloaded, re_merged) = load_and_merge(store.conn_mut(), Vec::new()).unwrap();
        assert_eq!(re_merged, 0, "合并幂等");
        assert_eq!(reloaded.len(), 3);
        assert!(!reloaded.iter().any(|c| c.id == "conv-old"));
        drop(store);
    }

    #[test]
    fn group_id_is_recorded_and_adopted_by_legacy_conversations() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("study.db");
        let mut store = SessionStore::open(&path).unwrap();
        let mut req = request("问题", "turn-1");
        req.group_id = Some("g-1".into());
        let conversation = upsert_turn(store.conn_mut(), &req, running_turn(&req)).unwrap();
        assert_eq!(conversation.group_id.as_deref(), Some("g-1"));

        // 旧对话（无 group）下一轮补上库绑定。
        let mut legacy = request("旧问题", "turn-2");
        legacy.conversation_id = "legacy".into();
        let _ = upsert_turn(store.conn_mut(), &legacy, running_turn(&legacy)).unwrap();
        let mut adopt = request("旧问题", "turn-3");
        adopt.conversation_id = "legacy".into();
        adopt.group_id = Some("g-2".into());
        let conversation = upsert_turn(store.conn_mut(), &adopt, running_turn(&adopt)).unwrap();
        assert_eq!(conversation.group_id.as_deref(), Some("g-2"));
    }

    #[test]
    fn running_placeholder_is_replaced_and_stale_running_demoted() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("study.db");
        let mut store = SessionStore::open(&path).unwrap();
        let first = request("问题", "turn-1");

        let running = upsert_turn(store.conn_mut(), &first, running_turn(&first)).unwrap();
        assert_eq!(running.turns.len(), 1);
        assert_eq!(running.turns[0].status, STATUS_RUNNING);
        assert_eq!(running.source_ids, vec!["p2".to_string()]);

        let finished = upsert_turn(
            store.conn_mut(),
            &first,
            Turn {
                id: "turn-1".into(),
                question: "问题".into(),
                mode: ResearchMode::General,
                source_ids: Some(vec!["p2".into()]),
                skill: None,
                skills_loaded: Vec::new(),
                steps: vec![],
                agent: false,
                status: STATUS_COMPLETED.into(),
                error: String::new(),
                created_at: 0, // 模拟 run_turn 的最终轮次：继承占位时间
                suggested_questions: Vec::new(),
                answer: answer("完成"),
            },
        )
        .unwrap();
        assert_eq!(finished.turns.len(), 1);
        assert_eq!(finished.turns[0].status, STATUS_COMPLETED);
        assert_eq!(finished.turns[0].answer.text, "完成");
        // 完成后保留提问时刻的时间戳。
        assert!(running.turns[0].created_at > 0);
        assert_eq!(finished.turns[0].created_at, running.turns[0].created_at);

        // 崩溃恢复：重新打开数据库时 running 轮次被降级为 interrupted。
        drop(store);
        let mut store = SessionStore::open(&path).unwrap();
        let mut history = load(store.conn_mut(), Vec::new()).unwrap();
        assert_eq!(history[0].turns[0].status, STATUS_COMPLETED);
        let next = request("问题", "turn-2");
        let running = upsert_turn(store.conn_mut(), &next, running_turn(&next)).unwrap();
        assert_eq!(running.turns.len(), 2);
        assert_eq!(running.turns[1].status, STATUS_RUNNING);
        let demoted = demote_stale_runs(&mut history);
        assert_eq!(demoted, 0);
        let mut reloaded = load(store.conn_mut(), Vec::new()).unwrap();
        let demoted = demote_stale_runs(&mut reloaded);
        assert_eq!(demoted, 1);
        assert_eq!(reloaded[0].turns[1].status, STATUS_INTERRUPTED);
        assert_eq!(reloaded[0].turns[1].error, "应用在运行中被关闭");
    }

    #[test]
    fn failed_turn_is_rerun_with_same_request_id() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("study.db");
        let mut store = SessionStore::open(&path).unwrap();
        let request = request("问题", "turn-1");
        upsert_turn(
            store.conn_mut(),
            &request,
            Turn {
                id: "turn-1".into(),
                question: "问题".into(),
                mode: ResearchMode::General,
                source_ids: Some(vec!["p2".into()]),
                skill: None,
                skills_loaded: Vec::new(),
                steps: vec![crate::agent::AgentStep {
                    kind: "tool".into(),
                    name: "search".into(),
                    input: String::new(),
                    summary: "半途失败".into(),
                }],
                agent: true,
                status: STATUS_FAILED.into(),
                error: "模型未返回内容，请重试。".into(),
                created_at: 1_700_000_000_000,
                suggested_questions: Vec::new(),
                answer: empty_answer(),
            },
        )
        .unwrap();
        let retried = upsert_turn(
            store.conn_mut(),
            &request,
            Turn {
                id: "turn-1".into(),
                question: "问题".into(),
                mode: ResearchMode::General,
                source_ids: Some(vec!["p2".into()]),
                skill: None,
                skills_loaded: Vec::new(),
                steps: vec![],
                agent: true,
                status: STATUS_COMPLETED.into(),
                error: String::new(),
                created_at: 1_700_000_000_000,
                suggested_questions: Vec::new(),
                answer: answer("重跑成功"),
            },
        )
        .unwrap();
        assert_eq!(retried.turns.len(), 1);
        assert_eq!(retried.turns[0].status, STATUS_COMPLETED);
        assert_eq!(retried.turns[0].answer.text, "重跑成功");
    }
}
