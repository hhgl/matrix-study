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

/// Screenshot stored for a research turn (bytes live under the app data dir and
/// are re-sent when the turn is retried). Mirrors the chat attachment shape.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TurnImage {
    pub(crate) media_type: String,
    pub(crate) path: String,
    #[serde(default)]
    pub(crate) asset_url: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Turn {
    #[serde(default)]
    pub(crate) id: String,
    pub(crate) question: String,
    /// Screenshots attached to the question (vision models only).
    #[serde(default)]
    pub(crate) images: Vec<TurnImage>,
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
    /// Screenshots attached to this question (vision models only).
    #[serde(default)]
    pub(crate) images: Vec<crate::commands::ImageInput>,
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
    /// Generate a Studio artifact without appending to the research thread.
    #[serde(default)]
    pub(crate) studio: bool,
    /// Studio 任务的产物类型（report/mindmap/flashcards/quiz/deck/html），
    /// 检查点行用它支持重启后重建请求。旧前端不传时缺省为空。
    #[serde(default)]
    pub(crate) artifact_kind: Option<String>,
    /// Library (paper group) the conversation belongs to; empty = all documents.
    #[serde(default)]
    pub(crate) group_id: Option<String>,
    /// NotebookLM 单次确认：把本地长期记忆（≤3 条、≤1200 字）附到本次提问。
    /// 默认 false——远端默认不外发本地记忆（设计稿 §5.3）。
    #[serde(default)]
    pub(crate) attach_memory: bool,
}

fn default_agent() -> bool {
    true
}

const RECENT_TURNS: usize = 4;
const RESEARCH_SUMMARY_SYSTEM: &str = "你在压缩研究助手的早期对话。请把下面这段论文研读问答压缩成中文摘要，保留关键事实、结论、明确的原文来源 ID 和位置与尚未解决的问题；不要输出临时 [S数字] 编号；摘要控制在 1200 字以内，只输出摘要正文。";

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

/// Row stamp (updated_at) of a stored conversation, for optimistic CAS.
fn conversation_stamp(conn: &Connection, id: &str) -> Result<Option<i64>, String> {
    conn.query_row(
        "SELECT updated_at FROM research_conversations WHERE id = ?1",
        [id],
        |row| row.get(0),
    )
    .optional()
    .map_err(storage_error)
}

/// Commits a history fold only when the row still carries `expected_stamp` —
/// i.e. no concurrent turn landed since this run read the conversation.
/// Returns false (folding nothing) when the conversation moved on or is gone.
fn save_summary_if_unchanged(
    conn: &mut Connection,
    id: &str,
    expected_stamp: i64,
    summary: &str,
    upto: usize,
) -> Result<bool, String> {
    let payload: Option<String> = conn
        .query_row(
            "SELECT payload FROM research_conversations WHERE id = ?1 AND updated_at = ?2",
            params![id, expected_stamp],
            |row| row.get(0),
        )
        .optional()
        .map_err(storage_error)?;
    let Some(payload) = payload else { return Ok(false) };
    let mut conversation: Conversation = serde_json::from_str(&payload).map_err(storage_error)?;
    conversation.summary = summary.to_string();
    conversation.summary_upto = upto;
    let payload = serde_json::to_string(&conversation).map_err(storage_error)?;
    let changed = conn
        .execute(
            "UPDATE research_conversations SET payload = ?2,
                updated_at = (SELECT MAX(updated_at) + 1 FROM research_conversations)
             WHERE id = ?1 AND updated_at = ?3",
            params![id, payload, expected_stamp],
        )
        .map_err(storage_error)?;
    Ok(changed == 1)
}

fn complete_exchange(turn: &Turn) -> bool {
    turn.status == STATUS_COMPLETED && !turn.question.trim().is_empty() && !turn.answer.text.trim().is_empty()
}

fn eligible(turn: &Turn, sources: &[String]) -> bool {
    complete_exchange(turn) && turn.source_ids.as_ref().is_some_and(|ids| {
        !ids.is_empty() && ids.iter().all(|id| !id.trim().is_empty() && sources.contains(id))
    })
}

fn usable_summary(entry: &Conversation, sources: &[String]) -> bool {
    !entry.summary.trim().is_empty() && entry.summary_upto > 0
        && entry.turns.get(..entry.summary_upto).is_some_and(|prefix| {
            prefix.iter().all(|turn| eligible(turn, sources))
        })
}

fn without_local_labels(text: &str) -> String {
    crate::research::rewrite_source_labels(text, |_| "（旧引用未定位）".into())
}

fn historical_answer(turn: &Turn) -> String {
    crate::research::rewrite_source_labels(&turn.answer.text, |label| {
        let citation = turn.answer.citations.iter().find(|item| {
            item.label.eq_ignore_ascii_case(label)
                && !item.source_id.trim().is_empty()
                && turn.source_ids.as_ref().is_some_and(|ids| ids.contains(&item.source_id))
        });
        let Some(citation) = citation else { return "（旧引用未定位）".into() };
        let mut reference = format!("（历史来源：{}；ID：{}", citation.title, citation.source_id);
        if let Some(section) = &citation.section {
            reference.push_str(&format!("；章节：{section}"));
        }
        if let Some(page) = citation.page {
            reference.push_str(&format!("；页码：{page}"));
        }
        reference.push('）');
        without_local_labels(&reference)
    })
}

fn replay_history(conversation: Option<&Conversation>, sources: &[String]) -> (String, Vec<ResearchMessage>) {
    let (history_start, history_summary) = conversation
        .filter(|entry| usable_summary(entry, sources))
        .map(|entry| (entry.summary_upto, without_local_labels(&entry.summary)))
        .unwrap_or_default();
    let history = conversation
        .into_iter()
        .flat_map(|entry| {
            entry.turns[history_start.min(entry.turns.len())..]
                .iter()
                .rev()
                .filter(|turn| eligible(turn, sources))
                .take(RECENT_TURNS)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
        })
        .flat_map(|turn| {
            [
                ResearchMessage {
                    role: "user".into(),
                    content: without_local_labels(&turn.question),
                },
                ResearchMessage {
                    role: "assistant".into(),
                    content: historical_answer(turn),
                },
            ]
        })
        .collect();
    (history_summary, history)
}

/// Character mass the conversation's history would occupy if replayed in
/// full: summary, every eligible exchange and the new question. The actual
/// request only carries the recent window, so this measures how much detail
/// verbatim history is holding — the thing folding gives up. Cheap proxy for
/// the pressure check.
fn replay_chars(conversation: &Conversation, sources: &[String], question: &str) -> usize {
    let mut chars = conversation.summary.chars().count() + question.chars().count();
    for turn in &conversation.turns {
        if eligible(turn, sources) {
            chars += without_local_labels(&turn.question).chars().count()
                + historical_answer(turn).chars().count();
        }
    }
    chars
}

/// DSH-style trigger: fold on context pressure, never on turn count. A quiet
/// conversation with many short turns stays verbatim; a heavy one folds early.
fn should_fold_history(chars: usize, ratio: f64, input_cap: usize) -> bool {
    crate::context::should_compact(crate::context::pressure(
        crate::context::estimate_chars(chars, ratio),
        input_cap,
    ))
}

/// Ratio and input cap used to judge replay pressure, mirroring the agent
/// loop's request budget. No endpoint configured means "never fold here".
fn replay_budget(state: &AppState) -> (f64, usize) {
    match state.chat_endpoint() {
        Ok(endpoint) => {
            let window = state.context_window(&endpoint.base_url, &endpoint.model);
            let (input_cap, _) =
                crate::context::scene_limits(crate::context::Scene::Research, window);
            let ratio = state.chars_per_token_for(&endpoint.base_url, &endpoint.model);
            (ratio, input_cap)
        }
        Err(_) => (1.6, usize::MAX),
    }
}

fn fold_boundary(conversation: &Conversation, sources: &[String]) -> Option<usize> {
    if (conversation.summary_upto != 0 || !conversation.summary.is_empty())
        && !usable_summary(conversation, sources)
    {
        return None;
    }
    let (start, _) = conversation.turns.iter().enumerate().rev()
        .filter(|(_, turn)| eligible(turn, sources)).nth(RECENT_TURNS - 1)?;
    // A single prefix cursor cannot represent gaps. Never fold an ineligible
    // turn or advance past a failed request that may later be retried.
    (start > conversation.summary_upto
        && conversation.turns[..start].iter().all(|turn| eligible(turn, sources)))
        .then_some(start)
}

/// Fold turns outside the recent window into the conversation summary.
async fn compact_history(state: &AppState, conversation: &mut Conversation, sources: &[String]) -> Result<bool, String> {
    let Some(recent_start) = fold_boundary(conversation, sources) else {
        return Ok(false);
    };
    let mut transcript = String::new();
    if !conversation.summary.trim().is_empty() {
        transcript.push_str(&format!(
            "已有摘要：\n{}\n\n需要合并的早期轮次：\n",
            without_local_labels(conversation.summary.trim())
        ));
    }
    for turn in &conversation.turns[conversation.summary_upto..recent_start] {
        let answer: String = historical_answer(turn).chars().take(1500).collect();
        transcript.push_str(&format!("用户：{}\n助手：{answer}\n\n", without_local_labels(&turn.question)));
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
        images: Vec::new(),
        answer: empty_answer(),
    }
}

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_millis() as u64)
        .unwrap_or(0)
}

/// Writes request screenshots under `$APPDATA/attachments/research/<conversation>/`
/// and returns the metadata stored on the turn.
fn store_turn_images(
    state: &AppState,
    conversation_id: &str,
    images: &[crate::commands::ImageInput],
) -> Vec<TurnImage> {
    use base64::Engine as _;
    if images.is_empty() {
        return Vec::new();
    }
    let safe: String = conversation_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let safe = if safe.is_empty() {
        "conversation".to_string()
    } else {
        safe
    };
    let dir = state.attachments_dir().join("research").join(safe);
    if std::fs::create_dir_all(&dir).is_err() {
        return Vec::new();
    }
    let stamp = now_millis();
    let engine = base64::engine::general_purpose::STANDARD;
    let mut stored = Vec::new();
    for (i, img) in images.iter().enumerate() {
        let raw = img.data_base64.trim();
        let payload = raw.split_once(',').map(|(_, rest)| rest).unwrap_or(raw);
        let Ok(bytes) = engine.decode(payload) else { continue };
        let ext = if img.media_type.contains("jpeg") {
            "jpg"
        } else if img.media_type.contains("gif") {
            "gif"
        } else if img.media_type.contains("webp") {
            "webp"
        } else {
            "png"
        };
        let path = dir.join(format!("shot-{stamp}-{i}.{ext}"));
        if std::fs::write(&path, bytes).is_err() {
            continue;
        }
        let path = path.to_string_lossy().into_owned();
        let asset_url = Some(crate::imagegen::asset_url(std::path::Path::new(&path)));
        stored.push(TurnImage {
            media_type: img.media_type.clone(),
            path,
            asset_url,
        });
    }
    stored
}

/// Reloads stored screenshot bytes so a retried turn can resend them.
fn load_turn_images(images: &[TurnImage]) -> Vec<crate::commands::ImageInput> {
    use base64::Engine as _;
    images
        .iter()
        .filter_map(|img| {
            let bytes = std::fs::read(&img.path).ok()?;
            Some(crate::commands::ImageInput {
                media_type: img.media_type.clone(),
                data_base64: base64::engine::general_purpose::STANDARD.encode(bytes),
            })
        })
        .collect()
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
        for &index in &members[1..] {
            let older = &history[index];
            turns.extend(older.turns.iter().cloned());
            removed.push(older.id.clone());
        }
        turns.sort_by_key(|turn| turn.created_at);
        target.turns = turns;
        // The previous prefix no longer identifies the same turns after interleaving.
        target.summary.clear();
        target.summary_upto = 0;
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
    let conversation_stamp = conversation_stamp(state.open_store()?.conn(), &request.conversation_id)?.unwrap_or(0);
    // 已完成或正在运行的轮次直接返回；失败/中断的轮次用同一个 requestId 重跑并覆盖。
    if let Some(turn) = conversation
        .as_ref()
        .and_then(|entry| entry.turns.iter().find(|turn| !request.studio && turn.id == request.request_id))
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
    let existing_turn = conversation
        .as_ref()
        .and_then(|entry| entry.turns.iter().find(|turn| !request.studio && turn.id == request.request_id));
    let mut prompt_inputs = request.images.clone();
    if prompt_inputs.is_empty() {
        if let Some(turn) = existing_turn {
            prompt_inputs = load_turn_images(&turn.images);
        }
    }
    let stored_images = if request.images.is_empty() {
        existing_turn
            .map(|turn| turn.images.clone())
            .unwrap_or_default()
    } else {
        store_turn_images(state, &request.conversation_id, &request.images)
    };
    if !prompt_inputs.is_empty() {
        if binding.is_some() {
            return Err("NotebookLM 引擎不支持截图提问，请切换到 MatrixStudy 扩展分析后再发送。".into());
        }
        // Text-only research cannot read images — run the agent loop instead.
        request.agent = true;
    }
    let prompt_images: Vec<crate::llm::Image> = prompt_inputs
        .iter()
        .map(|image| crate::llm::Image {
            media_type: image.media_type.clone(),
            data_base64: image.data_base64.clone(),
        })
        .collect();

    // 压缩早期对话；压缩本身也是一步，会实时展示并计入最终步骤。
    let mut context_steps: Vec<crate::agent::AgentStep> = Vec::new();
    let mut compacted = conversation;
    if request.agent && !request.studio {
        if let Some(entry) = compacted.as_mut() {
            let (ratio, input_cap) = replay_budget(state);
            let chars = replay_chars(entry, &request.source_ids, &request.question);
            if should_fold_history(chars, ratio, input_cap) {
                let before = entry.summary_upto;
                let folded_summary = entry.summary.clone();
                if compact_history(state, entry, &request.source_ids).await.unwrap_or(false) {
                    // 版本校验提交：并发轮次落库则放弃本次折叠，按未折叠继续。
                    let persisted = save_summary_if_unchanged(
                        state.open_store()?.conn_mut(),
                        &entry.id,
                        conversation_stamp,
                        &entry.summary,
                        entry.summary_upto,
                    )
                    .unwrap_or(false);
                    if persisted {
                        let folded = entry.summary_upto - before;
                        let step = crate::agent::AgentStep {
                            kind: "context".into(),
                            name: "compact_history".into(),
                            input: String::new(),
                            summary: format!("将早期 {folded} 轮对话压缩为摘要"),
                        };
                        on_progress(progress_payload(request, &step));
                        context_steps.push(step);
                    } else {
                        entry.summary = folded_summary;
                        entry.summary_upto = before;
                    }
                }
            }
        }
    }

    // 先落一条「运行中」占位：应用中途退出时也能看到被中断的一轮。
    // Studio 任务走独立的检查点表（稳定任务 ID + 重建字段），轮次不进对话。
    if request.studio {
        let now = i64::try_from(now_millis()).unwrap_or(0);
        state
            .open_store()?
            .upsert_studio_task(&crate::studio::StudioTask {
                id: request.request_id.clone(),
                kind: request.artifact_kind.clone().unwrap_or_default(),
                mode: serde_json::to_value(request.mode)
                    .ok()
                    .and_then(|value| value.as_str().map(str::to_string))
                    .unwrap_or_default(),
                question: request.question.clone(),
                source_ids: request.source_ids.clone(),
                notebook_id: request
                    .notebook_id
                    .clone()
                    .or_else(|| request.group_id.clone())
                    .unwrap_or_default(),
                status: STATUS_RUNNING.into(),
                error: String::new(),
                created_at: now,
                updated_at: now,
            })?;
    } else {
        let mut placeholder = running_turn(request);
        placeholder.images = stored_images.clone();
        upsert_turn(state.open_store()?.conn_mut(), request, placeholder)?;
    }

    let (history_summary, history) = replay_history(compacted.as_ref(), &request.source_ids);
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

    // 统一记忆内核（设计稿 §5.2）：dispatch 前用 build_context 构造本轮
    // 记忆块；agent 与 evidence 路径共用同一批（授权、排序、预算一致）。
    // NotebookLM 远端默认不外发；用户单次确认（attach_memory）后才把
    // ≤3 条、≤1200 字的确认记忆拼到提问前（设计稿 §5.3）。
    let prefs = state.preferences();
    let memory_scene = if request.agent {
        Some(crate::memory::ContextScene::Research)
    } else {
        Some(crate::memory::ContextScene::Evidence)
    };
    let attach_notebooklm_memory = binding.is_some() && request.attach_memory;
    let memory_blocks = match memory_scene {
        None => Vec::new(),
        Some(scene) => {
            // 设计稿 §4.2：Research/Evidence 只允许 conversation + notebook +
            // 本轮 source ids + global；不带当前课程 scope（避免课程记忆漏进
            // 其它论文/专题的研究轮）。
            let store = state.open_store().map_err(|e| e.to_string())?;
            crate::memory::build_context(
                &store,
                &crate::memory::MemoryContextRequest {
                    scene,
                    conversation_id: Some(&request.conversation_id),
                    course_id: None,
                    notebook_id: topic.as_deref(),
                    source_ids: &request.source_ids,
                    query: &request.question,
                    include_global: true,
                    include_cross_session: prefs.cross_session_recall,
                    enabled: prefs.memories_enabled,
                    token_budget: 0,
                },
            )
            .unwrap_or_default()
        }
    };

    // NotebookLM 单次确认附加（设计稿 §5.3）：确认后拼 ≤3 条/1200 字，
    // 并以步骤日志记录开关与 memory ids；默认不外发。
    let mut memory_preface = String::new();
    let mut notebooklm_steps: Vec<crate::agent::AgentStep> = Vec::new();
    if attach_notebooklm_memory && !memory_blocks.is_empty() {
        let (preface, ids) = crate::memory::notebooklm_preface(&memory_blocks);
        if !preface.is_empty() {
            notebooklm_steps.push(crate::agent::AgentStep {
                kind: "context".into(),
                name: "attach_memory".into(),
                input: ids.join(","),
                summary: format!(
                    "已附加 {} 条长期记忆（共 {} 字）发送至 NotebookLM",
                    ids.len(),
                    preface.chars().count()
                ),
            });
            memory_preface = preface;
        }
    }

    let result: Result<
        (ResearchAnswer, Vec<crate::agent::AgentStep>, Vec<String>),
        (String, Vec<crate::agent::AgentStep>),
    > = if let Some(binding) = binding {
        crate::notebooklm::ask(state, binding, &request.question, &request.source_ids, &memory_preface)
            .await
            .map(|answer| (answer, notebooklm_steps.clone(), Vec::new()))
            .map_err(|message| {
                let mut steps = context_steps.clone();
                steps.extend(notebooklm_steps.clone());
                (message, steps)
            })
    } else if request.agent {
        let on_step = |step: &crate::agent::AgentStep| on_progress(progress_payload(request, step));
        crate::agent::answer_with_images(
            state,
            &request.question,
            request.source_ids.clone(),
            history,
            request.mode,
            notes,
            memory_blocks.clone(),
            request.skill.as_deref(),
            &request.conversation_id,
            request.notebook_id.as_deref(),
            (!history_summary.trim().is_empty()).then_some(history_summary.as_str()),
            !request.studio,
            &prompt_images,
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
            memory_blocks,
        )
        .await
        .map(|answer| (answer, Vec::new(), Vec::new()))
        .map_err(|message| (message, context_steps.clone()))
    };

    let (status, error, answer, mut steps, suggested_questions, skills_loaded) = match result {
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
            let suggested = if request.studio { Vec::new() } else {
                suggest_questions(state, request, &answer.text).await
            };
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

    // PR5 确定性记忆捕获（§7.1 首发策略）：主开关开启时解析「记住 / 纠正」
    // 等明确触发词并写入 conversation:{id} scope；普通问题零写入。
    if status == STATUS_COMPLETED {
        if let Ok(store) = state.open_store() {
            let scope = format!("conversation:{}", request.conversation_id);
            if let Some((action, memory)) = crate::memory::capture_explicit_memory(
                &store,
                &scope,
                &request.question,
                prefs.memories_enabled,
            ) {
                let step = crate::agent::AgentStep {
                    kind: "context".into(),
                    name: "capture_memory".into(),
                    input: memory.id.clone(),
                    summary: match action.as_str() {
                        "invalidated" => format!("已按纠正使记忆「{}」失效", memory.title),
                        _ => format!("已记住：{}", memory.title),
                    },
                };
                steps.push(step);
            }
            // PR6：完成的轮次交给候选抽取队列（偏好关闭 no-op）。
            crate::memory::enqueue_turn(
                &state,
                "research_turn",
                &request.conversation_id,
                &request.request_id,
                &request.question,
            );
        }
    }

    let turn = Turn {
        id: request.request_id.clone(),
        question: request.question.clone(),
        images: stored_images,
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
    if request.studio {
        let task_status = if turn.status == STATUS_COMPLETED {
            "completed"
        } else if turn.status == STATUS_INTERRUPTED {
            "interrupted"
        } else {
            "failed"
        };
        let _ = state
            .open_store()?
            .set_studio_task_status(&request.request_id, task_status, &turn.error);
        if turn.status != STATUS_COMPLETED {
            return Err(turn.error);
        }
        return Ok(Conversation {
            id: request.conversation_id.clone(),
            title: String::new(),
            notebook_id: request.notebook_id.clone(),
            source_ids: request.source_ids.clone(),
            turns: vec![turn],
            summary: String::new(),
            summary_upto: 0,
            group_id: request.group_id.clone(),
        });
    }
    upsert_turn(state.open_store()?.conn_mut(), request, turn)
}

#[tauri::command]
pub(crate) async fn ask_research(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    mut request: ResearchRequest,
) -> Result<Conversation, String> {
    let emitter = app.clone();
    let conversation =
        run_turn(&state, &mut request, &move |payload| {
            let _ = emitter.emit(PROGRESS_EVENT, payload);
        })
        .await?;
    // PR6：本轮可能已入队；唤醒后台 worker（空队列时立即空转返回）。
    if state.preferences().candidate_extraction_enabled {
        crate::memory::spawn_extraction_worker(app.clone());
    }
    Ok(conversation)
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

    #[test]
    fn attach_memory_defaults_off_and_parses_explicit_true() {
        let base = serde_json::json!({
            "conversationId": "c", "requestId": "r", "question": "q",
            "sourceIds": ["p2"], "notebooklm": {"notebookId": "n", "sources": {}}
        });
        let request: ResearchRequest = serde_json::from_value(base).unwrap();
        assert!(!request.attach_memory);
        let request: ResearchRequest = serde_json::from_value(serde_json::json!({
            "conversationId": "c", "requestId": "r", "question": "q",
            "sourceIds": ["p2"], "attachMemory": true
        })).unwrap();
        assert!(request.attach_memory);
    }

    #[test]
    fn research_images_default_empty_and_parse_camel_case() {
        let request: ResearchRequest = serde_json::from_value(serde_json::json!({
            "conversationId": "c", "requestId": "r", "question": "q", "sourceIds": ["p2"]
        })).unwrap();
        assert!(request.images.is_empty());
        let request: ResearchRequest = serde_json::from_value(serde_json::json!({
            "conversationId": "c", "requestId": "r", "question": "q", "sourceIds": ["p2"],
            "images": [{"mediaType": "image/png", "dataBase64": "YWJj"}]
        })).unwrap();
        assert_eq!(request.images.len(), 1);
        assert_eq!(request.images[0].media_type, "image/png");
        let turn: Turn = serde_json::from_value(serde_json::json!({
            "id": "t", "question": "q", "text": "a", "citations": [], "unavailable": [],
            "images": [{"mediaType": "image/png", "path": "/tmp/a.png", "assetUrl": "asset://localhost/x"}]
        })).unwrap();
        assert_eq!(turn.images[0].asset_url.as_deref(), Some("asset://localhost/x"));
        let legacy: Turn = serde_json::from_value(serde_json::json!({
            "id": "t", "question": "q", "text": "a", "citations": [], "unavailable": []
        })).unwrap();
        assert!(legacy.images.is_empty());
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
            images: Vec::new(),
            source_ids: vec!["p2".into()],
            mode: ResearchMode::General,
            notebooklm: None,
            skill: None,
            group_id: None,
            agent: false,
            studio: false,
            artifact_kind: None,
            attach_memory: false,
        }
    }

    #[test]
    fn summary_persist_requires_an_unchanged_conversation_stamp() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(&dir.path().join("test.db")).unwrap();
        let req = request("q0", "t0");
        let mut turn = running_turn(&req);
        turn.status = STATUS_COMPLETED.into();
        let entry = upsert_turn(store.conn_mut(), &req, turn).unwrap();
        let stamp = conversation_stamp(store.conn(), "b").unwrap().unwrap();
        // A concurrent writer advances the row before our summary lands.
        let mut concurrent = entry.clone();
        concurrent.title = "并发修改".into();
        save(store.conn_mut(), &concurrent).unwrap();
        assert!(!save_summary_if_unchanged(store.conn_mut(), "b", stamp, "过期摘要", 1).unwrap());
        let stored = read(store.conn(), "b").unwrap().unwrap();
        assert_eq!(stored.title, "并发修改");
        assert!(stored.summary.is_empty(), "stale summary must not land");
        // With a fresh stamp the fold commits and bumps the row again.
        let fresh = conversation_stamp(store.conn(), "b").unwrap().unwrap();
        assert!(fresh > stamp);
        assert!(save_summary_if_unchanged(store.conn_mut(), "b", fresh, "摘要", 1).unwrap());
        let stored = read(store.conn(), "b").unwrap().unwrap();
        assert_eq!(stored.summary, "摘要");
        assert_eq!(stored.summary_upto, 1);
        // Unknown conversation: nothing to commit.
        assert!(!save_summary_if_unchanged(store.conn_mut(), "ghost", 1, "s", 0).unwrap());
    }

    #[test]
    fn history_folding_triggers_on_pressure_not_turn_count() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(&dir.path().join("test.db")).unwrap();
        let mut saved = None;
        for index in 0..6 {
            let req = request(&format!("q{index}"), &format!("t{index}"));
            let mut turn = running_turn(&req);
            turn.status = STATUS_COMPLETED.into();
            turn.answer.text = "短回答".into();
            saved = Some(upsert_turn(store.conn_mut(), &req, turn).unwrap());
        }
        let entry = saved.as_ref().unwrap();
        let (input_cap, _) =
            crate::context::scene_limits(crate::context::Scene::Research, crate::context::DEFAULT_WINDOW);
        // Six short exchanges stay verbatim: below the pressure threshold even
        // though the old turn-count rule (>RECENT_TURNS) would have folded.
        let quiet = replay_chars(entry, &["p2".into()], "新问题");
        assert!(!should_fold_history(quiet, 1.6, input_cap));
        // One heavy exchange crosses the threshold and must fold.
        let mut heavy = entry.clone();
        heavy.turns[0].answer.text = "长".repeat(60_000);
        let chars = replay_chars(&heavy, &["p2".into()], "新问题");
        assert!(should_fold_history(chars, 1.6, input_cap));
    }

    #[test]
    fn replay_keeps_four_complete_exchanges_despite_unfinished_attempts() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(&dir.path().join("test.db")).unwrap();
        let mut saved = None;
        for (index, status) in [STATUS_COMPLETED, STATUS_COMPLETED, STATUS_FAILED,
            STATUS_INTERRUPTED, STATUS_COMPLETED, STATUS_RUNNING, STATUS_COMPLETED].iter().enumerate() {
            let req = request(&format!("q{index}"), &format!("t{index}"));
            let mut turn = running_turn(&req);
            turn.status = status.to_string();
            turn.answer.text = format!("a{index}");
            saved = Some(upsert_turn(store.conn_mut(), &req, turn).unwrap());
        }
        assert_eq!(fold_boundary(saved.as_ref().unwrap(), &["p2".into()]), None);
        let (_, messages) = replay_history(saved.as_ref(), &["p2".into()]);
        let texts: Vec<_> = messages.iter().map(|m| m.content.as_str()).collect();
        assert_eq!(texts, ["q0", "a0", "q1", "a1", "q4", "a4", "q6", "a6"]);
    }

    #[test]
    fn replay_drops_mixed_summary_and_recovers_allowed_originals() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(&dir.path().join("test.db")).unwrap();
        let req = request("allowed", "first");
        let mut turn = running_turn(&req);
        turn.status = STATUS_COMPLETED.into();
        turn.answer.text = "original".into();
        let mut entry = upsert_turn(store.conn_mut(), &req, turn.clone()).unwrap();
        turn.source_ids = Some(vec!["p1".into(), "p2".into()]);
        turn.id = "second".into();
        entry.turns.push(turn);
        let mut mixed = entry.clone();
        mixed.turns.extend(vec![entry.turns[0].clone(); 4]);
        assert_eq!(fold_boundary(&mixed, &req.source_ids), None);
        entry.summary = "mixed".into();
        entry.summary_upto = 2;
        let (summary, history) = replay_history(Some(&entry), &req.source_ids);
        assert!(summary.is_empty());
        assert_eq!(history.len(), 2);
        assert_eq!(history[1].content, "original");
    }

    #[test]
    fn replay_does_not_reinterpret_old_source_labels_when_selection_order_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(&dir.path().join("test.db")).unwrap();
        let mut req = request("引用哪篇？", "citation");
        req.source_ids = vec!["a".into(), "b".into()];
        let mut turn = running_turn(&req);
        turn.status = STATUS_COMPLETED.into();
        turn.answer.text = "结果 [s1]；另一个 [S99]。".into();
        turn.answer.citations.push(crate::research::ResearchSource {
            label: "S1".into(), source_id: "a".into(), title: "论文甲".into(),
            page: Some(7), section: Some("3.2".into()), excerpt: String::new(),
        });
        let mut entry = upsert_turn(store.conn_mut(), &req, turn.clone()).unwrap();
        let reversed = ["b".into(), "a".into()];
        let (_, messages) = replay_history(Some(&entry), &reversed);
        assert!(messages[1].content.contains("论文甲"));
        assert!(messages[1].content.contains("ID：a；章节：3.2；页码：7"));
        assert!(messages[1].content.contains("旧引用未定位"));
        assert!(!messages[1].content.to_ascii_uppercase().contains("[S"));
        assert_eq!(entry.turns[0].answer.text, turn.answer.text);
        entry.summary = "旧摘要 [S1]".into();
        entry.summary_upto = 1;
        let (summary, _) = replay_history(Some(&entry), &reversed);
        assert!(!summary.contains("[S1]"));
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
                    images: Vec::new(),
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
                images: Vec::new(),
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
        newer.summary_upto = 1;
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
            images: Vec::new(),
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
        assert_eq!(g1.summary_upto, 0);
        assert!(g1.summary.is_empty());
        assert_eq!(history.iter().find(|c| c.id == "conv-other").unwrap().summary_upto, 1);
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
                images: Vec::new(),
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
                images: Vec::new(),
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
                images: Vec::new(),
                answer: answer("重跑成功"),
            },
        )
        .unwrap();
        assert_eq!(retried.turns.len(), 1);
        assert_eq!(retried.turns[0].status, STATUS_COMPLETED);
        assert_eq!(retried.turns[0].answer.text, "重跑成功");
    }
}
