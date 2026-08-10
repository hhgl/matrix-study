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
    /// Chat is rotating to another provider because the current one errored.
    /// Always paired with either a subsequent `Chunk` (the retry succeeded)
    /// or a terminal `Error` (the retry also failed).
    #[serde(rename_all = "camelCase")]
    Switched { provider_name: String, model: String },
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
    let input: ChatInput = request.into();
    let max_attempts = state.effective_providers().len().max(1);
    eprintln!(
        "[chat] request question_len={} max_attempts={}",
        input.question.len(), max_attempts
    );

    // The retry loop lives in a spawned task. We re-acquire the managed
    // state inside the task via `app.state::<AppState>()` because the
    // borrowed `state: State<'_, AppState>` from the command arg is not
    // `'static`. AppHandle owns the managed state, so a fresh borrow is
    // valid for the rest of the spawned future.
    tokio::spawn(async move {
        let mut last_err: Option<String> = None;
        let mut any_succeeded = false;

        'outer_attempt: for attempt in 0..max_attempts {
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
            eprintln!(
                "[chat] attempt={} provider={} model={}",
                attempt, endpoint.provider_name, endpoint.model
            );

            // If this isn't the first attempt, announce the switch to the UI.
            if attempt > 0 {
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

            let stream = match llm::stream_chat(
                &ChatEndpoint {
                    base_url: endpoint.base_url.clone(),
                    auth_token: endpoint.auth_token.clone(),
                    model: endpoint.model.clone(),
                    system: crate::service::SYSTEM_PROMPT.to_string(),
                    vision,
                },
                &input,
            )
            .await
            {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("[chat] attempt {attempt} setup failed: {e}");
                    last_err = Some(format!("{e}"));
                    let state = app.state::<AppState>();
                    if let Ok((_, idx, _)) = state.next_endpoint() {
                        state.mark_failed(idx);
                    }
                    continue;
                }
            };

            // Stream is open; record this as the live selection.
            app.state::<AppState>().set_last_selection(endpoint.clone());
            any_succeeded = true;

            let mut had_success = false;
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

                // Mid-stream Error: record failure, mark provider, and continue to next provider.
                if let ChatEvent::Error { ref message } = event {
                    last_err = Some(message.clone());
                    let state = app.state::<AppState>();
                    if let Ok((_, idx, _)) = state.next_endpoint() {
                        state.mark_failed(idx);
                    }
                    continue 'outer_attempt;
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
                eprintln!("[chat] attempt {attempt} produced no chunks; marking failed");
                let state = app.state::<AppState>();
                if let Ok((_, idx, _)) = state.next_endpoint() {
                    state.mark_failed(idx);
                }
                continue 'outer_attempt;
            }
            return;
        }

        // All providers exhausted without any succeeding.
        if !any_succeeded {
            let msg = last_err.unwrap_or_else(|| "all providers failed".to_string());
            let _ = app.emit(
                "chat://event",
                ChatEvent::Error {
                    message: format!("两个 provider 都不可用: {msg}"),
                },
            );
        }
    });

    Ok(())
}

#[cfg(test)]
mod tests {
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
