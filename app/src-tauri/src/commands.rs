//! Tauri command entry points. Thin wrappers over [`crate::service::AppState`].
//!
//! All real logic lives in `service.rs` so it can be unit-tested without a
//! running WebView. These functions handle argument conversion, managed state,
//! and emitting streaming chat events.

use crate::config::LlmConfig;
use crate::llm::{self, ChatInput, Image, SseEvent};
use crate::paths::AssetKind;
use crate::service::AppState;
use crate::settings::ManualOverride;
use serde::Deserialize;
use tauri::{AppHandle, Emitter, Manager, State};

/// Default media root (videos + PDF). Can be overridden with the
/// `MATRIX_STUDY_MEDIA_DIR` environment variable for development.
const DEFAULT_MEDIA_DIR: &str = "/Users/hangl/Videos/MatrixTheory-Bilibili";

fn parse_kind(kind: &str) -> Result<AssetKind, String> {
    match kind {
        "pdf" => Ok(AssetKind::Pdf),
        "video" => Ok(AssetKind::Video),
        "transcript" => Ok(AssetKind::Transcript),
        other => Err(format!("unknown asset kind: {other}")),
    }
}

#[tauri::command]
pub fn load_index(state: State<'_, AppState>) -> Result<crate::models::Index, String> {
    state.load_index()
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

/// Frontend payload for a chat turn. Mirrors the public (camelCase) shape.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatRequest {
    pub question: String,
    #[serde(default)]
    pub transcript_context: Option<String>,
    #[serde(default)]
    pub images: Vec<ImageInput>,
}

#[derive(Debug, Deserialize)]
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

impl From<ChatRequest> for ChatInput {
    fn from(r: ChatRequest) -> Self {
        ChatInput {
            question: r.question,
            transcript_context: r.transcript_context,
            images: r.images.into_iter().map(Into::into).collect(),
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

#[tauri::command]
pub async fn chat(
    app: AppHandle,
    state: State<'_, AppState>,
    request: ChatRequest,
) -> Result<(), String> {
    let endpoint = state.chat_endpoint()?;
    let input: ChatInput = request.into();

    // Spawn the streaming work so the command resolves promptly; chunks are
    // delivered as events.
    eprintln!(
        "[chat] -> {} model={} vision={} question_len={}",
        endpoint.base_url,
        endpoint.model,
        endpoint.vision,
        input.question.len()
    );
    tokio::spawn(async move {
        let stream = match llm::stream_chat(&endpoint, &input).await {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[chat] stream setup failed: {e}");
                let _ = app.emit("chat://event", ChatEvent::Error { message: e });
                return;
            }
        };
        futures_util::pin_mut!(stream);
        use futures_util::StreamExt;
        while let Some(item) = stream.next().await {
            let event = match item {
                Ok(SseEvent::TextDelta(text)) => ChatEvent::Chunk { text },
                Ok(SseEvent::Truncated) => ChatEvent::Truncated,
                Ok(SseEvent::Done) => ChatEvent::Done,
                Ok(SseEvent::Error(message)) => ChatEvent::Error { message },
                Err(message) => ChatEvent::Error { message },
            };
            let is_done = matches!(event, ChatEvent::Done | ChatEvent::Error { .. });
            if app.emit("chat://event", event).is_err() {
                break; // frontend went away
            }
            if is_done {
                break;
            }
        }
    });

    Ok(())
}

/// Builds production state, honoring environment overrides for the media and
/// data directories (useful in development).
pub fn build_state(app: &AppHandle) -> Result<AppState, String> {
    let media_dir = std::env::var("MATRIX_STUDY_MEDIA_DIR")
        .unwrap_or_else(|_| DEFAULT_MEDIA_DIR.to_string());

    // In dev, index.json lives in ../src/data relative to the crate. In a
    // bundled app it ships as a resource; MATRIX_STUDY_DATA_DIR can point
    // anywhere.
    let data_dir = match std::env::var("MATRIX_STUDY_DATA_DIR") {
        Ok(d) => std::path::PathBuf::from(d),
        Err(_) => {
            let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            manifest.join("..").join("src").join("data")
        }
    };

    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("cannot resolve app data dir: {e}"))?;

    let home = dirs::home_dir()
        .ok_or_else(|| "cannot resolve home directory".to_string())?;

    Ok(AppState::with_media_server(
        media_dir,
        data_dir,
        app_data_dir,
        home,
    )?)
}
