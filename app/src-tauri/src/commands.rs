//! Tauri command entry points. Thin wrappers over [`crate::service::AppState`].
//!
//! All real logic lives in `service.rs` so it can be unit-tested without a
//! running WebView. These functions handle argument conversion, managed state,
//! and emitting streaming chat events.

use crate::config::LlmConfig;
use crate::llm::{self, ChatEndpoint, ChatInput, Image, SseEvent};
use crate::paths::AssetKind;
use crate::service::AppState;
use crate::settings::ManualOverride;
use serde::Deserialize;
use tauri::{AppHandle, Emitter, Manager, State};

/// Default media root (videos + PDF). Can be overridden with the
/// `MATRIX_STUDY_MEDIA_DIR` environment variable for development.
/// Where the built-in course lives on a fresh install.
///
/// The original build hard-coded the author's media folder, so a clone on any
/// other machine started with a course pointing at a path that does not exist.
/// Fall back to `<app data>/media` and an empty "我的课程" that the user
/// replaces through 「＋ 添加课程…」.
fn default_course_dir(app_data_dir: &std::path::Path) -> (std::path::PathBuf, String) {
    if let Ok(dir) = std::env::var("MATRIX_STUDY_MEDIA_DIR") {
        return (std::path::PathBuf::from(dir), "我的课程".to_string());
    }
    if let Some(dev) = dirs::video_dir().map(|v| v.join("MatrixTheory-Bilibili")) {
        if dev.is_dir() {
            return (dev, "工程矩阵理论".to_string());
        }
    }
    let fallback = app_data_dir.join("media");
    let _ = std::fs::create_dir_all(&fallback);
    (fallback, "我的课程".to_string())
}

fn parse_kind(kind: &str) -> Result<AssetKind, String> {
    match kind {
        "pdf" => Ok(AssetKind::Pdf),
        "video" => Ok(AssetKind::Video),
        "transcript" => Ok(AssetKind::Transcript),
        "derivation" => Ok(AssetKind::Derivation),
        "formula" => Ok(AssetKind::Formula),
        "spec-media" => Ok(AssetKind::SpecMedia),
        "reader" => Ok(AssetKind::Reader),
        other => Err(format!("unknown asset kind: {other}")),
    }
}

#[tauri::command]
pub fn load_index(
    state: State<'_, AppState>,
    course_id: Option<String>,
) -> Result<crate::models::Index, String> {
    match course_id {
        Some(id) => crate::courses::load_index(&state.course_by_id(&id)?),
        None => state.load_index(),
    }
}

#[tauri::command]
pub fn resolve_asset(
    state: State<'_, AppState>,
    kind: String,
    filename: String,
) -> Result<String, String> {
    let asset_kind = parse_kind(&kind)?;
    // Videos must be served over HTTP (not the asset:// custom scheme):
    // WKWebView's media pipeline fails on large files over custom schemes.
    // See tauri issues #3725, #7355, #6375.
    if asset_kind == AssetKind::Video && state.media_base_url().is_some() {
        return state.media_server_url(&filename);
    }
    let path = state.resolve_asset(&filename, asset_kind)?;
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
pub fn get_transcript_window(
    state: State<'_, AppState>,
    episode_id: String,
    center_sec: f64,
    before_sec: f64,
    after_sec: f64,
) -> Result<String, String> {
    state.transcript_window(&episode_id, center_sec, before_sec, after_sec)
}

#[tauri::command]
pub fn get_llm_config(state: State<'_, AppState>) -> Result<LlmConfig, String> {
    state.llm_config()
}

#[tauri::command]
pub fn reload_llm_config(state: State<'_, AppState>) -> Result<LlmConfig, String> {
    state.reload_llm_config()
}

#[tauri::command]
pub fn save_manual_override(
    state: State<'_, AppState>,
    override_cfg: ManualOverride,
) -> Result<LlmConfig, String> {
    state.save_manual_override(&override_cfg)
}

/// Subtitle lines for an episode (used by the video subtitle overlay).
#[tauri::command]
pub fn load_transcript_lines(
    state: State<'_, AppState>,
    episode_id: String,
    lang: Option<String>,
) -> Result<Vec<crate::transcript::Line>, String> {
    state.load_transcript_lines(&episode_id, lang.as_deref())
}

/// Probes the given override (or the currently-resolved provider) with a tiny
/// request, so a bad key/URL is caught in settings instead of during a chat.
#[tauri::command]
pub async fn test_llm_connection(
    state: State<'_, AppState>,
    override_cfg: Option<crate::settings::ManualOverride>,
) -> Result<String, String> {
    let target = state.connection_target(override_cfg)?;
    let ep = ChatEndpoint {
        base_url: target.base_url,
        auth_token: target.auth_token,
        model: target.model,
        system: state.system_prompt(),
        vision: false,
        protocol: target.protocol,
    };
    let started = std::time::Instant::now();
    let info = llm::ping(&ep).await?;
    Ok(format!("{info} · {} ms", started.elapsed().as_millis()))
}

/// Analyses one captured video frame into a structured derivation.
#[tauri::command]
pub async fn analyze_frame(
    state: State<'_, AppState>,
    course_id: String,
    episode_id: String,
    video_time: f64,
    image_base64: String,
    previous_image_base64: Option<String>,
    cropped: Option<bool>,
) -> Result<crate::derivation::Derivation, String> {
    let png = crate::derivation::decode_base64(&image_base64)?;
    let previous = match previous_image_base64 {
        Some(encoded) if !encoded.is_empty() => Some(crate::derivation::decode_base64(&encoded)?),
        _ => None,
    };
    state
        .analyze_frame(
            &course_id,
            &episode_id,
            video_time,
            &png,
            previous.as_deref(),
            cropped.unwrap_or(false),
        )
        .await
}

/// Interprets a figure cropped out of the current paper/PDF page.
#[tauri::command]
pub async fn analyze_figure(
    state: State<'_, AppState>,
    course_id: String,
    pdf_page: i64,
    image_base64: String,
) -> Result<crate::derivation::Derivation, String> {
    let png = crate::derivation::decode_base64(&image_base64)?;
    state.analyze_figure(&course_id, pdf_page, &png).await
}

/// Explains a formula cropped out of the current page, at a chosen depth level.
#[tauri::command]
pub async fn explain_formula(
    state: State<'_, AppState>,
    course_id: String,
    pdf_page: i64,
    image_base64: String,
    context_text: Option<String>,
    level: Option<String>,
    force: Option<bool>,
) -> Result<crate::formula::FormulaExplanation, String> {
    let png = crate::derivation::decode_base64(&image_base64)?;
    state
        .explain_formula(
            &course_id,
            pdf_page,
            &png,
            context_text.as_deref().unwrap_or(""),
            level.as_deref().unwrap_or("intuition"),
            force.unwrap_or(false),
        )
        .await
}

#[tauri::command]
pub fn list_formulas(
    state: State<'_, AppState>,
    course_id: Option<String>,
    limit: Option<u32>,
) -> Result<Vec<crate::formula::FormulaExplanation>, String> {
    let course_id = course_id.unwrap_or_else(|| state.course().id.clone());
    let limit = limit.unwrap_or(100).clamp(1, 500) as usize;
    state.open_store()?.list_formulas(&course_id, limit)
}

#[tauri::command]
pub fn delete_formula(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.open_store()?.delete_formula(&id)?;
    Ok(())
}

/// Structured overview of a paper (cached; `force` regenerates it).
#[tauri::command]
pub async fn paper_insights(
    state: State<'_, AppState>,
    course_id: Option<String>,
    force: Option<bool>,
) -> Result<crate::paper::PaperSummary, String> {
    let course_id = course_id.unwrap_or_else(|| state.course().id.clone());
    state
        .paper_insights(&course_id, force.unwrap_or(false))
        .await
}

/// Mines classic hard sentences for English learning (idempotent per course).
#[tauri::command]
pub async fn mine_sentences(
    state: State<'_, AppState>,
    course_id: Option<String>,
    max: Option<usize>,
) -> Result<Vec<crate::mine::MinedSentence>, String> {
    let course_id = course_id.unwrap_or_else(|| state.course().id.clone());
    state.mine_sentences(&course_id, max.unwrap_or(8)).await
}

#[tauri::command]
pub fn list_mined_sentences(
    state: State<'_, AppState>,
    course_id: Option<String>,
) -> Result<Vec<crate::mine::MinedSentence>, String> {
    let course_id = course_id.unwrap_or_else(|| state.course().id.clone());
    state.list_mined_sentences(&course_id)
}

#[tauri::command]
pub fn set_mined_status(
    state: State<'_, AppState>,
    id: String,
    status: String,
) -> Result<(), String> {
    state.set_mined_status(&id, &status)
}

#[tauri::command]
pub async fn read_mined_sentence(
    state: State<'_, AppState>,
    id: String,
) -> Result<crate::annotation::CloseReading, String> {
    state.read_mined_sentence(&id).await
}

/// 16-section reading card of a paper (cached; `force` regenerates it).
#[tauri::command]
pub async fn paper_card(
    state: State<'_, AppState>,
    course_id: Option<String>,
    force: Option<bool>,
) -> Result<crate::card::PaperCard, String> {
    let course_id = course_id.unwrap_or_else(|| state.course().id.clone());
    state
        .paper_card(&course_id, force.unwrap_or(false))
        .await
}

/// Loads the cached whole-paper bilingual reader, if one has been generated.
#[tauri::command]
pub fn load_reader(
    state: State<'_, AppState>,
    course_id: Option<String>,
) -> Result<Option<crate::reader::ReaderBundle>, String> {
    let course_id = course_id.unwrap_or_else(|| state.course().id.clone());
    state.load_reader(&course_id)
}

/// Generates (or reuses) the whole-paper bilingual reader. Progress events
/// flow through the channel: `prepare` → `translate` → `save` → `done`.
#[tauri::command]
pub async fn generate_reader(
    state: State<'_, AppState>,
    course_id: Option<String>,
    force: Option<bool>,
    on_event: tauri::ipc::Channel<crate::reader::ReaderEvent>,
) -> Result<crate::reader::ReaderBundle, String> {
    let course_id = course_id.unwrap_or_else(|| state.course().id.clone());
    state
        .generate_reader(&course_id, force.unwrap_or(false), move |event| {
            let _ = on_event.send(event);
        })
        .await
}

/// Copies paper.md / source_map.json / translation_notes.md / assets/ to `dir`.
#[tauri::command]
pub fn export_reader(
    state: State<'_, AppState>,
    course_id: Option<String>,
    dir: String,
) -> Result<usize, String> {
    let course_id = course_id.unwrap_or_else(|| state.course().id.clone());
    state.export_reader(&course_id, &dir)
}

#[tauri::command]
pub fn list_derivations(
    state: State<'_, AppState>,
    course_id: Option<String>,
    limit: Option<u32>,
) -> Result<Vec<crate::derivation::Derivation>, String> {
    let course_id = course_id.unwrap_or_else(|| state.course().id.clone());
    let limit = limit.unwrap_or(200).clamp(1, 1000) as usize;
    state.open_store()?.list_derivations(&course_id, limit)
}

#[tauri::command]
pub fn delete_derivation(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let mut store = state.open_store()?;
    store.delete_derivation(&id)?;
    Ok(())
}

/// Frontend payload for a chat turn. Mirrors the public (camelCase) shape.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatRequest {
    pub question: String,
    /// Whether to quote course material in this turn (UI toggle; default on).
    #[serde(default = "default_true")]
    pub use_retrieval: bool,
    /// Existing conversation to continue; `None` starts a new session.
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub transcript_context: Option<String>,
    /// Live playhead (episode + seconds) so retrieval and the transcript
    /// header follow the video the student is actually watching.
    #[serde(default)]
    pub playback: Option<PlaybackContext>,
    /// Current PDF page of an open paper, for the reading header and
    /// page-biased retrieval. Ignored outside paper courses.
    #[serde(default)]
    pub paper: Option<PaperPosition>,
    #[serde(default)]
    pub images: Vec<ImageInput>,
    #[serde(default)]
    pub attachment_ref: Option<AttachmentRef>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperPosition {
    pub page: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackContext {
    pub episode_id: String,
    pub position_sec: f64,
}

#[derive(Debug, Deserialize)]
pub struct AttachmentRef {
    seq: i64,
    index: usize,
}

#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageInput {
    pub media_type: String,
    pub data_base64: String,
}

impl From<ImageInput> for Image {
    fn from(i: ImageInput) -> Self {
        Image {
            media_type: i.media_type,
            data_base64: i.data_base64,
        }
    }
}

/// Frontend view of a stored conversation, used to restore the chat panel on
/// startup. `session_id: None` means "no conversation yet".
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub session_id: Option<String>,
    pub title: String,
    pub messages: Vec<MessageView>,
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageView {
    pub seq: i64,
    pub role: String,
    pub content: String,
    /// Screenshots attached to a user turn, restored from `images_json`.
    #[serde(default)]
    pub images: Vec<AttachmentView>,
}

/// One restored attachment: where the file lives and how the webview may
/// reference it (`asset://` URL, pre-encoded).
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentView {
    pub media_type: String,
    pub path: Option<String>,
    pub asset_url: Option<String>,
}

/// What gets persisted in `images_json` after the bytes are saved to disk.
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredAttachment {
    pub media_type: String,
    pub path: String,
}

/// Decodes a frontend image payload (`data:` URL prefix optional) and writes
/// it under `$APPDATA/attachments/<session>/`, returning the `images_json`
/// blob for `append_message`. Best-effort: `None` means "record nothing"
/// rather than failing the turn.
fn save_attachments(
    state: &AppState,
    session_id: &str,
    images: &[ImageInput],
) -> Option<String> {
    use base64::Engine as _;
    if images.is_empty() {
        return None;
    }
    let dir = state.attachments_dir().join(session_id);
    std::fs::create_dir_all(&dir).ok()?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let engine = base64::engine::general_purpose::STANDARD;
    let mut stored = Vec::new();
    for (i, img) in images.iter().enumerate() {
        let raw = img.data_base64.trim();
        let payload = raw.split_once(",").map(|(_, rest)| rest).unwrap_or(raw);
        let bytes = engine.decode(payload).ok()?;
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
        std::fs::write(&path, bytes).ok()?;
        stored.push(StoredAttachment {
            media_type: img.media_type.clone(),
            path: path.to_string_lossy().into_owned(),
        });
    }
    serde_json::to_string(&stored).ok()
}

/// Parses `images_json` for restore. Two shapes exist on disk: the current
/// `[{"mediaType":…,"path":…}]` and the legacy names-only `["image/png"]`.
fn parse_attachments(images_json: Option<&str>) -> Vec<AttachmentView> {
    let Some(raw) = images_json else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|item| match item {
                    serde_json::Value::String(media) => AttachmentView {
                        media_type: media.clone(),
                        path: None,
                        asset_url: None,
                    },
                    other => AttachmentView {
                        media_type: other
                            .get("mediaType")
                            .and_then(|v| v.as_str())
                            .unwrap_or("image/png")
                            .to_string(),
                        path: other
                            .get("path")
                            .and_then(|v| v.as_str())
                            .map(str::to_string),
                        asset_url: None,
                    },
                })
                .map(|mut view| {
                    if let Some(path) = view.path.as_deref() {
                        view.asset_url =
                            Some(crate::imagegen::asset_url(std::path::Path::new(path)));
                    }
                    view
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Loads the conversation to restore: `session_id` when given (and known),
/// otherwise the most recently touched session.
fn load_session_view(state: &AppState, session_id: Option<&str>) -> Result<SessionView, String> {
    let store = state.open_store()?;
    let session = match session_id {
        Some(id) => store.session(id, &state.course().id)?,
        None => store.latest_session(&state.course().id)?,
    };
    let Some(session) = session else {
        return Ok(SessionView {
            session_id: None,
            title: String::new(),
            messages: Vec::new(),
        });
    };
    let messages = store
        .load_messages(&session.id)?
        .into_iter()
        .map(|m| MessageView {
            seq: m.seq,
            role: m.role,
            content: m.content,
            images: parse_attachments(m.images_json.as_deref()),
        })
        .collect();
    Ok(SessionView {
        session_id: Some(session.id),
        title: session.title,
        messages,
    })
}

/// Everything the model picker can switch to. Grouped by `providerId` in the UI.
#[tauri::command]
pub fn list_models(
    state: State<'_, AppState>,
) -> Result<Vec<crate::catalog::ModelOption>, String> {
    state.list_models()
}

/// Persists the user's model choice (or clears it with `null`). The change
/// applies from the next request; the returned config is the new active one.
#[tauri::command]
pub fn select_model(
    state: State<'_, AppState>,
    selection: Option<crate::settings::ModelSelection>,
) -> Result<crate::config::LlmConfig, String> {
    state.select_model(selection)
}

/// Configured MCP servers (`mcp.json`).
#[tauri::command]
pub fn mcp_list_servers(state: State<'_, AppState>) -> crate::mcp::McpConfig {
    state.mcp_config()
}

/// Adds or replaces one MCP server; returns the new server list.
#[tauri::command]
pub fn mcp_upsert_server(
    state: State<'_, AppState>,
    server: crate::mcp::McpServerConfig,
) -> Result<crate::mcp::McpConfig, String> {
    state.mcp_upsert_server(server)
}

/// Removes one MCP server by name; returns the new server list.
#[tauri::command]
pub fn mcp_remove_server(
    state: State<'_, AppState>,
    name: String,
) -> Result<crate::mcp::McpConfig, String> {
    state.mcp_remove_server(&name)
}

/// Tools advertised by one MCP server (spawn → initialize → tools/list).
#[tauri::command]
pub async fn mcp_list_tools(
    state: State<'_, AppState>,
    name: String,
) -> Result<Vec<crate::mcp::McpTool>, String> {
    state.mcp_list_tools(&name).await
}

/// Calls one tool on one MCP server.
#[tauri::command]
pub async fn mcp_call_tool(
    state: State<'_, AppState>,
    name: String,
    tool: String,
    args: serde_json::Value,
) -> Result<crate::mcp::McpToolResult, String> {
    state.mcp_call_tool(&name, &tool, args).await
}

/// Current image-generation settings (MaiziAI-compatible). The panel prefills
/// from this; the key round-trips to the webview, same as manual override.
#[tauri::command]
pub fn get_image_gen_config(state: State<'_, AppState>) -> crate::settings::ImageGenConfig {
    state.image_gen_config()
}

#[tauri::command]
pub fn get_user_preferences(state: State<'_, AppState>) -> crate::settings::UserPreferences {
    state.preferences()
}

#[tauri::command]
pub fn set_cross_session_recall(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<crate::settings::UserPreferences, String> {
    state.set_cross_session_recall(enabled)
}

/// PR6 候选自动提取试点开关：关闭时取消排队/重试中的任务。
#[tauri::command]
pub fn set_candidate_extraction_enabled(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<crate::settings::UserPreferences, String> {
    state.set_candidate_extraction_enabled(enabled)
}

/// PR6 审核队列列表（设置页/调试用）：候选本体走 agent_memories 的 pending 组。
#[tauri::command]
pub fn list_memory_jobs(state: State<'_, AppState>) -> Result<Vec<crate::store::MemoryJobRow>, String> {
    let store = state.open_store()?;
    store.memory_jobs()
}

/// PR6 重试一条失败/取消的任务：置回 queued 并唤醒 worker。
#[tauri::command]
pub fn retry_memory_job(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<bool, String> {
    let requeued = state.open_store()?.requeue_memory_job(&id)?;
    if requeued {
        crate::memory::spawn_extraction_worker(app);
    }
    Ok(requeued)
}

/// Saves image-generation settings. An empty key disables the feature in
/// chat: markers are replaced with a hint instead of an API call.
#[tauri::command]
pub fn save_image_gen_config(
    state: State<'_, AppState>,
    config: crate::settings::ImageGenConfig,
) -> Result<(), String> {
    state.save_image_gen_config(&config)
}

/// Every registered LLM prompt with its effective text (override or default).
#[tauri::command]
pub fn list_prompts(state: State<'_, AppState>) -> Vec<crate::prompts::PromptView> {
    state.list_prompts()
}

/// Overrides one prompt (`null` or blank reverts to the built-in default).
/// The change applies from the next request.
#[tauri::command]
pub fn save_prompt(
    state: State<'_, AppState>,
    key: String,
    value: Option<String>,
) -> Result<(), String> {
    state.set_prompt(&key, value.as_deref())
}

/// Commands the Tauri layer calls to restore the chat panel after a restart.
#[tauri::command]
pub fn load_latest_session(
    state: State<'_, AppState>,
    session_id: Option<String>,
) -> Result<SessionView, String> {
    load_session_view(&state, session_id.as_deref())
}

/// One course passage the answer can be traced back to.
#[derive(Debug, serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Citation {
    pub episode_id: String,
    pub t_start: f64,
    pub section: Option<String>,
    pub pdf_page: Option<i64>,
    pub snippet: String,
}

impl From<&crate::retrieval::SearchHit> for Citation {
    fn from(hit: &crate::retrieval::SearchHit) -> Self {
        Citation {
            episode_id: hit.chunk.episode_id.clone(),
            t_start: hit.chunk.t_start,
            section: hit.chunk.section.clone(),
            pdf_page: hit.chunk.pdf_page,
            snippet: hit.snippet.clone(),
        }
    }
}

/// Events emitted to the frontend over the chat channel.
#[derive(serde::Serialize, Clone)]
#[serde(tag = "type", rename_all = "camelCase")]
enum ChatEvent {
    Chunk { text: String },
    /// The answer was cut off by the model's output-token limit.
    Truncated,
    /// Chat is rotating to another provider because the current one errored.
    /// Always paired with either a subsequent `Chunk` (the retry succeeded)
    /// or a terminal `Error` (the retry also failed).
    #[serde(rename_all = "camelCase")]
    Switched { provider_name: String, model: String },
    /// Course passages quoted to the model for this turn; the UI renders them
    /// as chips that jump back to the video/PDF location.
    #[serde(rename_all = "camelCase")]
    Citations { citations: Vec<Citation> },
    /// A new conversation was created (or the existing one resumed); the UI
    /// stores this id and sends it back on the next turn.
    #[serde(rename_all = "camelCase")]
    SessionStarted { session_id: String, user_seq: i64 },
    /// A finished generated image, ready to splice into the answer.
    /// `markdown` replaces the `[[GEN_IMAGE: ...]]` marker in the bubble
    /// and is what gets persisted, so it renders after a restart.
    #[serde(rename_all = "camelCase")]
    Image { markdown: String },
    /// Local request-budget estimate for the turn just fitted: approximate
    /// input tokens and the per-request caps for this endpoint.
    #[serde(rename_all = "camelCase")]
    Budget { used: usize, input_cap: usize, output_cap: usize },
    Done,
    Error { message: String },
}

/// Surfaces a frontend (WebView) message into the Rust terminal log so runtime
/// issues can be diagnosed without opening devtools. `kind` is an arbitrary
/// tag ("error", "trace", "resource", ...).
#[tauri::command]
pub fn log_frontend(kind: String, message: String, stack: Option<String>) {
    eprintln!("[frontend:{kind}] {message}");
    if let Some(s) = stack {
        if !s.trim().is_empty() {
            eprintln!("{s}");
        }
    }
}

/// Backwards-compatible alias for error logging.
#[tauri::command]
pub fn log_frontend_error(kind: String, message: String, stack: Option<String>) {
    log_frontend(kind, message, stack);
}

/// How much stored conversation is replayed to the model each turn.
/// ~12k Chinese chars ≈ 7–8k tokens, leaving room for the system prompt,
/// retrieval (P2) and the answer inside a 24k budget.
/// How many course passages to quote per question.
const RETRIEVAL_TOP_K: usize = 5;

fn default_true() -> bool {
    true
}

fn session_title(question: &str) -> String {
    let title: String = question.chars().take(40).collect();
    let title = title.trim().to_string();
    if title.is_empty() {
        "新的对话".to_string()
    } else {
        title
    }
}

/// Resolves the conversation, trims the stored history to the prompt budget and
/// records the user turn *before* any network call — a failed answer must not
/// lose the question. Extracted from the command so it is unit-testable.
fn referenced_image(
    state: &AppState, store: &crate::store::SessionStore, session_id: &str, reference: &AttachmentRef,
) -> Result<Image, String> {
    use base64::Engine as _;
    use std::io::Read as _;
    const MAX_BYTES: u64 = 8 * 1024 * 1024;
    let missing = || "所选历史截图已不可用，请重新附图。".to_string();
    let row = store.load_messages(session_id)?.into_iter()
        .find(|row| row.seq == reference.seq && row.role == "user").ok_or_else(missing)?;
    let attachments = parse_attachments(row.images_json.as_deref());
    let attachment = attachments.get(reference.index).ok_or_else(missing)?;
    if !matches!(attachment.media_type.as_str(), "image/png" | "image/jpeg" | "image/webp" | "image/gif") {
        return Err(missing());
    }
    let root = state.attachments_dir().canonicalize().map_err(|_| missing())?;
    let dir = root.join(session_id);
    let path = std::path::Path::new(attachment.path.as_deref().ok_or_else(missing)?)
        .canonicalize().map_err(|_| missing())?;
    if path.parent() != Some(dir.as_path()) || !path.is_file() { return Err(missing()); }
    let mut bytes = Vec::new();
    std::fs::File::open(path).map_err(|_| missing())?.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes).map_err(|_| missing())?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_BYTES { return Err(missing()); }
    Ok(Image { media_type: attachment.media_type.clone(), data_base64: base64::engine::general_purpose::STANDARD.encode(bytes) })
}

fn prepare_turn(state: &AppState, request: ChatRequest) -> Result<(String, ChatInput, i64), String> {
    let mut store = state.open_store()?;
    let session_id = match request.session_id.as_deref() {
        Some(id) if store.session(id, &state.course().id)?.is_some() => id.to_string(),
        _ if request.attachment_ref.is_some() => return Err("历史截图不属于当前会话。".into()),
        _ => store.create_session(&state.course().id, &session_title(&request.question))?,
    };
    let reference_image = request.attachment_ref.as_ref()
        .map(|reference| referenced_image(state, &store, &session_id, reference)).transpose()?;
    // Only the post-compaction tail is replayed verbatim; older turns live on as
    // a summary (their originals stay in the DB and remain searchable).
    let latest = store.latest_compaction(&session_id)?;
    let after = latest.as_ref().map(|c| c.to_seq).unwrap_or(-1);
    let summary = latest.map(|c| c.summary);
    let rows = store.messages_after(&session_id, after)?;
    let history = crate::history::trim(&rows, crate::context::CHAT_HISTORY_CHARS, crate::context::CHAT_HISTORY_TURNS);
    // Persist the screenshots next to the session so restores can show them.
    let images_json = save_attachments(state, &session_id, &request.images);
    let seq = store.append_message(&session_id, "user", &request.question, images_json.as_deref(), None)?;
    // Cross-session recall: earlier exchanges that share terms with the question.
    let recall_terms = crate::retrieval::query_terms(&request.question);
    let past_qa = store
        .search_message_history(&state.course().id, &recall_terms, Some(&session_id), 3)
        .unwrap_or_default();

    let paper_label = match request.paper.as_ref() {
        Some(p) => state.reading_position_label(p.page).ok(),
        None => None,
    };
    let playback_label = match request.playback.as_ref() {
        // 未知集号（如换课残留的播放头）降级为无标签，不让整轮提问失败。
        Some(pb) => state.playback_label(&pb.episode_id, pb.position_sec).ok(),
        None => None,
    };
    // PR2: 长期记忆块 —— 统一内核入口 build_context。scope 只由本轮显式
    // ids 构成（conversation + 当前课程/论文对应 paper scope）；总开关与
    // 跨会话回忆都是用户偏好，默认开/关同设计稿。
    let prefs = state.preferences();
    let course_id = state.course().id;
    let memory_blocks = crate::memory::build_context(
        &store,
        &crate::memory::MemoryContextRequest {
            scene: crate::memory::ContextScene::Chat,
            conversation_id: Some(&session_id),
            course_id: Some(&course_id),
            notebook_id: None,
            source_ids: &[],
            query: &request.question,
            include_global: true,
            include_cross_session: prefs.cross_session_recall,
            enabled: prefs.memories_enabled,
            token_budget: 0,
        },
    )
    .unwrap_or_default();
    let mut input = ChatInput {
        question: request.question,
        history,
        memory_blocks,
        transcript_context: request.transcript_context,
        playback_label,
        paper_label,
        retrieved: Vec::new(),
        compaction_summary: summary,
        past_qa,
        images: reference_image.into_iter().chain(request.images.into_iter().map(Image::from)).collect(),
    };
    // P2: quote the best course passages so the answer can cite them. With a
    // live playhead, ranking follows the episode being watched.
    if request.use_retrieval {
        let hits = match (
            request.playback.as_ref(),
            request.paper
                .as_ref()
                .filter(|_| matches!(state.course().kind.as_str(), "paper" | "spec")),
        ) {
            (Some(pb), _) => {
                state.search_course_near(&input.question, &pb.episode_id, pb.position_sec, RETRIEVAL_TOP_K)
            }
            (None, Some(p)) => state.search_course_page_near(&input.question, p.page, RETRIEVAL_TOP_K),
            (None, None) => state.search_course(&input.question, RETRIEVAL_TOP_K),
        };
        if let Ok(hits) = hits {
            input.retrieved = hits;
        }
    }
    Ok((session_id, input, seq))
}

/// Appends the finished answer. Called once, right before emitting `Done`.
/// 回答完成后做确定性记忆捕获（§7.1）：问题里带「记住 / 纠正」触发词时
/// 写入 conversation:{session} scope；普通问题零写入。
/// 落盘一条完成的回答；返回 assistant 消息 seq（PR6 抽取队列用它回读轮次）。
fn persist_answer(state: &AppState, session_id: &str, question: &str, answer: &str) -> Option<String> {
    if answer.trim().is_empty() {
        return None;
    }
    let mut store = state.open_store().ok()?;
    let seq = store.append_message(session_id, "assistant", answer, None, None).ok()?;
    let prefs = state.preferences();
    #[allow(clippy::let_unit_value)]
    let scope = format!("conversation:{session_id}");
    if let Some((_, memory)) =
        crate::memory::capture_explicit_memory(&store, &scope, question, prefs.memories_enabled)
    {
        let _ = memory.id;
    }
    Some(seq.to_string())
}

/// Replaces `[[GEN_IMAGE: ...]]` markers in a completed answer with rendered
/// markdown (hosted URL from the API, or a PNG saved under `generated/` and
/// referenced through the asset protocol). One `ChatEvent::Image` goes out
/// per marker so the UI swaps them into the bubble live. Without a key the
/// markers degrade to a hint; the model's own text is otherwise untouched.
async fn finalize_images(app: &AppHandle, answer: String) -> String {
    let markers = crate::imagegen::extract_markers(&answer);
    if markers.is_empty() {
        return answer;
    }
    let cfg = app.state::<AppState>().image_gen_config();
    let save = |bytes: &[u8]| save_generated_png(app, bytes);
    let mut text = answer;
    for (full, prompt) in markers {
        let markdown = crate::imagegen::resolve_marker(&cfg, &prompt, &save).await;
        text = text.replace(&full, &markdown);
        // Frontend went away: keep going so the answer still persists.
        let _ = app.emit("chat://event", ChatEvent::Image { markdown });
    }
    text
}

/// Writes downloaded image bytes into the app data dir. The asset protocol
/// scope covers `$APPDATA/generated/**` (tauri.conf.json), so the persisted
/// markdown keeps rendering after restarts.
fn save_generated_png(app: &AppHandle, bytes: &[u8]) -> Result<std::path::PathBuf, String> {
    crate::imagegen::save_png(&app.state::<AppState>().generated_dir(), bytes)
}

#[tauri::command]
pub async fn chat(
    app: AppHandle,
    state: State<'_, AppState>,
    request: ChatRequest,
) -> Result<(), String> {
    let mut max_attempts = state.effective_providers().len().max(1);

    let question_text = request.question.clone();
    let (session_id, input, user_seq) = prepare_turn(&state, request)?;
    // Snapshot the course prompt: the spawned task below cannot borrow `state`.
    // Paper sessions advance the guided stage BEFORE this point (prepare_turn
    // already stored the user's message), so 「进入阶段二」 typed now takes
    // effect on this very turn.
    let stage = state.paper_stage_for_session(&session_id);
    let system_prompt = state.system_prompt_for_stage(stage);
    let session_for_task = session_id.clone();
    let _ = app.emit("chat://event", ChatEvent::SessionStarted { session_id, user_seq });

    // The retry loop lives in a spawned task. We re-acquire the managed
    // state inside the task via `app.state::<AppState>()` because the
    // borrowed `state: State<'_, AppState>` from the command arg is not
    // `'static`. AppHandle owns the managed state, so a fresh borrow is
    // valid for the rest of the spawned future.
    tokio::spawn(async move {
        let mut last_err: Option<String> = None;
        let mut attempted: Vec<String> = Vec::new();

        let mut attempt = 0;
        let mut overflow_retried = false;
        let mut protocol_retried = false;
        'outer_attempt: while attempt < max_attempts {
            attempt += 1;
            let endpoint = {
                let state = app.state::<AppState>();
                match state.next_endpoint() {
                    Ok((p, _idx, _all_failed)) => p,
                    Err(e) => {
                        let _ = app.emit("chat://event", ChatEvent::Error { message: e });
                        return;
                    }
                }
            };

            attempted.push(format!("{}({})", endpoint.provider_name, endpoint.model));

            // If this isn't the first attempt, announce the switch to the UI.
            if attempt > 1 {
                let _ = app.emit(
                    "chat://event",
                    ChatEvent::Switched {
                        provider_name: endpoint.provider_name.clone(),
                        model: endpoint.model.clone(),
                    },
                );
            }

            let vision = {
                let state = app.state::<AppState>();
                state
                    .manual_override_vision()
                    .unwrap_or_else(|| crate::config::guess_vision(&endpoint.model))
            };

            let (input_cap, output_cap, ratio) = {
                let state = app.state::<AppState>();
                let window = state.context_window(&endpoint.base_url, &endpoint.model);
                let (input_cap, output_cap) =
                    crate::context::scene_limits(crate::context::Scene::Chat, window);
                (input_cap, output_cap, state.chars_per_token_for(&endpoint.base_url, &endpoint.model))
            };
            let mut retry_cap = input_cap;
            'same_endpoint: loop {
                let mut input = input.clone();
                let plan = match crate::context::fit_chat(&mut input, &system_prompt, ratio, retry_cap) {
                    Ok(plan) => plan,
                    Err(error) => {
                        // A local budget rejection is not a provider failure.
                        let _ = app.emit("chat://event", ChatEvent::Error { message: error });
                        return;
                    }
                };
                let used = plan.used;
                let _ = app.emit(
                    "chat://event",
                    ChatEvent::Budget { used, input_cap, output_cap: output_cap as usize },
                );
                let stream = match llm::stream_chat_budgeted(
                    &ChatEndpoint {
                        base_url: endpoint.base_url.clone(),
                        auth_token: endpoint.auth_token.clone(),
                        model: endpoint.model.clone(),
                        system: system_prompt.clone(),
                        vision,
                        protocol: endpoint.protocol,
                    },
                    &input,
                    output_cap,
                )
                .await
                {
                    Ok(s) => s,
                    Err(e) => {
                        if let Some(smaller) = crate::context::overflow_retry_cap(&e, used, retry_cap, false, overflow_retried) {
                            overflow_retried = true;
                            retry_cap = smaller;
                            continue 'same_endpoint;
                        }
                        if crate::context::is_context_overflow(&e) {
                            let _ = app.emit("chat://event", ChatEvent::Error { message: e });
                            return;
                        }
                        let state = app.state::<AppState>();
                        // A dispatch-permission refusal means this endpoint only
                        // speaks OpenAI chat-completions; learn it and retry the
                        // same provider with the corrected protocol.
                        if !protocol_retried && state
                            .learn_protocol(&endpoint.base_url, endpoint.protocol, &e)
                            .is_some()
                        {
                            protocol_retried = true;
                            max_attempts += 1;
                            last_err = Some(format!(
                                "{e}（已记住：该服务使用 OpenAI 协议，正在自动重试）"
                            ));
                            continue 'outer_attempt;
                        }
                        last_err = Some(format!("{e}"));
                        if let Ok((_, idx, _)) = state.next_endpoint() {
                            state.mark_failed(idx);
                        }
                        continue 'outer_attempt;
                    }
                };

                // Stream is open; record this as the live selection.
                app.state::<AppState>().set_last_selection(endpoint.clone());
                let citations = input.retrieved.iter().map(Citation::from).collect();
                let _ = app.emit("chat://event", ChatEvent::Citations { citations });

                let mut had_success = false;
                let mut answer = String::new();
                let request_chars = crate::context::chat_input_chars(&input) + system_prompt.chars().count();
                futures_util::pin_mut!(stream);
                use futures_util::StreamExt;
                while let Some(item) = stream.next().await {
                    let event = match item {
                        Ok(SseEvent::TextDelta(text)) => {
                            answer.push_str(&text);
                            ChatEvent::Chunk { text }
                        }
                        Ok(SseEvent::Usage(tokens)) => {
                            // Calibrate the local estimate from the provider's own count.
                            if input.images.is_empty() {
                                app.state::<AppState>().record_usage_for(&endpoint.base_url, &endpoint.model, request_chars, tokens);
                            }
                            continue;
                        }
                        Ok(SseEvent::Truncated) => ChatEvent::Truncated,
                        Ok(SseEvent::Done) => ChatEvent::Done,
                        Ok(SseEvent::Error(message)) => ChatEvent::Error { message },
                        Err(message) => ChatEvent::Error { message },
                    };

                    // Mid-stream Error: record failure, mark provider, and continue to next provider.
                    // Dispatch-permission errors are learned as a protocol switch first.
                    if let ChatEvent::Error { ref message } = event {
                        if let Some(smaller) = crate::context::overflow_retry_cap(message, used, retry_cap, had_success, overflow_retried) {
                            overflow_retried = true;
                            retry_cap = smaller;
                            continue 'same_endpoint;
                        }
                        if had_success || crate::context::is_context_overflow(message) {
                            let _ = app.emit("chat://event", event);
                            return;
                        }
                        let state = app.state::<AppState>();
                        if !protocol_retried && state
                            .learn_protocol(&endpoint.base_url, endpoint.protocol, message)
                            .is_some()
                        {
                            protocol_retried = true;
                            last_err = Some(format!(
                                "{message}（已记住：该服务使用 OpenAI 协议，正在自动重试）"
                            ));
                            max_attempts += 1;
                            continue 'outer_attempt;
                        }
                        last_err = Some(message.clone());
                        if let Ok((_, idx, _)) = state.next_endpoint() {
                            state.mark_failed(idx);
                        }
                        continue 'outer_attempt;
                    }

                    if matches!(event, ChatEvent::Done) {
                        // Images first: markers must be replaced before persisting
                        // so the stored text is the final markdown.
                        let answer = finalize_images(&app, answer.clone()).await;
                        // Persist the completed answer before telling the UI it's done,
                        // so a restart right after `Done` still has the full exchange.
                        let turn_ref = persist_answer(
                            &app.state::<AppState>(),
                            &session_for_task,
                            &question_text,
                            &answer,
                        );
                        // PR6：开启试点后把本轮问答交给候选抽取队列（§7）。
                        if let Some(turn_id) = turn_ref {
                            crate::memory::capture_completed_turn(
                                &app, "chat_turn", &session_for_task, &turn_id, &question_text,
                            );
                        }
                        // Best-effort compaction: a failed summary must not surface.
                        if let Err(e) = app
                            .state::<AppState>()
                            .maybe_compact(&session_for_task, &endpoint)
                            .await
                        {
                            eprintln!("[compaction] skipped: {e}");
                        }
                    }
                    let is_terminal = matches!(event, ChatEvent::Done | ChatEvent::Error { .. });
                    if matches!(event, ChatEvent::Chunk { .. } | ChatEvent::Truncated) {
                        had_success = true;
                    }
                    if app.emit("chat://event", event).is_err() {
                        return; // frontend went away
                    }
                    if is_terminal {
                        return;
                    }
                }

                // Stream ended without a Done/Error (rare: connection drop mid-stream).
                // Treat as a failure for failover purposes.
                if !had_success {
                    let state = app.state::<AppState>();
                    if let Ok((_, idx, _)) = state.next_endpoint() {
                        state.mark_failed(idx);
                    }
                    continue 'outer_attempt;
                }
                let _ = app.emit("chat://event", ChatEvent::Error { message: "回答流意外中断。".into() });
                return;
            }
        }

        // All providers exhausted without any succeeding.
        {
            let msg = last_err.unwrap_or_else(|| "all providers failed".to_string());
            let _ = app.emit(
                "chat://event",
                ChatEvent::Error {
                    message: format!(
                        "回答失败（已尝试 {} 个 provider：{}）：{msg}",
                        attempted.len(),
                        attempted.join("、")
                    ),
                },
            );
        }
    });

    Ok(())
}

// ---------------------------------------------------------------------------
// diary — one Markdown file per day under ~/Documents/MatrixStudy-Diary
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn diary_list_month(
    state: State<'_, AppState>,
    month: String,
) -> Result<Vec<crate::diary::DiaryDaySummary>, String> {
    state.diary().list_month(&month).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn diary_read(
    state: State<'_, AppState>,
    date: String,
) -> Result<Option<crate::diary::DiaryDocument>, String> {
    state.diary().read(&date).map_err(|e| e.to_string())
}

/// `base_mtime_ns` is the mtime the editor last saw (from `diary_read` or the
/// previous `diary_save`); a mismatch with disk means an external editor
/// (Quiet/Obsidian) wrote the file, and the save is refused unless `force`.
#[tauri::command]
pub fn diary_save(
    state: State<'_, AppState>,
    date: String,
    mood: Option<String>,
    tags: Vec<String>,
    body: String,
    base_mtime_ns: Option<u64>,
    force: bool,
) -> Result<crate::diary::DiaryDocument, String> {
    state
        .diary()
        .save(&date, mood.as_deref(), &tags, &body, base_mtime_ns, force)
        .map_err(|e| e.to_string())
}

/// Assembles the "今日学习回顾" draft from `study.db`. Empty string when
/// nothing happened today (the frontend then hides the insert button).
/// `today` is the local `yyyy-mm-dd` and `since_ms` the local-midnight epoch
/// cutoff, both computed by the frontend clock.
#[tauri::command]
pub fn diary_today_draft(
    state: State<'_, AppState>,
    today: String,
    since_ms: i64,
) -> Result<String, String> {
    let store = state.open_store()?;
    let activity = store.today_activity(since_ms)?;
    Ok(build_today_draft(&today, &activity))
}

/// Stores a pasted image under `<diary root>/assets/` and returns the
/// markdown-relative path to insert into the note body. `date` only feeds
/// the file name; the payload is base64 so the IPC stays a plain string.
#[tauri::command]
pub fn diary_save_image(
    state: State<'_, AppState>,
    date: String,
    image_base64: String,
    ext: String,
) -> Result<crate::diary::SavedImage, String> {
    state
        .diary()
        .save_image(&date, &image_base64, &ext)
        .map_err(|e| e.to_string())
}

/// Absolute path of the diary `assets/` folder, for the frontend to build
/// `asset://` URLs from the relative references stored in note bodies.
#[tauri::command]
pub fn diary_assets_dir(state: State<'_, AppState>) -> Result<String, String> {
    Ok(state
        .diary()
        .assets_dir()
        .to_string_lossy()
        .into_owned())
}

fn build_today_draft(today: &str, a: &crate::store::TodayActivity) -> String {
    if a.user_messages == 0 && a.new_sessions == 0 && a.highlights == 0 && a.annotations == 0 {
        return String::new();
    }
    let mut lines = vec![format!("> **今日学习回顾**（{today} 自动生成）")];
    if a.new_sessions > 0 || a.user_messages > 0 {
        lines.push(format!(
            "> - 对话：新建 {} 个会话，提问 {} 次",
            a.new_sessions, a.user_messages
        ));
    }
    if a.highlights > 0 || a.annotations > 0 {
        lines.push(format!(
            "> - 笔记：划线 {} 条，批注 {} 条",
            a.highlights, a.annotations
        ));
    }
    for title in &a.session_titles {
        lines.push(format!("> - 《{title}》"));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use std::fs;


    /// Guards a mistake we made twice: adding a `#[tauri::command]` but
    /// forgetting to put it in `invoke_handler!`, which the frontend only
    /// notices at runtime as "command not found".
    #[test]
    fn today_draft_lists_activity_or_is_empty() {
        use crate::store::TodayActivity;
        let empty = TodayActivity {
            user_messages: 0,
            new_sessions: 0,
            session_titles: vec![],
            highlights: 0,
            annotations: 0,
        };
        assert_eq!(build_today_draft("2026-12-21", &empty), "");
        let busy = TodayActivity {
            user_messages: 12,
            new_sessions: 3,
            session_titles: vec!["脉冲成形的物理意义".into()],
            highlights: 5,
            annotations: 2,
        };
        let draft = build_today_draft("2026-12-21", &busy);
        assert!(draft.contains("> **今日学习回顾**（2026-12-21 自动生成）"));
        assert!(draft.contains("新建 3 个会话，提问 12 次"));
        assert!(draft.contains("划线 5 条，批注 2 条"));
        assert!(draft.contains("《脉冲成形的物理意义》"));
    }

    #[test]
    fn every_tauri_command_is_registered() {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let commands = std::fs::read_to_string(manifest.join("src/commands.rs")).unwrap();
        let lib = std::fs::read_to_string(manifest.join("src/lib.rs")).unwrap();

        let mut missing = Vec::new();
        let mut lines = commands.lines().peekable();
        while let Some(line) = lines.next() {
            if !line.trim_start().starts_with("#[tauri::command]") {
                continue;
            }
            // Skip attributes between `#[tauri::command]` and the signature.
            while let Some(next) = lines.next() {
                let next = next.trim_start();
                if next.starts_with('#') || next.is_empty() {
                    continue;
                }
                if let Some(name) = next
                    .strip_prefix("pub async fn ")
                    .or_else(|| next.strip_prefix("pub fn "))
                    .and_then(|rest| rest.split(['(', '<']).next())
                    .map(str::trim)
                {
                    if !lib.contains(&format!("commands::{name}")) {
                        missing.push(name.to_string());
                    }
                }
                break;
            }
        }
        missing.sort();
        assert_eq!(missing, Vec::<String>::new());
    }

    use super::*;

    #[test]
    fn chat_event_switched_serializes_camel_case() {
        let ev = ChatEvent::Switched {
            provider_name: "doubao-seed-2.0-lite".to_string(),
            model: "doubao-seed-2.0-lite".to_string(),
        };
        let json = serde_json::to_string(&ev).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["type"], "switched");
        assert_eq!(v["providerName"], "doubao-seed-2.0-lite");
        assert_eq!(v["model"], "doubao-seed-2.0-lite");
        // provider_name must be camelCased, not snake_cased.
        assert!(v.get("provider_name").is_none(), "got: {json}");
    }

    fn state_with_temp_store() -> (tempfile::TempDir, AppState) {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(
            dir.path().join("media"),
            dir.path().join("data"),
            dir.path().join("appdata"),
            dir.path().join("home"),
        );
        (dir, state)
    }

    #[test]
    fn session_view_restores_the_latest_conversation() {
        let (_dir, state) = state_with_temp_store();
        let mut store = state.open_store().unwrap();
        let id = store.create_session("matrix-theory", "讲讲若当标准形").unwrap();
        store.append_message(&id, "user", "什么是若当标准形？", None, None).unwrap();
        store.append_message(&id, "assistant", "一种相似标准形。", None, None).unwrap();

        let view = load_session_view(&state, None).unwrap();
        assert_eq!(view.session_id.as_deref(), Some(id.as_str()));
        assert_eq!(view.title, "讲讲若当标准形");
        assert_eq!(view.messages.len(), 2);
        assert_eq!(view.messages[1].role, "assistant");
        assert_eq!(view.messages[1].content, "一种相似标准形。");
    }

    #[test]
    fn session_view_without_sessions_is_empty() {
        let (_dir, state) = state_with_temp_store();
        let view = load_session_view(&state, None).unwrap();
        assert!(view.session_id.is_none());
        assert!(view.messages.is_empty());
    }

    #[test]
    fn session_view_of_unknown_id_falls_back_to_nothing() {
        let (_dir, state) = state_with_temp_store();
        let view = load_session_view(&state, Some("does-not-exist")).unwrap();
        assert!(view.session_id.is_none());
        assert!(view.messages.is_empty());
    }

    fn request(question: &str, session: Option<&str>) -> ChatRequest {
        ChatRequest {
            paper: None,
            question: question.into(),
            use_retrieval: false,
            session_id: session.map(|s| s.to_string()),
            transcript_context: None,
            playback: None,
            images: Vec::new(),
            attachment_ref: None,
        }
    }

    // ------------------------------------------------------------------
    // PR2: Chat 记忆接入（prepare_turn → ChatInput.memory_blocks）
    // ------------------------------------------------------------------

    #[test]
    fn prepare_turn_attaches_memory_blocks_from_the_course_scope() {
        let (_dir, state) = state_with_temp_store();
        let course_id = state.course().id;
        let store = state.open_store().unwrap();
        crate::memory::remember(
            &store, &format!("paper:{course_id}"), "记号偏好", "滑窗记号 S_k 表示前缀和", &[course_id.clone()], "",
        ).unwrap();

        let (_, input, _) = prepare_turn(&state, request("滑窗记号 S_k 是什么？", None)).unwrap();
        assert_eq!(input.memory_blocks.len(), 1, "{:?}", input.memory_blocks);
        assert_eq!(input.memory_blocks[0].title, "记号偏好");
        assert_eq!(input.memory_blocks[0].scope, format!("paper:{course_id}"));
    }

    #[test]
    fn prepare_turn_memory_does_not_leak_from_other_courses() {
        let (_dir, state) = state_with_temp_store();
        let store = state.open_store().unwrap();
        crate::memory::remember(
            &store, "paper:other-course", "他课记忆", "泛函分析的内容", &["other-course".into()], "",
        ).unwrap();

        let (_, input, _) = prepare_turn(&state, request("泛函分析的内容是什么？", None)).unwrap();
        assert!(input.memory_blocks.is_empty(), "{:?}", input.memory_blocks);
    }

    #[test]
    fn prepare_turn_memory_respects_the_master_switch() {
        let (_dir, state) = state_with_temp_store();
        let course_id = state.course().id;
        let store = state.open_store().unwrap();
        crate::memory::remember(
            &store, "paper:matrix-theory", "偏好", "回答保持简洁", &["matrix-theory".into()], "preference",
        ).unwrap();

        // 总开关关：不注入；记录保留。
        state.set_memories_enabled(false).unwrap();
        let (_, input, _) = prepare_turn(&state, request("回答保持简洁吗？", None)).unwrap();
        assert!(input.memory_blocks.is_empty());
        assert_eq!(store.agent_memories(None).unwrap().len(), 1);

        // 总开关开：注入。
        state.set_memories_enabled(true).unwrap();
        let (_, input, _) = prepare_turn(&state, request("回答保持简洁吗？", None)).unwrap();
        assert_eq!(input.memory_blocks.len(), 1);
    }

    #[test]
    fn prepare_turn_cross_session_memory_follows_the_explicit_toggle() {
        let (_dir, state) = state_with_temp_store();
        let store = state.open_store().unwrap();
        crate::memory::remember(
            &store, "conversation:old", "旧会话结论", "秩不等式 Sylvester", &["matrix-theory".into()], "",
        ).unwrap();

        // 默认关：其它会话的记忆不进 Chat。
        let (_, input, _) = prepare_turn(&state, request("秩不等式 Sylvester 是什么？", None)).unwrap();
        assert!(input.memory_blocks.is_empty(), "{:?}", input.memory_blocks);

        // 显式开：且来源授权照常生效（来源已授权，可注入）。
        state.set_cross_session_recall(true).unwrap();
        let (_, input, _) = prepare_turn(&state, request("秩不等式 Sylvester 是什么？", None)).unwrap();
        assert_eq!(input.memory_blocks.len(), 1);
        assert_eq!(input.memory_blocks[0].priority, crate::memory::MemoryPriority::CrossSession);
    }

    #[test]
    fn prepare_turn_skips_legacy_unknown_provenance_memories() {
        let (_dir, state) = state_with_temp_store();
        let store = state.open_store().unwrap();
        // 旧数据：source_ids 为空的未知来源条目不注入。
        crate::memory::remember(&store, "paper:matrix-theory", "来历不明", "spectral 内容", &[], "").unwrap();

        let (_, input, _) = prepare_turn(&state, request("spectral 内容是什么？", None)).unwrap();
        assert!(input.memory_blocks.is_empty(), "{:?}", input.memory_blocks);
    }

    #[test]
    fn explicit_screenshot_reference_works_after_compaction_but_not_across_sessions() {
        let (_dir, state) = state_with_temp_store();
        let mut first = request("截图", None);
        first.images.push(ImageInput { media_type: "image/png".into(), data_base64: "aGVsbG8=".into() });
        let (session, _, _) = prepare_turn(&state, first).unwrap();
        state.open_store().unwrap().append_compaction(&session, 0, 0, "先前截图", 1).unwrap();
        let (same, ordinary, _) = prepare_turn(&state, request("另一个问题", Some(&session))).unwrap();
        assert!(ordinary.images.is_empty());
        let make_reference = |session_id: &str| serde_json::from_value(serde_json::json!({
            "question": "解释图中的第二行", "sessionId": session_id, "useRetrieval": false,
            "attachmentRef": {"seq": 0, "index": 0}
        })).unwrap();
        let (_, follow_up, _) = prepare_turn(&state, make_reference(&same)).unwrap();
        assert_eq!(follow_up.images.len(), 1);
        assert_eq!(follow_up.images[0].data_base64, "aGVsbG8=");
        assert!(prepare_turn(&state, make_reference("foreign-session")).is_err());
    }

    #[test]
    fn prepare_turn_carries_the_playhead_label_and_biased_retrieval() {
        let (dir, state) = state_with_temp_store();
        let data = dir.path().join("data");
        let data = dir.path().join("data");
        let transcripts = dir.path().join("media").join("transcripts");
        fs::create_dir_all(&data).unwrap();
        fs::create_dir_all(&transcripts).unwrap();
        fs::write(
            data.join("index.json"),
            r#"{"textbook":{"title":"T","author":"A","pdfFile":"book.pdf","pageOffset":10},
                "chapters":[{"number":"1","title":"C","sections":[
                    {"number":"1.1","title":"S","bookPage":1,"pdfPage":11}]}],
                "episodes":[
                    {"id":"p01","title":"E1","videoFile":"p01.mp4",
                     "transcriptFile":"transcripts/p01_result.json","durationSec":100.0,
                     "segments":[{"section":"1.1","videoStart":0,"videoEnd":50,
                       "bookPage":1,"pdfPage":11,"summary":"","confidence":"high","evidence":""}]},
                    {"id":"p02","title":"E2","videoFile":"p02.mp4",
                     "transcriptFile":"transcripts/p02_result.json","durationSec":700.0,
                     "segments":[{"section":"1.1","videoStart":590,"videoEnd":640,
                       "bookPage":1,"pdfPage":11,"summary":"","confidence":"high","evidence":""}]}]}"#,
        )
        .unwrap();
        fs::write(
            transcripts.join("p01_result.json"),
            r#"{"segments":[{"start":0,"end":30,"text":"矩阵的满秩分解是什么"}]}"#,
        )
        .unwrap();
        fs::write(
            transcripts.join("p02_result.json"),
            r#"{"segments":[{"start":600,"end":630,"text":"满秩分解的计算步骤"}]}"#,
        )
        .unwrap();

        let mut req = request("满秩分解", None);
        req.use_retrieval = true;
        req.transcript_context = Some("这一段讲满秩分解。".into());
        req.playback = Some(PlaybackContext { episode_id: "p02".into(), position_sec: 615.0 });
        let (session, input, _) = prepare_turn(&state, req).unwrap();
        assert_eq!(input.playback_label.as_deref(), Some("《E2》 10:15"));
        assert_eq!(input.retrieved[0].chunk.episode_id, "p02");

        // 位移到另一集：标签与检索跟随新播放点，且不自动重放上一轮截图。
        let mut moved = request("满秩分解怎么算", Some(&session));
        moved.use_retrieval = true;
        moved.playback = Some(PlaybackContext { episode_id: "p01".into(), position_sec: 10.0 });
        let (_, input, _) = prepare_turn(&state, moved).unwrap();
        assert_eq!(input.playback_label.as_deref(), Some("《E1》 0:10"));
        assert_eq!(input.retrieved[0].chunk.episode_id, "p01");
        assert!(input.images.is_empty());
    }

    #[test]
    fn first_turn_creates_a_session_and_stores_the_question() {
        let (_dir, state) = state_with_temp_store();
        let (session_id, input, _) = prepare_turn(&state, request("什么是若当标准形？", None)).unwrap();
        assert!(input.history.is_empty(), "new session has no history");
        let store = state.open_store().unwrap();
        let rows = store.load_messages(&session_id).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].role, "user");
        assert_eq!(rows[0].content, "什么是若当标准形？");
    }

    #[test]
    fn second_turn_replays_the_first_exchange_before_the_new_question() {
        let (_dir, state) = state_with_temp_store();
        let (session_id, _, _) = prepare_turn(&state, request("第一问", None)).unwrap();
        persist_answer(&state, &session_id, "第一问", "第一答");
        let (same_id, input, _) = prepare_turn(&state, request("再讲一遍", Some(&session_id))).unwrap();
        assert_eq!(same_id, session_id, "must continue the same conversation");
        assert_eq!(input.history.len(), 2, "user + assistant replayed");
        assert_eq!(input.history[0].content, "第一问");
        assert_eq!(input.history[1].content, "第一答");
        assert_eq!(input.question, "再讲一遍");
    }

    #[test]
    fn persist_answer_captures_explicit_memory_intents() {
        let (_dir, state) = state_with_temp_store();
        let (session_id, _, _) = prepare_turn(&state, request("记住：先给结论再推导", None)).unwrap();
        persist_answer(&state, &session_id, "记住：先给结论再推导", "好的");
        let store = state.open_store().unwrap();
        let memories = store.agent_memories(Some(&format!("conversation:{session_id}"))).unwrap();
        assert_eq!(memories.len(), 1, "{memories:?}");
        assert_eq!(memories[0].origin, "user_explicit");
        // 普通问题不产生记忆
        persist_answer(&state, &session_id, "什么是若当标准形？", "标准形是……");
        let memories = store.agent_memories(Some(&format!("conversation:{session_id}"))).unwrap();
        assert_eq!(memories.len(), 1);
    }

    #[test]
    fn foreign_course_session_is_neither_restored_nor_continued() {
        let (_dir, state) = state_with_temp_store();
        let mut store = state.open_store().unwrap();
        let old = store.create_session("other-course", "通信").unwrap();
        store.append_message(&old, "user", "旧课程", None, None).unwrap();
        let view = load_session_view(&state, Some(&old)).unwrap();
        assert!(view.session_id.is_none() && view.messages.is_empty());
        let (new, input, _) = prepare_turn(&state, request("新课程", Some(&old))).unwrap();
        assert_ne!(new, old);
        assert!(input.history.is_empty());
        assert_eq!(store.message_count(&old).unwrap(), 1);
    }

    #[test]
    fn unknown_session_id_starts_a_new_conversation() {
        let (_dir, state) = state_with_temp_store();
        let (session_id, input, _) = prepare_turn(&state, request("hi", Some("ghost"))).unwrap();
        assert_ne!(session_id, "ghost");
        assert!(input.history.is_empty());
    }

    #[test]
    fn prepare_turn_saves_attachments_and_records_paths() {
        let (_dir, state) = state_with_temp_store();
        let mut req = request("解释这个公式的物理意义", None);
        req.images.push(ImageInput {
            media_type: "image/png".into(),
            data_base64: "aGVsbG8=".into(), // "hello"
        });
        let (session_id, _, _) = prepare_turn(&state, req).unwrap();
        let store = state.open_store().unwrap();
        let rows = store.load_messages(&session_id).unwrap();
        let images_json = rows[0]
            .images_json
            .as_deref()
            .expect("user message records its attachments");
        let saved: serde_json::Value = serde_json::from_str(images_json).unwrap();
        let first = &saved[0];
        assert_eq!(first["mediaType"], "image/png");
        let path = first["path"].as_str().expect("records a file path");
        let p = std::path::Path::new(path);
        assert!(p.is_file(), "attachment saved under {path}");
        assert!(path.contains("attachments"), "under the attachments dir");
        // the bytes round-trip: base64 "aGVsbG8=" decodes to "hello"
        let bytes = std::fs::read(p).unwrap();
        assert_eq!(bytes, b"hello");
    }

    #[test]
    fn load_session_view_returns_saved_attachments_with_asset_urls() {
        let (_dir, state) = state_with_temp_store();
        let mut req = request("看图", None);
        req.images.push(ImageInput {
            media_type: "image/png".into(),
            data_base64: "aGVsbG8=".into(),
        });
        let (session_id, _, _) = prepare_turn(&state, req).unwrap();
        let view = load_session_view(&state, Some(&session_id)).unwrap();
        let m = &view.messages[0];
        assert_eq!(m.images.len(), 1);
        assert_eq!(m.images[0].media_type, "image/png");
        let path = m.images[0].path.as_deref().expect("path survives restore");
        assert!(std::path::Path::new(path).is_file());
        let url = m.images[0]
            .asset_url
            .as_deref()
            .expect("asset url for the <img>");
        assert!(url.starts_with("asset://localhost/"), "got: {url}");
    }

    #[test]
    fn load_session_view_maps_legacy_media_type_lists() {
        // Rows written before persistence stored `["image/png"]` names only.
        let (_dir, state) = state_with_temp_store();
        let (session_id, _, _) = prepare_turn(&state, request("q", None)).unwrap();
        let mut store = state.open_store().unwrap();
        store
            .append_message(&session_id, "user", "旧消息", Some(r#"["image/png"]"#), None)
            .unwrap();
        let view = load_session_view(&state, Some(&session_id)).unwrap();
        let m = view
            .messages
            .iter()
            .find(|m| m.content == "旧消息")
            .expect("legacy row restored");
        assert_eq!(m.images.len(), 1);
        assert_eq!(m.images[0].media_type, "image/png");
        assert!(m.images[0].path.is_none());
        assert!(m.images[0].asset_url.is_none());
    }

    #[test]
    fn prepare_turn_replays_only_the_tail_after_a_compaction() {
        let (_dir, state) = state_with_temp_store();
        let (session_id, _, _) = prepare_turn(&state, request("第一问", None)).unwrap();
        persist_answer(&state, &session_id, "第一问", "第一答");
        {
            let mut store = state.open_store().unwrap();
            store.append_compaction(&session_id, 0, 1, "第一问的摘要", 1).unwrap();
            store.append_message(&session_id, "user", "第二问", None, None).unwrap();
            store.append_message(&session_id, "assistant", "第二答", None, None).unwrap();
        }
        let (same, input, _) = prepare_turn(&state, request("第三问", Some(&session_id))).unwrap();
        assert_eq!(same, session_id);
        assert_eq!(input.compaction_summary.as_deref(), Some("第一问的摘要"));
        assert!(
            input.history.iter().all(|t| !t.content.contains("第一问")),
            "folded turns must not be replayed verbatim: {:?}",
            input.history
        );
        assert!(input.history.iter().any(|t| t.content.contains("第二答")));
    }

    #[test]
    fn prepare_turn_recalls_matching_exchanges_from_earlier_sessions() {
        let (_dir, state) = state_with_temp_store();
        // An older conversation about 若当标准形
        let old = {
            let mut store = state.open_store().unwrap();
            let id = store.create_session("matrix-theory", "若当标准形").unwrap();
            store.append_message(&id, "user", "若当标准形怎么求？", None, None).unwrap();
            store
                .append_message(&id, "assistant", "先求特征值再看特征向量个数", None, None)
                .unwrap();
            id
        };
        // A brand-new session asking about it again
        let (session_id, input, _) = prepare_turn(&state, request("若当标准形怎么求", None)).unwrap();
        assert_ne!(session_id, old);
        assert!(!input.past_qa.is_empty(), "should recall the older exchange");
        assert!(input.past_qa.iter().all(|h| h.session_id == old));
        assert!(input.past_qa.iter().any(|h| h.content.contains("特征值")));
    }

    #[test]
    fn prepare_turn_does_not_recall_from_the_current_session() {
        let (_dir, state) = state_with_temp_store();
        let (session_id, _, _) = prepare_turn(&state, request("矩阵的分块", None)).unwrap();
        {
            let mut store = state.open_store().unwrap();
            store.append_message(&session_id, "user", "矩阵的分块怎么理解", None, None).unwrap();
        }
        let (_, input, _) = prepare_turn(&state, request("矩阵的分块再看一遍", Some(&session_id))).unwrap();
        assert!(input.past_qa.is_empty(), "current session must not be recalled as history");
    }

    #[test]
    fn empty_answer_is_not_persisted() {
        let (_dir, state) = state_with_temp_store();
        let (session_id, _, _) = prepare_turn(&state, request("q", None)).unwrap();
        persist_answer(&state, &session_id, "记住", "   ");
        let store = state.open_store().unwrap();
        assert_eq!(store.message_count(&session_id).unwrap(), 1, "only the user turn");
    }

    #[test]
    fn model_option_serializes_camel_case_without_token() {
        let opt = crate::catalog::ModelOption {
            id: "ark::doubao-seed-2.0-lite".into(),
            provider_id: "ark".into(),
            provider_name: "火山".into(),
            model: "doubao-seed-2.0-lite".into(),
            vision: true,
            source: "ccswitch".into(),
            protocol: "anthropic".to_string(),
        };
        let v = serde_json::to_value(&opt).unwrap();
        assert_eq!(v["providerId"], "ark");
        assert_eq!(v["providerName"], "火山");
        assert_eq!(v["model"], "doubao-seed-2.0-lite");
        assert_eq!(v["vision"], true);
        assert_eq!(v["source"], "ccswitch");
        assert!(v.get("authToken").is_none(), "tokens must never reach the UI");
    }

    #[test]
    fn chat_event_session_started_serializes_camel_case() {
        let ev = ChatEvent::SessionStarted { session_id: "s-1".into(), user_seq: 0 };
        let v = serde_json::to_value(ev).unwrap();
        assert_eq!(v["type"], "sessionStarted");
        assert_eq!(v["sessionId"], "s-1");
    }

    #[test]
    fn chat_event_budget_serializes_caps_for_the_ui() {
        let ev = ChatEvent::Budget { used: 1234, input_cap: 24576, output_cap: 8192 };
        let v = serde_json::to_value(ev).unwrap();
        assert_eq!(v["type"], "budget");
        assert_eq!(v["used"], 1234);
        assert_eq!(v["inputCap"], 24576);
        assert_eq!(v["outputCap"], 8192);
    }

    #[test]
    fn chat_event_other_variants_still_serialize_camel_case() {
        // Regression check: the new Switched variant must not break the
        // existing tag/camelCase contract that the frontend depends on.
        let chunk = serde_json::to_value(ChatEvent::Chunk { text: "hi".into() }).unwrap();
        assert_eq!(chunk["type"], "chunk");
        let truncated = serde_json::to_value(ChatEvent::Truncated).unwrap();
        assert_eq!(truncated["type"], "truncated");
        let done = serde_json::to_value(ChatEvent::Done).unwrap();
        assert_eq!(done["type"], "done");
        let err = serde_json::to_value(ChatEvent::Error {
            message: "boom".into(),
        })
        .unwrap();
        assert_eq!(err["type"], "error");
        assert_eq!(err["message"], "boom");
    }
}

/// Builds production state, honoring environment overrides for the media and
/// data directories (useful in development).
#[tauri::command]
pub fn list_courses(state: State<'_, AppState>) -> Result<crate::courses::Library, String> {
    let mut library = state.library()?;
    // Groups live in the notebook store since the 分组=专题 unification; the
    // papers page consumes them as a derived view here.
    library.paper_groups = state.paper_groups()?;
    Ok(library)
}

#[tauri::command]
pub fn scan_course(path: String) -> Result<crate::courses::CourseScan, String> {
    crate::courses::scan(std::path::Path::new(&path))
}

/// Registers an on-disk directory as a course: validates it, writes a
/// placeholder index when there is no chapter data, then (re)builds the search
/// index and kicks off auto-chaptering in the background.
fn register_course(
    app: &AppHandle,
    state: &AppState,
    path: &std::path::Path,
    title: Option<String>,
    instructor: Option<String>,
    kind: &str,
) -> Result<crate::courses::Course, String> {
    let scan = crate::courses::scan(path)?;
    if !scan.is_usable() {
        return Err("该目录里没有视频或 PDF，无法作为课程".to_string());
    }
    let id = course_id_from(&scan.title, &path.to_string_lossy());
    let display_title = title.unwrap_or_else(|| scan.title.clone());
    let instructor = instructor.unwrap_or_default();
    if !scan.has_index {
        crate::courses::write_placeholder_index(path, &display_title, &instructor)?;
    }
    let mut course = crate::courses::Course::new(id, display_title, path.to_string_lossy().to_string());
    course.instructor = instructor;
    course.kind = kind.to_string();
    let generated = !scan.has_index;
    let saved = state.add_course(course)?;
    allow_course_assets(app, &saved.path);
    rebuild_index_in_background(app);
    if generated {
        auto_chapters_in_background(app, saved.id.clone());
    }
    Ok(saved)
}

#[tauri::command]
pub async fn add_course(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    title: Option<String>,
    instructor: Option<String>,
) -> Result<crate::courses::Course, String> {
    register_course(&app, &state, std::path::Path::new(&path), title, instructor, "")
}

/// Reads `index.json` of `course_id`, applies `mutate` to its supplement list,
/// and writes the file back (pretty-printed, same as `set_textbook`).
fn mutate_supplements(
    course: &crate::courses::Course,
    mutate: impl FnOnce(&mut Vec<crate::models::CourseSupplement>),
) -> Result<Vec<crate::models::CourseSupplement>, String> {
    let index_path = course.data_dir().join("index.json");
    let raw = std::fs::read_to_string(&index_path).map_err(|e| format!("读取索引失败：{e}"))?;
    let mut index = crate::models::Index::from_json(&raw)?;
    mutate(&mut index.supplements);
    let pretty = serde_json::to_vec_pretty(&index).map_err(|e| e.to_string())?;
    std::fs::write(&index_path, pretty).map_err(|e| format!("写入索引失败：{e}"))?;
    Ok(index.supplements)
}

fn find_course(state: &AppState, course_id: &str) -> Result<crate::courses::Course, String> {
    state
        .library()?
        .courses
        .iter()
        .find(|course| course.id == course_id)
        .cloned()
        .ok_or_else(|| "找不到该课程".to_string())
}

#[tauri::command]
pub fn add_course_supplement(
    state: tauri::State<'_, AppState>,
    course_id: String,
    name: String,
    url: String,
) -> Result<Vec<crate::models::CourseSupplement>, String> {
    let course = find_course(&state, &course_id)?;
    let url = url.trim().to_string();
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("链接必须以 http(s):// 开头".to_string());
    }
    let name = if name.trim().is_empty() { "课件" } else { name.trim() };
    mutate_supplements(&course, |list| {
        list.push(crate::models::CourseSupplement {
            name: name.to_string(),
            url: url.clone(),
        });
    })
}

#[tauri::command]
pub fn open_course_supplement(url: String, app: tauri::AppHandle) -> Result<(), String> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("只允许打开 http(s) 链接".to_string());
    }
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(url.clone(), None::<&str>)
        .map_err(|e| format!("无法打开链接：{e}"))
}

#[tauri::command]
pub fn remove_course_supplement(
    state: tauri::State<'_, AppState>,
    course_id: String,
    index: usize,
) -> Result<Vec<crate::models::CourseSupplement>, String> {
    let course = find_course(&state, &course_id)?;
    mutate_supplements(&course, |list| {
        if index < list.len() {
            list.remove(index);
        }
    })
}

/// Progress of a Bilibili import, mirrored to the frontend as `bilibili-progress`.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BilibiliProgress {
    pub stage: String,
    pub percent: f64,
    pub detail: String,
}

/// Points the course's `index.json` at `file_name` (a PDF that now lives in the
/// course folder).
fn set_textbook(course: &crate::courses::Course, file_name: &str) -> Result<(), String> {
    let index_path = course.data_dir().join("index.json");
    let raw = std::fs::read_to_string(&index_path).map_err(|e| format!("读取索引失败：{e}"))?;
    let mut index = crate::models::Index::from_json(&raw)?;
    index.textbook.pdf_file = file_name.to_string();
    let pretty = serde_json::to_vec_pretty(&index).map_err(|e| e.to_string())?;
    std::fs::write(&index_path, pretty).map_err(|e| format!("写入索引失败：{e}"))
}

/// Tries every link from the video description until one of them is a real PDF,
/// then attaches it as the course textbook.
#[tauri::command]
pub async fn download_textbook(
    app: AppHandle,
    state: State<'_, AppState>,
    course_id: String,
    urls: Vec<String>,
) -> Result<Option<crate::courses::Course>, String> {
    let library = state.library()?;
    let course = library
        .courses
        .iter()
        .find(|course| course.id == course_id)
        .cloned()
        .ok_or_else(|| "找不到该课程".to_string())?;

    for url in urls.iter().filter(|url| url.starts_with("http")).take(5) {
        let saved = crate::textbook::fetch_pdf(url, &course.path).await?;
        let Some(saved) = saved else { continue };
        let Some(name) = saved.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        set_textbook(&course, name)?;
        allow_course_assets(&app, &course.path);
        return Ok(Some(course));
    }
    Ok(None)
}

/// Copies a textbook PDF into the course folder and points its `index.json` at
/// it. Used when the video description references a book the user downloaded.
#[tauri::command]
pub fn attach_textbook(
    app: AppHandle,
    state: State<'_, AppState>,
    course_id: String,
    pdf_path: String,
) -> Result<crate::courses::Course, String> {
    let library = state.library()?;
    let course = library
        .courses
        .iter()
        .find(|course| course.id == course_id)
        .cloned()
        .ok_or_else(|| "找不到该课程".to_string())?;

    let source = std::path::PathBuf::from(pdf_path.trim());
    if !source.is_file() {
        return Err("选择的 PDF 不存在".to_string());
    }
    let is_pdf = source
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("pdf"))
        .unwrap_or(false);
    if !is_pdf {
        return Err("请选择 PDF 文件".to_string());
    }
    let file_name = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "文件名无效".to_string())?
        .to_string();
    let target = course.path.join(&file_name);
    if target != source {
        std::fs::copy(&source, &target).map_err(|e| format!("无法复制教材：{e}"))?;
    }

    set_textbook(&course, &file_name)?;
    allow_course_assets(&app, &course.path);
    Ok(course)
}

#[tauri::command]
pub async fn probe_bilibili(url: String) -> Result<crate::bilibili::Preview, String> {
    let probe_url = url.clone();
    let mut preview = tauri::async_runtime::spawn_blocking(move || crate::bilibili::probe(&probe_url))
        .await
        .map_err(|e| format!("解析任务失败：{e}"))??;
    // The web API knows the real part titles and the numeric id needed for the
    // comment endpoint; comments are where students mention the textbook.
    if let Some(bvid) = crate::bilibili::bvid_of(&url) {
        if let Ok(view) = crate::bilibili::fetch_view(&bvid).await {
            let comments = crate::bilibili::fetch_comments(view.aid)
                .await
                .unwrap_or_default();
            crate::bilibili::merge_web_info(&mut preview, &view, &comments);
            // A 合集 dwarfs the single video: preview (and later import) is
            // really about the whole season, not the one BV pasted.
            if let Some(season) = view.season.filter(|s| s.episodes.len() > 1) {
                if !season.title.is_empty() {
                    preview.title = season.title.clone();
                }
                preview.episodes = season
                    .episodes
                    .iter()
                    .enumerate()
                    .map(|(i, ep)| crate::bilibili::PreviewEpisode {
                        index: i + 1,
                        title: ep.title.clone(),
                        duration_sec: ep.duration_sec as f64,
                    })
                    .collect();
                preview.series = true;
                preview.season = Some(season);
            }
        }
    }
    Ok(preview)
}

/// Fetches a B 站 cover picture as a `data:` URL. The webview cannot load
/// `*.hdslb.com` pictures directly (they come back broken from the page
/// origin), so the backend downloads them once per search.
#[tauri::command]
pub async fn bilibili_thumb(url: String) -> Result<String, String> {
    let client = crate::bilibili::bili_client()?;
    crate::bilibili::fetch_thumb_data_url(&client, &url).await
}

/// Searches B 站 for course videos (the 「探索」page's Bilibili tab).
#[tauri::command]
pub async fn search_bilibili(
    keyword: String,
    page: Option<u32>,
    order: Option<String>,
) -> Result<Vec<crate::bilibili::SearchHit>, String> {
    crate::bilibili::search(
        &keyword,
        page.unwrap_or(1).max(1),
        order.as_deref().unwrap_or("totalrank"),
    )
    .await
}

/// Downloads a Bilibili video (or every part of a multi-P video) into a folder
/// and registers it as a local course.
#[tauri::command]
pub async fn import_bilibili(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
    base_dir: Option<String>,
    title: Option<String>,
) -> Result<crate::courses::Course, String> {
    let probe_url = url.clone();
    let preview = tauri::async_runtime::spawn_blocking(move || crate::bilibili::probe(&probe_url))
        .await
        .map_err(|e| format!("解析任务失败：{e}"))??;

    // A 合集 download plan overrides the single-video preview.
    let season = match crate::bilibili::bvid_of(&url) {
        Some(bvid) => crate::bilibili::fetch_view(&bvid)
            .await
            .ok()
            .and_then(|view| view.season)
            .filter(|s| s.episodes.len() > 1),
        None => None,
    };
    let target_title = title
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| {
            season
                .as_ref()
                .map(|s| s.title.clone())
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| preview.title.clone())
        });
    let base = base_dir
        .filter(|d| !d.trim().is_empty())
        .map(std::path::PathBuf::from);
    let dir = crate::bilibili::target_dir(base.as_deref(), &target_title)?;
    let playlist = preview.episodes.len() > 1;

    state.begin_task();
    let cancel = state.cancel_flag();
    let download_app = app.clone();
    let download_url = url.clone();
    let download_dir = dir.clone();
    let download_season = season.clone();
    tauri::async_runtime::spawn_blocking(move || match download_season {
        // 合集: episodes are separate BVs — download them one by one with
        // zero-padded names so the scanned course keeps the season's order.
        Some(season) => {
            let total = season.episodes.len();
            for (i, ep) in season.episodes.iter().enumerate() {
                let episode_url = format!("https://www.bilibili.com/video/{}", ep.bvid);
                crate::bilibili::download_indexed(
                    &episode_url,
                    &download_dir,
                    i + 1,
                    &cancel,
                    |percent| {
                        let _ = download_app.emit(
                            "bilibili-progress",
                            BilibiliProgress {
                                stage: "download".to_string(),
                                percent: (i as f64 + percent / 100.0) / total as f64 * 100.0,
                                detail: format!("第 {}/{} 集：{}", i + 1, total, ep.title),
                            },
                        );
                    },
                )?;
            }
            Ok::<(), String>(())
        }
        None => crate::bilibili::download(
            &download_url,
            &download_dir,
            playlist,
            &cancel,
            |percent| {
                let _ = download_app.emit(
                    "bilibili-progress",
                    BilibiliProgress {
                        stage: "download".to_string(),
                        percent,
                        detail: String::new(),
                    },
                );
            },
        ),
    })
    .await
    .map_err(|e| format!("下载任务失败：{e}"))??;

    let transcripts = crate::bilibili::convert_subtitles(&dir)?;
    let _ = app.emit(
        "bilibili-progress",
        BilibiliProgress {
            stage: "register".to_string(),
            percent: 100.0,
            detail: if transcripts > 0 {
                format!("已转换 {transcripts} 份字幕")
            } else {
                "没有可用字幕，稍后会自动分章".to_string()
            },
        },
    );
    register_course(&app, &state, &dir, Some(target_title), None, "")
}

#[tauri::command]
pub async fn probe_ocw(url: String, proxy: Option<String>) -> Result<crate::ocw::OcwCourse, String> {
    let html = crate::ocw::fetch_page(&url, proxy.as_deref()).await?;
    crate::ocw::parse_course(&html, &url)
}

/// Downloads every handout of an OCW course page, merges them into one
/// `textbook.pdf`, and registers the folder as a course.
#[tauri::command]
pub async fn import_ocw(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
    base_dir: Option<String>,
    proxy: Option<String>,
    title: Option<String>,
    with_videos: Option<bool>,
    transcribe: Option<bool>,
    bilibili: Option<String>,
) -> Result<crate::courses::Course, String> {
    state.begin_task();
    let cancel = state.cancel_flag();
    let html = crate::ocw::fetch_page(&url, proxy.as_deref()).await?;
    let page = crate::ocw::parse_course(&html, &url)?;
    let target_title = title
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| page.title.clone());
    let base = base_dir
        .filter(|d| !d.trim().is_empty())
        .map(std::path::PathBuf::from);
    let dir = crate::bilibili::target_dir(base.as_deref(), &target_title)?;
    let total = page.handouts.len();

    // Downloading, naming and merging the handouts lives in `ocw` so the same
    // code path can be driven by integration tests against a local server.
    let (kept, spans) = crate::ocw::import_handouts(
        page,
        &dir,
        proxy.as_deref(),
        &cancel,
        &mut |done, total, label| {
            let _ = app.emit(
                "ocw-progress",
                serde_json::json!({
                    "stage": "handout",
                    "done": done,
                    "total": total,
                    "detail": label,
                }),
            );
        },
    )
    .await?;
    let mut videos: Vec<crate::ocw::LectureVideo> = Vec::new();
    let bilibili_url = bilibili
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    if let Some(bilibili_url) = bilibili_url {
        // Bilibili mirrors the same lectures (e.g. BV1v94y1x7gx for the NYCU
        // course) and downloads without a proxy, which is much faster than
        // YouTube here. Subtitles still come from YouTube/Whisper afterwards.
        let probe_url = bilibili_url.clone();
        let preview = tauri::async_runtime::spawn_blocking(move || {
            crate::bilibili::probe(&probe_url)
        })
        .await
        .map_err(|e| format!("解析 B 站视频失败：{e}"))??;
        let total_videos = preview.episodes.len();
        let _ = app.emit(
            "ocw-progress",
            serde_json::json!({
                "stage": "video",
                "done": 0,
                "total": total_videos,
                "detail": format!("从 B 站下载 {} 讲", total_videos),
            }),
        );
        let download_dir = dir.clone();
        let download_url = bilibili_url.clone();
        let handle = app.clone();
        let video_cancel = cancel.clone();
        let mut last_percent = 0.0f64;
        let downloaded = tauri::async_runtime::spawn_blocking(move || {
            crate::bilibili::download(&download_url, &download_dir, true, &video_cancel, |percent| {
                if percent - last_percent >= 5.0 {
                    last_percent = percent;
                    let _ = handle.emit(
                        "ocw-progress",
                        serde_json::json!({
                            "stage": "video",
                            "done": 0,
                            "total": total_videos,
                            "detail": format!("B 站下载 {}%", percent.round() as i64),
                        }),
                    );
                }
            })
        })
        .await
        .map_err(|e| format!("B 站下载失败：{e}"))??;
        let _ = downloaded;
        for (index, episode) in preview.episodes.iter().enumerate() {
            let prefix = format!("p{:02} - ", index + 1);
            let file = std::fs::read_dir(&dir)
                .map_err(|e| format!("无法读取课程目录：{e}"))?
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.file_name().to_string_lossy().to_string())
                .find(|name| name.starts_with(&prefix) && name.ends_with(".mp4"))
                .unwrap_or_default();
            let title = kept
                .lectures
                .get(index)
                .map(|lecture| lecture.title.clone())
                .unwrap_or_else(|| episode.title.clone());
            videos.push(crate::ocw::LectureVideo {
                title,
                file,
                duration_sec: episode.duration_sec,
                transcript_file: String::new(),
            });
        }
    } else if with_videos.unwrap_or(false) && !kept.lectures.is_empty() {
        let total_videos = kept.lectures.len();
        for (index, lecture) in kept.lectures.iter().enumerate() {
            if state.is_cancelled() {
                return Err("已取消：已下载的视频会保留".to_string());
            }
            let _ = app.emit(
                "ocw-progress",
                serde_json::json!({
                    "stage": "video",
                    "done": index,
                    "total": total_videos,
                    "detail": lecture.title,
                }),
            );
            let page_html = crate::ocw::fetch_page(&lecture.page_url, proxy.as_deref()).await;
            let Some(video_id) = page_html
                .ok()
                .as_deref()
                .and_then(crate::ocw::youtube_id)
            else {
                continue;
            };
            let video_dir = dir.clone();
            let proxy_arg = proxy.clone();
            let number = index + 1;
            let downloaded = tauri::async_runtime::spawn_blocking(move || {
                crate::ocw::download_video(&video_id, &video_dir, number, proxy_arg.as_deref())
            })
            .await
            .map_err(|e| format!("视频下载任务失败：{e}"))?;
            let Some(path) = downloaded? else {
                continue;
            };
            let duration = tauri::async_runtime::spawn_blocking(move || {
                crate::autochapters::probe_duration(&path)
            })
            .await
            .map_err(|e| format!("读取视频时长失败：{e}"))?
            .unwrap_or(0.0);
            let prefix = format!("p{:02} - ", index + 1);
            let file = std::fs::read_dir(&dir)
                .map_err(|e| format!("无法读取课程目录：{e}"))?
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.file_name().to_string_lossy().to_string())
                .find(|name| name.starts_with(&prefix))
                .unwrap_or_default();
            let transcript_file = format!("p{:02}_result.json", index + 1);
            videos.push(crate::ocw::LectureVideo {
                title: lecture.title.clone(),
                file,
                duration_sec: duration,
                transcript_file: if dir.join("transcripts").join(&transcript_file).is_file() {
                    transcript_file
                } else {
                    String::new()
                },
            });
            let _ = app.emit(
                "ocw-progress",
                serde_json::json!({
                    "stage": "video",
                    "done": index + 1,
                    "total": total_videos,
                    "detail": lecture.title,
                }),
            );
        }
    }

    if !videos.is_empty() {
        // YouTube subtitles were written next to the videos; turn them into
        // `transcripts/pNN_result.json` so the subtitle panel has lines.
        let subtitle_dir = dir.clone();
        let _ = tauri::async_runtime::spawn_blocking(move || {
            crate::bilibili::convert_subtitles(&subtitle_dir)
        })
        .await;
        if transcribe.unwrap_or(false) {
            let missing: Vec<String> = videos
                .iter()
                .enumerate()
                .filter(|(index, video)| {
                    video.transcript_file.is_empty()
                        && !dir
                            .join("transcripts")
                            .join(format!("p{:02}_result.json", index + 1))
                            .is_file()
                })
                .map(|(index, _)| format!("p{:02}", index + 1))
                .collect();
            if !missing.is_empty() {
                // DeepSeek accounts get the hosted ASR API (fast, ~$0.06/hour);
                // everybody else keeps the local Whisper fallback.
                let mut asr_done = false;
                if let Ok(endpoint) = state.chat_endpoint() {
                    if crate::asr::supports(&endpoint.base_url) && !endpoint.auth_token.is_empty() {
                        let total = missing.len();
                        let _ = app.emit(
                            "ocw-progress",
                            serde_json::json!({
                                "stage": "transcribe",
                                "done": 0,
                                "total": total,
                                "detail": "没有字幕，改用 DeepSeek ASR 识别",
                            }),
                        );
                        let client = reqwest::Client::builder()
                            .build()
                            .map_err(|e| format!("无法创建 HTTP 客户端：{e}"))?;
                        let url = crate::asr::endpoint(&endpoint.base_url);
                        let transcript_dir = dir.join("transcripts");
                        let mut finished = 0usize;
                        for (index, video) in videos.iter().enumerate() {
                            if cancel.load(std::sync::atomic::Ordering::SeqCst) {
                                return Err("已取消：已下载的视频与字幕会保留".to_string());
                            }
                            let target = transcript_dir.join(format!("p{:02}_result.json", index + 1));
                            if target.is_file() {
                                continue;
                            }
                            let source = dir.join(&video.file);
                            let count = crate::asr::transcribe_video(
                                &client,
                                &url,
                                &endpoint.auth_token,
                                &source,
                                &target,
                                &cancel,
                            )
                            .await?;
                            finished += 1;
                            let _ = app.emit(
                                "ocw-progress",
                                serde_json::json!({
                                    "stage": "transcribe",
                                    "done": finished,
                                    "total": total,
                                    "detail": format!("第 {} 讲 · {} 句", index + 1, count),
                                }),
                            );
                        }
                        let _ = app.emit(
                            "ocw-progress",
                            serde_json::json!({
                                "stage": "transcribe",
                                "done": finished,
                                "total": total,
                                "detail": "ASR 完成",
                            }),
                        );
                        asr_done = true;
                    }
                }
                if !asr_done {
                    if let Some(python) = crate::ocw::whisper_python() {
                    let transcript_dir = dir.clone();
                    let handle = app.clone();
                    let total = missing.len();
                    let _ = app.emit(
                        "ocw-progress",
                        serde_json::json!({
                            "stage": "transcribe",
                            "done": 0,
                            "total": total,
                            "detail": "没有字幕，改用本地 Whisper 转录",
                        }),
                    );
                    let _ = tauri::async_runtime::spawn_blocking(move || {
                        let mut finished = 0usize;
                        let mut report = |line: &str| {
                            if let Some((prefix, segments)) =
                                crate::ocw::parse_transcribe_progress(line)
                            {
                                finished += 1;
                                let _ = handle.emit(
                                    "ocw-progress",
                                    serde_json::json!({
                                        "stage": "transcribe",
                                        "done": finished,
                                        "total": total,
                                        "detail": match segments {
                                            Some(count) => format!("{prefix} · {count} 句"),
                                            None => prefix,
                                        },
                                    }),
                                );
                            }
                        };
                        let cancel = cancel.clone();
                        crate::ocw::transcribe_videos(
                            &python,
                            &transcript_dir,
                            &missing,
                            "",
                            crate::ocw::TRANSCRIBE_MODEL,
                            &cancel,
                            &mut report,
                        )
                    })
                    .await;
                    }
                }
            }
        }
        // Fill in transcript names now that the files exist.
        for (index, video) in videos.iter_mut().enumerate() {
            let name = format!("p{:02}_result.json", index + 1);
            if dir.join("transcripts").join(&name).is_file() {
                video.transcript_file = name;
            }
        }
    }

    let index = if videos.is_empty() {
        crate::ocw::build_index(&kept, &spans)
    } else {
        crate::ocw::build_index_with_episodes(&kept, &spans, &videos)
    };
    std::fs::create_dir_all(dir.join("data")).map_err(|e| format!("无法创建课程目录：{e}"))?;
    std::fs::write(
        dir.join("data").join("index.json"),
        serde_json::to_string_pretty(&index).map_err(|e| format!("无法生成索引：{e}"))?,
    )
    .map_err(|e| format!("无法写入索引：{e}"))?;
    std::fs::write(
        dir.join(crate::courses::COURSE_FILE),
        serde_json::to_string_pretty(&serde_json::json!({
            "title": kept.title,
            "instructor": kept.instructor,
            "source": kept.source_url,
        }))
        .map_err(|e| format!("无法生成课程信息：{e}"))?,
    )
    .map_err(|e| format!("无法写入课程信息：{e}"))?;

    let _ = app.emit(
        "ocw-progress",
        serde_json::json!({
            "stage": "register",
            "done": total,
            "total": total,
            "detail": format!("合并 {} 份讲义，共 {} 页", spans.len(),
                spans.iter().sum::<usize>()),
        }),
    );
    let instructor = if kept.instructor.trim().is_empty() { None } else { Some(kept.instructor) };
    register_course(&app, &state, &dir, Some(kept.title), instructor, "")
}


/// Metadata shown in the "add paper" dialog before the import starts.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperPreview {
    pub arxiv_id: String,
    pub title: String,
    pub authors: Vec<String>,
    #[serde(rename = "abstract")]
    pub abstract_: String,
    pub year: Option<u32>,
    pub venue: String,
    pub source_url: String,
    pub has_html: bool,
}

impl From<crate::paper::PaperMeta> for PaperPreview {
    fn from(meta: crate::paper::PaperMeta) -> Self {
        PaperPreview {
            arxiv_id: meta.arxiv_id,
            title: meta.title,
            authors: meta.authors,
            abstract_: meta.abstract_,
            year: meta.year,
            venue: meta.venue,
            source_url: meta.source_url,
            has_html: meta.has_html,
        }
    }
}

/// Where paper courses live unless the user picks another folder.
pub fn paper_base_dir() -> std::path::PathBuf {
    dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("MatrixStudy-Papers")
}

/// `<base>/<stem>`, or `<base>/<stem> (2)`, `(3)`… when that folder exists.
fn unique_course_dir(base: &std::path::Path, stem: &str) -> std::path::PathBuf {
    let candidate = base.join(stem);
    if !candidate.exists() {
        return candidate;
    }
    (2..)
        .map(|n| base.join(format!("{stem} ({n})")))
        .find(|candidate| !candidate.exists())
        .unwrap_or(candidate)
}

fn paper_id_or_error(input: &str) -> Result<String, String> {
    crate::paper::arxiv_id(input).ok_or_else(|| {
        "无法识别 arXiv 编号：请粘贴 2310.06825 或 https://arxiv.org/abs/2310.06825".to_string()
    })
}

/// Resolves an arXiv link/id into metadata for the preview card.
#[tauri::command]
pub async fn probe_paper(input: String) -> Result<PaperPreview, String> {
    let id = paper_id_or_error(&input)?;
    let client = crate::paper::client()?;
    let page = crate::paper::fetch_text(&client, &format!("{}{id}", crate::paper::ABS_URL)).await?;
    let mut meta = crate::paper::parse_abs_page(&page, &id)?;
    meta.has_html = crate::paper::fetch_html(&client, &id).await?.is_some();
    Ok(meta.into())
}

/// Discovers papers the way alphaXiv's "探索" page does: a keyword search, a
/// category listing (newest first) or an author feed, read from the arXiv API.
#[tauri::command]
pub async fn discover_papers(
    state: State<'_, AppState>,
    input: Option<String>,
    category: Option<String>,
    max: Option<usize>,
) -> Result<crate::paper::Feed, String> {
    let mut kind = crate::paper::FeedKind::from_input(
        input.as_deref().unwrap_or(""),
        category.as_deref().unwrap_or(""),
    );
    if kind.needs_topic_translation() {
        let endpoint = state.chat_endpoint().map_err(|_| {
            "此中文主题需要通过模型提取英文检索术语。请配置研究模型，或输入英文关键词。".to_string()
        })?;
        let system = "将用户的论文搜索主题改写成 1 到 4 个用于匹配 arXiv 英文标题或摘要的关键词短语。保留缩写、领域实体和限定条件。只输出 JSON 字符串数组；不要输出字段前缀、查询语法或论文标题。";
        let input = input.as_deref().unwrap_or("").trim();
        let prompt = serde_json::json!({ "topic": input.chars().take(500).collect::<String>() });
        let reply = tokio::time::timeout(
            std::time::Duration::from_secs(25),
            llm::complete(&endpoint, system, &prompt.to_string(), 600),
        ).await
            .map_err(|_| "提取英文检索术语超时，请重试或直接输入英文关键词。".to_string())?
            .map_err(|_| "无法提取英文检索术语，请检查模型连接或直接输入英文关键词。".to_string())?;
        kind = crate::paper::FeedKind::Topic(crate::paper::parse_topic_terms(&reply)?);
    }
    let client = crate::paper::client()?;
    crate::paper::fetch_feed(&client, &kind, max.unwrap_or(20)).await
}

/// GitHub 仓库搜索（资讯页多源之一）。`q` 是完整 GitHub search 语法。
#[tauri::command]
pub async fn search_github(
    q: String,
    max: Option<usize>,
) -> Result<Vec<crate::news::NewsItem>, String> {
    let client = crate::paper::client()?;
    crate::news::fetch_github(&client, "https://api.github.com", &q, max.unwrap_or(10)).await
}

/// Hugging Face 每日热榜论文（高信噪比 AI 论文源）。
#[tauri::command]
pub async fn search_hf_daily(max: Option<usize>) -> Result<Vec<crate::news::NewsItem>, String> {
    crate::news::fetch_hf_daily(&crate::news::news_client(), "https://huggingface.co", max.unwrap_or(20)).await
}

/// 拉取 RSS 源（风向标内容化），按关键词过滤。
#[tauri::command]
pub async fn fetch_radar_rss(
    url: String,
    keyword: Option<String>,
    max: Option<usize>,
) -> Result<Vec<crate::news::NewsItem>, String> {
    crate::news::fetch_rss(&crate::news::news_client(), &url, keyword.as_deref().unwrap_or(""), max.unwrap_or(20)).await
}

/// Hacker News 故事搜索（资讯页多源之一），按时间倒序。
#[tauri::command]
pub async fn search_hn(
    q: String,
    max: Option<usize>,
) -> Result<Vec<crate::news::NewsItem>, String> {
    let client = crate::paper::client()?;
    crate::news::fetch_hn(&client, "https://hn.algolia.com/api/v1", &q, max.unwrap_or(10)).await
}

/// Downloads a paper (PDF + HTML rendering), builds the reading tree and adds
/// it to the library as a course of `kind: "paper"`.
#[tauri::command]
pub async fn import_paper(
    app: AppHandle,
    state: State<'_, AppState>,
    input: String,
    base_dir: Option<String>,
) -> Result<crate::courses::Course, String> {
    import_arxiv_paper(&app, &state, &input, base_dir).await
}

pub(crate) async fn import_arxiv_paper(
    app: &AppHandle,
    state: &AppState,
    input: &str,
    base_dir: Option<String>,
) -> Result<crate::courses::Course, String> {
    static IMPORT_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let id = paper_id_or_error(input)?;
    let _permit = IMPORT_LOCK.lock().await;
    let mut courses = state.library()?.courses;
    if let Some(dir) = base_dir.as_deref() {
        let requested = std::path::Path::new(dir);
        courses.retain(|course| {
            course.path.parent().is_some_and(|parent| {
                parent == requested
                    || parent.canonicalize().ok().zip(requested.canonicalize().ok())
                        .is_some_and(|(left, right)| left == right)
            })
        });
    }
    if let Some(course) = crate::paper::imported_course(&courses, &id) {
        allow_course_assets(app, &course.path);
        return Ok(course);
    }
    let progress = |stage: &str, detail: String| {
        let _ = app.emit(
            "paper-progress",
            serde_json::json!({ "stage": stage, "detail": detail }),
        );
    };
    progress("metadata", "正在读取 arXiv 元数据…".to_string());
    let client = crate::paper::client()?;
    let abs = crate::paper::fetch_text(&client, &format!("{}{id}", crate::paper::ABS_URL)).await?;
    let mut meta = crate::paper::parse_abs_page(&abs, &id)?;
    let html = crate::paper::fetch_html(&client, &id).await?;
    meta.has_html = html.is_some();

    let base = base_dir.map(std::path::PathBuf::from).unwrap_or_else(paper_base_dir);
    let dir = base.join(format!("arXiv-{}", id.replace('/', "-")));
    std::fs::create_dir_all(dir.join("data")).map_err(|e| format!("无法创建论文目录：{e}"))?;

    progress("pdf", "正在下载 PDF…".to_string());
    let pdf_path = dir.join(crate::paper::PDF_FILE);
    crate::paper::download_pdf(&client, &id, &pdf_path).await?;

    progress("text", "正在抽取页面文字…".to_string());
    let extract_path = pdf_path.clone();
    let pages = tauri::async_runtime::spawn_blocking(move || crate::paper::pdf_page_texts(&extract_path))
        .await
        .map_err(|e| format!("解析 PDF 失败：{e}"))??;

    progress(
        "index",
        format!("正在整理 {} 页正文…", pages.len()),
    );
    let (index, sections) = crate::paper::compose(&mut meta, html.as_deref(), &pages);
    std::fs::write(
        dir.join("data").join("index.json"),
        serde_json::to_string_pretty(&index).map_err(|e| format!("无法生成索引：{e}"))?,
    )
    .map_err(|e| format!("无法写入索引：{e}"))?;
    crate::paper::write_text(&dir.join("data"), &sections)?;
    crate::paper::write_meta(&dir.join("data"), &meta)?;
    std::fs::write(
        dir.join(crate::courses::COURSE_FILE),
        serde_json::to_string_pretty(&serde_json::json!({
            "title": meta.title,
            "instructor": meta.authors.join(", "),
            "source": meta.source_url,
            "kind": "paper",
        }))
        .map_err(|e| format!("无法生成论文信息：{e}"))?,
    )
    .map_err(|e| format!("无法写入论文信息：{e}"))?;

    progress(
        "register",
        format!(
            "{} 章 / {} 节，{} 页{}",
            index.chapters.len(),
            index.chapters.iter().map(|c| c.sections.len()).sum::<usize>(),
            pages.len(),
            if meta.has_html { "" } else { "（无 HTML 版，按页分节）" }
        ),
    );
    let instructor = if meta.authors.is_empty() {
        None
    } else {
        Some(meta.authors.join(", "))
    };
    register_course(app, state, &dir, Some(meta.title.clone()), instructor, "paper")
}

/// Reads the 3GPP archive listing for a spec so the UI can offer a Release
/// picker. Accepts a spec number, a `TS 38.331` string or an archive URL.
#[tauri::command]
pub async fn probe_spec(
    input: String,
    release: Option<u8>,
) -> Result<crate::spec::SpecPreview, String> {
    let spec = crate::spec::parse_spec_id(&input)
        .ok_or_else(|| format!("无法识别规范号「{input}」：请输入 38.331 这样的编号"))?;
    let release = release.unwrap_or(crate::spec::DEFAULT_RELEASE);
    let client = crate::paper::client()?;
    let versions = crate::spec::fetch_versions(&client, &spec).await?;
    let recommended = crate::spec::latest_released(&versions, release)
        .ok_or_else(|| format!("{spec} 没有 Rel-{release} 的版本"))?;
    let meta = crate::spec::SpecMeta {
        number: spec.clone(),
        title: crate::spec::spec_title(&spec),
        release: recommended.release,
        version: recommended.version.clone(),
        code: recommended.code.clone(),
        published: recommended.date.clone(),
        url: crate::spec::version_url(&spec, &recommended.code),
    };
    Ok(crate::spec::SpecPreview {
        meta,
        versions,
        recommended,
    })
}

/// Serves the converted spec document to the reader.
#[tauri::command]
pub fn spec_html(state: State<'_, AppState>) -> Result<String, String> {
    let course = state.course();
    let path = course.data_dir().join(crate::spec::SPEC_HTML);
    std::fs::read_to_string(&path)
        .map_err(|e| format!("无法读取 {}：{e}。请重新导入该规范。", path.display()))
}

/// Downloads a 3GPP spec (docx in a zip), converts it to HTML with pandoc,
/// derives the clause tree + retrieval chunks and registers it as a course of
/// `kind: "spec"`. Progress is reported on `spec-progress`.
#[tauri::command]
pub async fn import_spec(
    app: AppHandle,
    state: State<'_, AppState>,
    input: String,
    release: Option<u8>,
    version: Option<String>,
    base_dir: Option<String>,
) -> Result<crate::courses::Course, String> {
    let spec = crate::spec::parse_spec_id(&input)
        .ok_or_else(|| format!("无法识别规范号「{input}」：请输入 38.331 这样的编号"))?;
    let progress = |stage: &str, detail: String| {
        let _ = app.emit(
            "spec-progress",
            serde_json::json!({ "stage": stage, "detail": detail }),
        );
    };
    state.begin_task();
    let _cancel = state.cancel_flag();

    progress("metadata", format!("正在读取 {spec} 的版本列表…"));
    let client = crate::paper::client()?;
    let versions = crate::spec::fetch_versions(&client, &spec).await?;
    let chosen = match version.as_deref().filter(|v| !v.is_empty()) {
        Some(v) => versions
            .iter()
            .find(|row| row.code == v || row.version == v)
            .cloned()
            .ok_or_else(|| format!("{spec} 没有版本 {v}"))?,
        None => crate::spec::latest_released(&versions, release.unwrap_or(crate::spec::DEFAULT_RELEASE))
            .ok_or_else(|| format!("{spec} 没有 Rel-{} 的版本", release.unwrap_or(crate::spec::DEFAULT_RELEASE)))?,
    };
    let meta = crate::spec::SpecMeta {
        number: spec.clone(),
        title: crate::spec::spec_title(&spec),
        release: chosen.release,
        version: chosen.version.clone(),
        code: chosen.code.clone(),
        published: chosen.date.clone(),
        url: crate::spec::version_url(&spec, &chosen.code),
    };

    let base = base_dir
        .map(std::path::PathBuf::from)
        .or_else(dirs::document_dir)
        .or_else(dirs::home_dir)
        .ok_or_else(|| "找不到可用的文档目录".to_string())?;
    let dir = base.join(format!("3GPP {} V{}", spec, chosen.version));
    std::fs::create_dir_all(dir.join("data")).map_err(|e| format!("无法创建规范目录：{e}"))?;
    std::fs::create_dir_all(dir.join("source")).map_err(|e| format!("无法创建规范目录：{e}"))?;

    progress("download", format!("正在下载 {} ({} {})…", meta.url.rsplit('/').next().unwrap_or(""), chosen.date, chosen.size));
    let zip_path = dir.join("source").join(format!("{}-{}.zip", spec.replace('.', ""), chosen.code));
    if !zip_path.is_file() {
        crate::spec::download_zip(&client, &meta.url, &zip_path).await?;
    }
    if state.is_cancelled() {
        return Err("已取消：下载的压缩包已保留".to_string());
    }

    progress("convert", "正在解压并用 pandoc 转换…".to_string());
    let zip_for_unzip = zip_path.clone();
    let source_dir = dir.join("source");
    let docx = tauri::async_runtime::spawn_blocking(move || {
        crate::spec::unzip_docx(&zip_for_unzip, &source_dir)
    })
    .await
    .map_err(|e| format!("解压失败：{e}"))??;
    let docx_for_pandoc = docx.clone();
    let media_dir = dir.join("data").join("media");
    let media_dir_for_pandoc = media_dir.clone();
    let title = format!("3GPP TS {spec} V{}", chosen.version);
    let (html, converted) = tauri::async_runtime::spawn_blocking(move || {
        let html = crate::spec::run_pandoc_with_media(&docx_for_pandoc, &title, Some(&media_dir_for_pandoc))?;
        // Word keeps Visio drawings, MathType equations etc. as WMF/EMF previews
        // that the webview cannot show: turn them into PNGs when the tools exist.
        let converted = match crate::spec::rasterize_media(&media_dir_for_pandoc) {
            Ok(list) => list,
            Err(e) => {
                eprintln!("[spec] {e}");
                Vec::new()
            }
        };
        Ok::<_, String>((crate::spec::rewrite_media_src(&html, &converted), converted))
    })
    .await
    .map_err(|e| format!("转换失败：{e}"))??;
    if !converted.is_empty() {
        progress("convert", format!("已转换 {} 张矢量图…", converted.len()));
    }

    progress("index", "正在整理条款目录…".to_string());
    let headings = crate::spec::headings(&html);
    let toc = crate::spec::toc_pages(&html);
    let bodies = crate::spec::sectionize(&html, &headings);
    let index = crate::spec::build_index(&meta, &headings, &toc);
    let chunks = crate::spec::chunks(&headings, &bodies, &toc);
    std::fs::write(dir.join("data").join(crate::spec::SPEC_HTML), &html)
        .map_err(|e| format!("无法写入规范正文：{e}"))?;
    std::fs::write(
        dir.join("data").join("index.json"),
        serde_json::to_string_pretty(&index).map_err(|e| format!("无法生成索引：{e}"))?,
    )
    .map_err(|e| format!("无法写入索引：{e}"))?;
    std::fs::write(
        dir.join("data").join(crate::spec::SPEC_TEXT),
        serde_json::to_string(&chunks).map_err(|e| format!("无法生成检索片段：{e}"))?,
    )
    .map_err(|e| format!("无法写入检索片段：{e}"))?;
    crate::spec::write_meta(&dir.join("data"), &meta)?;
    std::fs::write(
        dir.join(crate::courses::COURSE_FILE),
        serde_json::to_string_pretty(&serde_json::json!({
            "title": format!("3GPP TS {spec} V{}", chosen.version),
            "instructor": "3GPP",
            "source": meta.url,
            "kind": "spec",
        }))
        .map_err(|e| format!("无法写入规范信息：{e}"))?,
    )
    .map_err(|e| format!("无法写入规范信息：{e}"))?;
    // The zip is a download artefact; the docx is the kept original.
    let _ = std::fs::remove_file(&zip_path);

    progress(
        "register",
        format!(
            "{} 章 / {} 节，{} 个条款，{} 个检索片段",
            index.chapters.len(),
            index.chapters.iter().map(|c| c.sections.len()).sum::<usize>(),
            headings.len(),
            chunks.len()
        ),
    );
    let title = format!("3GPP TS {spec} V{}", chosen.version);
    register_course(&app, &state, &dir, Some(title), Some("3GPP".to_string()), "spec")
}

/// Asks the running long task (course import / Whisper transcription) to stop.
/// The task notices at its next checkpoint and returns an error whose message
/// starts with `已取消`; partially downloaded files are kept on disk.
#[tauri::command]
pub fn cancel_task(state: State<'_, AppState>) {
    state.request_cancel();
}

/// Emits `auto-chapters` progress events while chapters are generated for one
/// course. Errors are reported through the event instead of the command result:
/// the course is perfectly usable with its placeholder index.
fn auto_chapters_in_background(app: &AppHandle, course_id: String) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = handle.state::<AppState>();
        let emit = |done: usize, total: usize| {
            let _ = handle.emit(
                "auto-chapters",
                serde_json::json!({
                    "courseId": course_id,
                    "state": "running",
                    "done": done,
                    "total": total,
                }),
            );
        };
        match state.auto_chapters(&course_id, emit).await {
            Ok(chapters) => {
                let _ = handle.emit(
                    "auto-chapters",
                    serde_json::json!({
                        "courseId": course_id,
                        "state": "done",
                        "chapters": chapters,
                    }),
                );
            }
            Err(error) => {
                eprintln!("[autochapters] {course_id}: {error}");
                let _ = handle.emit(
                    "auto-chapters",
                    serde_json::json!({
                        "courseId": course_id,
                        "state": "failed",
                        "detail": error,
                    }),
                );
            }
        }
    });
}

/// What the import produced: videos on disk, transcripts, textbook, chapters.
///
/// `async` + `spawn_blocking`: the status probe parses the textbook PDF with
/// lopdf; as a sync command that ran on the UI-process main thread and froze
/// the whole app for ~2s on every library open.
#[tauri::command]
pub async fn course_status(
    state: State<'_, AppState>,
    course_id: Option<String>,
) -> Result<crate::courses::CourseStatus, String> {
    let course = match course_id.filter(|id| !id.is_empty()) {
        Some(id) => state.course_by_id(&id)?,
        None => state.course(),
    };
    tauri::async_runtime::spawn_blocking(move || crate::courses::course_status(&course))
        .await
        .map_err(|err| err.to_string())?
}

/// Status for every course in the library, used by the course switcher badges.
///
/// `async` + `spawn_blocking`: see [`course_status`] — this one parses up to
/// ~98 textbook PDFs per call and must never run on the main thread.
#[tauri::command]
pub async fn course_statuses(
    state: State<'_, AppState>,
) -> Result<Vec<crate::courses::CourseStatusRow>, String> {
    let courses = state.library()?.courses;
    tauri::async_runtime::spawn_blocking(move || {
        let mut rows = Vec::with_capacity(courses.len());
        for course in &courses {
            let status = crate::courses::course_status(course)?;
            rows.push(crate::courses::CourseStatusRow {
                course_id: course.id.clone(),
                status,
            });
        }
        Ok(rows)
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn cancel_analysis(state: State<'_, AppState>) -> Result<(), String> {
    state
        .analysis_cancel_flag()
        .store(true, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

#[tauri::command]
pub async fn auto_chapters(
    app: AppHandle,
    state: State<'_, AppState>,
    course_id: String,
) -> Result<usize, String> {
    let handle = app.clone();
    let id = course_id.clone();
    let chapters = state
        .auto_chapters(&course_id, move |done, total| {
            let _ = handle.emit(
                "auto-chapters",
                serde_json::json!({
                    "courseId": id,
                    "state": "running",
                    "done": done,
                    "total": total,
                }),
            );
        })
        .await?;
    let _ = app.emit(
        "auto-chapters",
        serde_json::json!({"courseId": course_id, "state": "done", "chapters": chapters}),
    );
    Ok(chapters)
}

#[tauri::command]
pub async fn rebuild_dub_subtitles(
    state: State<'_, AppState>,
    course_id: String,
    episode_id: String,
) -> Result<usize, String> {
    state.rebuild_dub_subtitles(&course_id, &episode_id).await
}

#[tauri::command]
pub fn list_dubbed(state: State<'_, AppState>, course_id: Option<String>) -> Result<Vec<String>, String> {
    let id = match course_id.filter(|id| !id.trim().is_empty()) {
        Some(id) => id,
        None => state.course().id.clone(),
    };
    state.dubbed_episodes(&id)
}

#[tauri::command]
pub async fn dub_episode(
    app: AppHandle,
    state: State<'_, AppState>,
    course_id: String,
    episode_id: String,
    voice: Option<String>,
    force: Option<bool>,
) -> Result<String, String> {
    let voice = voice.unwrap_or_else(|| "stella".to_string());
    let handle = app.clone();
    let id = course_id.clone();
    let episode = episode_id.clone();
    let result = state
        .dub_episode(&course_id, &episode_id, &voice, force.unwrap_or(false), Some(std::sync::Arc::new(move |done, total| {
            let _ = handle.emit(
                "dub-progress",
                serde_json::json!({
                    "courseId": id,
                    "episodeId": episode,
                    "state": "running",
                    "done": done,
                    "total": total,
                }),
            );
        })))
        .await;
    match &result {
        Ok(path) => {
            let _ = app.emit(
                "dub-progress",
                serde_json::json!({"courseId": course_id, "episodeId": episode_id, "state": "done", "file": path}),
            );
        }
        Err(error) => {
            let _ = app.emit(
                "dub-progress",
                serde_json::json!({"courseId": course_id, "episodeId": episode_id, "state": "failed", "detail": error}),
            );
        }
    }
    result
}

#[tauri::command]
pub async fn switch_course(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<crate::courses::Course, String> {
    let course = state.switch_course(&id)?;
    allow_course_assets(&app, &course.path);
    rebuild_index_in_background(&app);
    Ok(course)
}

#[tauri::command]
pub fn remove_course(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.remove_course(&id)
}

#[tauri::command]
pub fn set_course_group(
    state: State<'_, AppState>,
    course_id: String,
    group: Option<String>,
) -> Result<crate::courses::Course, String> {
    state.set_course_group(&course_id, group.as_deref())
}

#[tauri::command]
pub fn list_skills(state: State<'_, AppState>) -> crate::skills::SkillCatalog {
    state.skills_catalog()
}

#[tauri::command]
pub fn preview_skill(
    state: State<'_, AppState>,
    id: String,
    axes: Option<std::collections::BTreeMap<String, Vec<String>>>,
    on_demand: Option<Vec<String>>,
) -> Result<crate::skills::SkillDigest, String> {
    let query = crate::skills::LoadQuery {
        axes: axes.unwrap_or_default(),
        on_demand: on_demand.unwrap_or_default(),
        budget: 0,
    };
    state.skills_load(&id, &query)
}

#[tauri::command]
pub fn set_skill_enabled(
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> Result<crate::skills::SkillCatalog, String> {
    state.skills_set_enabled(&id, enabled)
}

#[tauri::command]
pub fn set_skill_source(
    state: State<'_, AppState>,
    source: String,
) -> Result<crate::skills::SkillCatalog, String> {
    state.skills_set_source(&source)
}

#[tauri::command]
pub fn sync_skills(
    state: State<'_, AppState>,
    source: Option<String>,
) -> Result<crate::skills::SkillSyncReport, String> {
    state.skills_sync(source.as_deref())
}

#[tauri::command]
pub fn create_paper_group(
    state: State<'_, AppState>,
    name: String,
) -> Result<crate::courses::PaperGroup, String> {
    state.create_paper_group(&name)
}

#[tauri::command]
pub fn rename_paper_group(state: State<'_, AppState>, id: String, name: String) -> Result<(), String> {
    state.rename_paper_group(&id, &name)
}

#[tauri::command]
pub fn delete_paper_group(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.delete_paper_group(&id)
}

#[tauri::command]
pub fn set_paper_group(
    state: State<'_, AppState>,
    paper_id: String,
    group_id: Option<String>,
) -> Result<(), String> {
    state.set_paper_group(&paper_id, group_id.as_deref())
}

/// Stable, filesystem-safe id from the course title (plus a hash of the path so
/// two courses with the same title can coexist).
pub fn course_id_from(title: &str, path: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    let slug: String = title
        .chars()
        .filter(|c| c.is_alphanumeric())
        .take(12)
        .collect();
    format!("{}-{:04x}", if slug.is_empty() { "course" } else { &slug }, hasher.finish() as u16)
}

/// Rebuilds the (multi-course) search index without blocking the command.
/// The PDF/viewer path goes through Tauri's `asset://` protocol, whose scope is
/// fixed in tauri.conf.json. Courses can live anywhere on disk, so extend the
/// scope at runtime for every course we know about.
pub fn allow_course_assets(app: &AppHandle, path: &std::path::Path) {
    if let Err(e) = app.asset_protocol_scope().allow_directory(path, true) {
        eprintln!("[assets] cannot allow {}: {e}", path.display());
    }
}

fn rebuild_index_in_background(app: &AppHandle) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = handle.state::<AppState>();
        match state.ensure_course_index() {
            Ok(0) => eprintln!("[course-index] up to date"),
            Ok(n) => eprintln!("[course-index] rebuilt {n} chunks"),
            Err(e) => eprintln!("[course-index] failed: {e}"),
        }
    });
}

/// Where the bundled default course reads its `index.json`/`courseware.json`.
/// Dev runs read it from the source tree; a bundled app ships it as a resource
/// (or falls back to an app-data subdirectory so the binary never embeds the
/// build machine's source path).
fn default_data_dir(app: &AppHandle, app_data_dir: &std::path::Path) -> std::path::PathBuf {
    #[cfg(debug_assertions)]
    {
        let _ = (app, app_data_dir);
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("src")
            .join("data")
    }
    #[cfg(not(debug_assertions))]
    {
        if let Ok(resources) = app.path().resource_dir() {
            let shipped = resources.join("data");
            if shipped.is_dir() {
                return shipped;
            }
        }
        app_data_dir.join("data")
    }
}

pub fn build_state(app: &AppHandle) -> Result<AppState, String> {
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("cannot resolve app data dir: {e}"))?;

    // In dev, index.json lives in ../src/data relative to the crate. In a
    // bundled app it ships as a resource; MATRIX_STUDY_DATA_DIR can point
    // anywhere.
    let data_dir = match std::env::var("MATRIX_STUDY_DATA_DIR") {
        Ok(d) => std::path::PathBuf::from(d),
        Err(_) => default_data_dir(app, &app_data_dir),
    };

    let home = dirs::home_dir()
        .ok_or_else(|| "cannot resolve home directory".to_string())?;

    let (media_dir, default_title) = default_course_dir(&app_data_dir);
    let library_path = app_data_dir.join(crate::courses::LIBRARY_FILE);
    let mut library = crate::courses::load_or_migrate(
        &library_path,
        media_dir,
        data_dir.clone(),
        &default_title,
    )?;
    // Startup resilience: the selected course's folder may have been moved or
    // deleted since the last run. Fall back to any course that still exists
    // (and persist the re-pointing) instead of refusing to boot.
    if let Some(new_id) = library.ensure_active_available() {
        eprintln!("[startup] 所选课程目录缺失，已回退到课程 {new_id}");
        library.save(&library_path)?;
    }
    let course = library
        .active()
        .cloned()
        .ok_or_else(|| "library has no active course".to_string())?;
    match AppState::with_course(course, library_path, app_data_dir.clone(), home.clone()) {
        Ok(state) => Ok(state),
        Err(e) => {
            // Last resort: every registered course directory is gone. Boot
            // with the default media dir so the app still opens and courses
            // can be re-imported / removed from the library.
            eprintln!("[startup] 没有可用的课程目录（{e}）；使用默认媒体目录启动");
            let (media_dir, _) = default_course_dir(&app_data_dir);
            AppState::with_media_server(media_dir, data_dir, app_data_dir, home)
        }
    }
}

/// 划词标注：一次调用返回译文 + 解释，按内容指纹缓存。
#[tauri::command]
pub async fn annotate_text(
    state: tauri::State<'_, AppState>,
    text: String,
) -> Result<crate::annotation::TextAnnotation, String> {
    state.annotate_text(&text).await
}

/// 精读：难句拆解 + 写法学习（论文划词工具条）。带 `source` 时精读结果同时
/// 存入英语学习知识库；入库失败整次调用报错，不让卡片悄悄丢掉。
#[tauri::command]
pub async fn close_read_text(
    state: tauri::State<'_, AppState>,
    sentence: String,
    context: Option<String>,
    source: Option<crate::reading::ReadingSource>,
) -> Result<crate::annotation::CloseReading, String> {
    let reading = state.close_read_text(&sentence, context.as_deref()).await?;
    if let Some(source) = source.as_ref() {
        state.save_reading(source, &sentence, &reading)?;
    }
    Ok(reading)
}

/// 英语学习知识库：精读卡片，最新的在前。`course_id` 只看一篇，`query` 全文检索。
#[tauri::command]
pub async fn list_readings(
    state: tauri::State<'_, AppState>,
    course_id: Option<String>,
    query: Option<String>,
) -> Result<Vec<crate::reading::ReadingCard>, String> {
    // 老卡片缺的音标先补齐（新卡片优先，一次最多一批）；补不到不影响列表。
    if let Err(err) = state.backfill_reading_phonetics().await {
        eprintln!("[phonetics] backfill failed: {err}");
    }
    state.open_store()?.list_readings(course_id.as_deref(), query.as_deref())
}

#[tauri::command]
pub fn delete_reading(state: tauri::State<'_, AppState>, id: i64) -> Result<bool, String> {
    state.open_store()?.delete_reading(id)
}

/// 导出成 Obsidian 兼容的 Markdown 文件夹：一句型、一词、一句各一个文件，
/// `[[双链]]` 互相指向，外加一份目录。只清理上一次导出的文件。
#[tauri::command]
pub fn export_readings_obsidian(
    state: tauri::State<'_, AppState>,
    dir: String,
    course_id: Option<String>,
) -> Result<crate::reading::ExportReport, String> {
    let store = state.open_store()?;
    let cards = store.list_readings(course_id.as_deref(), None)?;
    if cards.is_empty() {
        return Err("知识库还是空的，先精读几句".into());
    }
    let library = state.library()?;
    let titles: std::collections::HashMap<String, String> =
        library.courses.iter().map(|course| (course.id.clone(), course.title.clone())).collect();
    crate::reading::export_obsidian(
        std::path::Path::new(&dir),
        &cards,
        &|id| titles.get(id).cloned().unwrap_or_else(|| id.to_string()),
    )
}

/// 划词自动翻译：同一段文本只调用一次模型，之后走本地缓存。
#[tauri::command]
pub async fn translate_text(state: tauri::State<'_, AppState>, text: String) -> Result<String, String> {
    state.translate_text(&text).await
}

/// 批量即时翻译（arXiv 列表标题/作者）：一次请求翻译整页，逐条缓存；
/// 已经是中文或太短的条目返回 null。
#[tauri::command]
pub async fn translate_many(
    state: tauri::State<'_, AppState>,
    texts: Vec<String>,
) -> Result<Vec<Option<String>>, String> {
    state.translate_many(&texts).await
}

/// AI 资讯日报：把当前频道的条目交给模型生成中文简报（单次 LLM 调用）。
#[tauri::command]
pub async fn news_digest(
    state: tauri::State<'_, AppState>,
    papers: Vec<crate::paper::FeedPaper>,
) -> Result<String, String> {
    let prompt = crate::news::build_digest_prompt(&papers, crate::news::DIGEST_MAX_PAPERS);
    state.news_digest(&prompt).await
}

/// A finished line of [`translate_document`]: `index` points at the request's
/// `texts`, `text` is the Chinese. Lines arrive while the request is still
/// running, in the order the model finished them.
#[derive(Clone, Debug, serde::Serialize)]
pub struct TranslatedLine {
    pub index: usize,
    pub text: String,
}

/// Streaming translation for a whole document: the untranslated passages are
/// sent in slices. Each finished line is sent to this request's channel so
/// readers can show paragraphs progressively. The result includes cached lines.
#[tauri::command]
pub async fn translate_document(
    state: tauri::State<'_, AppState>,
    texts: Vec<String>,
    on_line: tauri::ipc::Channel<TranslatedLine>,
) -> Result<Vec<Option<String>>, String> {
    state
        .translate_many_streaming(&texts, move |index, text| {
            let _ = on_line.send(TranslatedLine { index, text });
        })
        .await
}

#[tauri::command]
pub fn list_highlights(
    state: tauri::State<'_, AppState>,
    course_id: Option<String>,
    page: Option<i64>,
) -> Result<Vec<crate::highlight::Highlight>, String> {
    let course_id = course_id
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| state.course().id);
    state.open_store()?.list_highlights(&course_id, page)
}

#[tauri::command]
pub fn save_highlight(
    state: tauri::State<'_, AppState>,
    course_id: String,
    pdf_page: i64,
    text: String,
    rect: crate::highlight::HighlightRect,
    section: Option<String>,
    color: Option<String>,
    note: Option<String>,
    translation: Option<String>,
    explanation: Option<String>,
    question: Option<String>,
    close_reading: Option<crate::annotation::CloseReading>,
    answer: Option<String>,
) -> Result<crate::highlight::Highlight, String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let mut highlight = crate::highlight::new_highlight(
        &course_id,
        pdf_page,
        section.filter(|s| !s.is_empty()),
        &text,
        rect,
        color.as_deref().unwrap_or("yellow"),
        now,
    )?;
    if let Some(note) = note.as_deref() {
        crate::highlight::set_note(&mut highlight, note)?;
    }
    crate::highlight::set_annotation(
        &mut highlight,
        translation.as_deref().unwrap_or(""),
        explanation.as_deref().unwrap_or(""),
    );
    if let Some(question) = question.as_deref() {
        crate::highlight::set_question(&mut highlight, question)?;
    }
    if let Some(answer) = answer.as_deref() {
        crate::highlight::set_answer(&mut highlight, "", answer)?;
    }
    if let Some(reading) = close_reading.as_ref() {
        crate::highlight::set_close_reading(&mut highlight, reading);
    }
    state.open_store()?.insert_highlight(&highlight)?;
    Ok(highlight)
}

/// 把精读结果挂到一条已有的高亮上（比如先高亮、后精读）。
#[tauri::command]
pub fn attach_close_reading(
    state: tauri::State<'_, AppState>,
    id: String,
    close_reading: crate::annotation::CloseReading,
) -> Result<bool, String> {
    state.open_store()?.update_highlight_close_reading(&id, &close_reading)
}

#[tauri::command]
pub fn attach_annotation(
    state: tauri::State<'_, AppState>,
    id: String,
    translation: String,
    explanation: String,
    question: Option<String>,
) -> Result<bool, String> {
    let question = question.unwrap_or_default();
    if question.chars().count() > crate::highlight::MAX_NOTE_CHARS {
        return Err(format!(
            "疑问过长（上限 {} 字）",
            crate::highlight::MAX_NOTE_CHARS
        ));
    }
    state
        .open_store()?
        .update_highlight_annotation(&id, &translation, &explanation, &question)
}

#[tauri::command]
pub fn update_highlight_note(
    state: tauri::State<'_, AppState>,
    id: String,
    note: String,
) -> Result<bool, String> {
    if note.chars().count() > crate::highlight::MAX_NOTE_CHARS {
        return Err(format!(
            "笔记过长（上限 {} 字）",
            crate::highlight::MAX_NOTE_CHARS
        ));
    }
    state.open_store()?.update_highlight_note(&id, note.trim())
}

#[tauri::command]
pub fn delete_highlight(state: tauri::State<'_, AppState>, id: String) -> Result<bool, String> {
    state.open_store()?.delete_highlight(&id)
}

/// 把 AI 对这段话的回答记在高亮上（批注卡与「高亮与笔记」里都能看到）。
#[tauri::command]
pub fn set_highlight_answer(
    state: tauri::State<'_, AppState>,
    id: String,
    question: Option<String>,
    answer: String,
) -> Result<bool, String> {
    let (question, answer) =
        crate::highlight::checked_answer(question.as_deref().unwrap_or(""), &answer)?;
    state.open_store()?.update_highlight_answer(&id, &question, &answer)
}

/// 改一条高亮的颜色。
#[tauri::command]
pub fn set_highlight_color(
    state: tauri::State<'_, AppState>,
    id: String,
    color: String,
) -> Result<bool, String> {
    state.open_store()?.update_highlight_color(&id, &color)
}


/// Imports a PDF the user already has on disk as a paper course. The file is
/// copied next to the arXiv imports (`<base>/<file stem>/paper.pdf`) so the
/// library only ever deals with self-contained course folders.
///
/// `pdf_path` is the source file; `base_dir` is optional and defaults to the
/// same folder `import_paper` uses.
#[tauri::command]
pub async fn import_local_paper(
    app: AppHandle,
    state: State<'_, AppState>,
    pdf_path: String,
    base_dir: Option<String>,
) -> Result<crate::courses::Course, String> {
    import_local_paper_impl(&app, &state, &pdf_path, base_dir).await
}

pub(crate) async fn import_local_paper_impl(
    app: &AppHandle,
    state: &AppState,
    pdf_path: &str,
    base_dir: Option<String>,
) -> Result<crate::courses::Course, String> {
    static LOCAL_IMPORT_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let src = std::path::Path::new(pdf_path);
    let file_name = src
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "请选择一个 PDF 文件".to_string())?;
    if !src.is_file() {
        return Err(format!("找不到文件：{file_name}"));
    }
    let is_pdf = src
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    if !is_pdf {
        return Err("只支持 PDF 文件".to_string());
    }
    let _permit = LOCAL_IMPORT_LOCK.lock().await;

    let base = base_dir
        .map(std::path::PathBuf::from)
        .unwrap_or_else(paper_base_dir);
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("paper")
        .trim()
        .to_string();
    let dir = unique_course_dir(&base, &stem);
    let data = dir.join("data");
    std::fs::create_dir_all(&data).map_err(|e| format!("无法创建论文目录：{e}"))?;

    let progress = |stage: &str, detail: String| {
        let _ = app.emit(
            "paper-progress",
            serde_json::json!({ "stage": stage, "detail": detail }),
        );
    };
    progress("pdf", format!("正在复制 {file_name}…"));
    let pdf_path = dir.join(crate::paper::PDF_FILE);
    std::fs::copy(src, &pdf_path).map_err(|e| format!("无法复制 PDF：{e}"))?;

    progress("text", "正在抽取页面文字…".to_string());
    let extract_path = pdf_path.clone();
    let pages = tauri::async_runtime::spawn_blocking(move || crate::paper::pdf_page_texts(&extract_path))
        .await
        .map_err(|e| format!("解析 PDF 失败：{e}"))??;
    let outline_src = pdf_path.clone();
    let outline = tauri::async_runtime::spawn_blocking(move || crate::pdf_outline::pdf_outline(&outline_src, 64))
        .await
        .map_err(|e| format!("读取目录失败：{e}"))?;

    let meta = crate::paper::local_paper_meta(&pages, &stem);
    progress(
        "index",
        format!("正在整理 {} 页正文…", pages.len()),
    );
    let (index, sections) = crate::paper::compose_local(&meta, &pages, &outline);
    std::fs::write(
        data.join("index.json"),
        serde_json::to_string_pretty(&index).map_err(|e| format!("无法生成索引：{e}"))?,
    )
    .map_err(|e| format!("无法写入索引：{e}"))?;
    crate::paper::write_text(&data, &sections)?;
    crate::paper::write_meta(&data, &meta)?;
    std::fs::write(
        dir.join(crate::courses::COURSE_FILE),
        serde_json::to_string_pretty(&serde_json::json!({
            "title": meta.title,
            "instructor": meta.authors.join(", "),
            "source": meta.source_url,
            "kind": "paper",
        }))
        .map_err(|e| format!("无法生成论文信息：{e}"))?,
    )
    .map_err(|e| format!("无法写入论文信息：{e}"))?;

    progress(
        "register",
        format!(
            "{} 章 / {} 节，{} 页",
            index.chapters.len(),
            index.chapters.iter().map(|c| c.sections.len()).sum::<usize>(),
            pages.len(),
        ),
    );
    let instructor = if meta.authors.is_empty() {
        None
    } else {
        Some(meta.authors.join(", "))
    };
    register_course(app, state, &dir, Some(meta.title.clone()), instructor, "paper")
}

/// Saves a generated image to a user-chosen location via the native save
/// dialog. `src` is the absolute local path decoded from the asset URL in
/// the persisted markdown. Returns the chosen destination path so the
/// frontend can confirm it.
#[tauri::command]
pub async fn save_generated_image(app: AppHandle, src: String) -> Result<String, String> {
    use tauri_plugin_dialog::DialogExt;
    let source = std::path::PathBuf::from(&src);
    if !source.is_file() {
        return Err(format!("图片文件不存在：{src}"));
    }
    let default_name = source
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "generated.png".to_string());
    // blocking_save_file pumps the macOS event loop internally and must not
    // run on the main thread; async commands execute on worker threads.
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_file_name(&default_name)
            .blocking_save_file()
    })
    .await
    .map_err(|e| format!("对话框调度失败：{e}"))?;
    let Some(dest) = picked else {
        return Err("已取消保存".to_string());
    };
    let dest = dest.into_path().map_err(|e| format!("路径解析失败：{e}"))?;
    let copied = std::fs::copy(&source, &dest).map_err(|e| format!("写入失败：{e}"))?;
    Ok(format!("{} ({} bytes)", dest.to_string_lossy(), copied))
}
