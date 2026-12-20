//! Image generation via the MaiziAI (OpenAI-compatible) Images API.
//!
//! The chat model never calls this directly: it emits a `[[GEN_IMAGE: …]]`
//! marker (taught in the paper chat system prompt), the chat task strips the
//! marker and submits an async task on the `/v1` endpoint here,
//! then emits the finished markdown to the UI. Keeping the key and the HTTP
//! call in Rust means the webview never sees the credential.
//!
//! The `/v2` synchronous endpoint hangs ~75s and dies on this user's
//! network path (observed twice), so the async `/v1` submit + poll flow is
//! the only one wired up.

use crate::settings::ImageGenConfig;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct V2Response {
    #[serde(default)]
    data: Vec<V2Image>,
}

#[derive(Debug, Deserialize)]
struct V2Image {
    #[serde(default)]
    url: Option<String>,
    #[serde(default, rename = "b64_json")]
    data_base64: Option<String>,
}

/// Fixed style requirements appended to every generation prompt so all
/// images share one visual language (user-specified): rich labeled diagrams,
/// pure white background, big-tech professional polish, crisp readable
/// text, and never invented text.
pub const STYLE_SUFFIX: &str = "统一风格要求：学术示意图，图文并茂，构图均衡、留白适度；纯白色背景，无阴影杂物；科技大厂技术博客的稳健专业气质，配色克制（1-2 个主色 + 灰阶）；图内文字必须清晰可读——无衬线字体、较大字号、高对比度，文字宁少勿多；严禁臆造文字：只标注提示词中明确提到的概念，不认识的术语不要标注，不得出现乱码或伪文字；领域语境为无线通信、AI 智能体、Transformer 大模型，术语用标准学术缩写（如 BS、UE、MDP、KV Cache）。";

/// Combines the marker prompt with the fixed style suffix.
pub fn build_generation_prompt(marker_prompt: &str) -> String {
    format!("{marker_prompt}\n\n{STYLE_SUFFIX}")
}

/// Submits one async generation task (v1) and returns its id. The submit
/// call answers in under a second; the actual render happens server-side
/// where a poll — not a held-open connection — collects the result. This
/// shape survives networks that kill long idle connections (~75s here),
/// which made the synchronous /v2 endpoint unusable.
pub async fn submit_task(
    cfg: &ImageGenConfig,
    prompt: &str,
) -> Result<String, String> {
    let url = format!("{}/v1/images/generations", cfg.base_url.trim_end_matches('/'));
    let body = serde_json::json!({
        "model": cfg.model,
        "prompt": build_generation_prompt(prompt),
        "n": 1,
        "size": cfg.size,
        "resolution": cfg.resolution,
        "quality": cfg.quality,
        "output_format": "png",
    });
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| format!("client: {e}"))?;
    let resp = client
        .post(&url)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {}", cfg.api_key.trim()))
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("生图请求失败：{e}"))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| format!("读取生图响应失败：{e}"))?;
    if !status.is_success() {
        return Err(api_error_message(&text, status));
    }
    parse_submit_response(&text)
}

/// Extracts the API's own error message from a body, falling back to the
/// HTTP status. Tries `{error:{message}}` (OpenAI style) then `{detail}`
/// (FastAPI style), then a truncated raw body.
fn api_error_message(body: &str, status: reqwest::StatusCode) -> String {
    #[derive(Deserialize)]
    struct ErrShape {
        error: ErrBody,
    }
    #[derive(Deserialize)]
    struct ErrBody {
        message: Option<serde_json::Value>,
    }
    #[derive(Deserialize)]
    struct DetailShape {
        detail: Option<serde_json::Value>,
    }
    let value_of = |v: serde_json::Value| match v {
        serde_json::Value::String(s) => s,
        other => other.to_string(),
    };
    let msg = serde_json::from_str::<ErrShape>(body)
        .ok()
        .and_then(|e| e.error.message)
        .or_else(|| {
            serde_json::from_str::<DetailShape>(body)
                .ok()
                .and_then(|d| d.detail)
        })
        .map(value_of);
    let raw = msg.unwrap_or_else(|| body.chars().take(300).collect());
    format!("生图 HTTP {status}：{raw}")
}

#[derive(Debug, Deserialize)]
struct SubmitResponse {
    data: Vec<SubmitEntry>,
}

#[derive(Debug, Deserialize)]
struct SubmitEntry {
    task_id: String,
}

/// Observed live shape:
/// `{"created":…,"data":[{"task_id":"…","status":"pending",…}],"usage":{…}}`
pub fn parse_submit_response(body: &str) -> Result<String, String> {
    let parsed: SubmitResponse =
        serde_json::from_str(body).map_err(|e| format!("生图提交响应解析失败：{e}"))?;
    parsed
        .data
        .into_iter()
        .next()
        .map(|e| e.task_id)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| "生图提交响应中没有任务 ID".into())
}

#[derive(Debug, Deserialize)]
struct TaskResponse {
    status: String,
    #[serde(default)]
    progress: Option<u32>,
    #[serde(default)]
    result_urls: Option<Vec<String>>,
    #[serde(default)]
    error_msg: Option<String>,
}

/// One poll step: `Continue` while the render is still running, `Done` with
/// the first hosted URL on completion, `Failed` with the API's message.
#[derive(Debug)]
pub enum PollStep {
    Continue,
    Done(String),
    Failed(String),
}

/// Observed live shape:
/// `{"id":"…","status":"processing|completed|failed","progress":0-100,
///   "result_urls":["https://…png"],"error_msg":null,…}`
pub fn parse_task_response(body: &str) -> Result<PollStep, String> {
    let parsed: TaskResponse =
        serde_json::from_str(body).map_err(|e| format!("任务响应解析失败：{e}"))?;
    match parsed.status.as_str() {
        "pending" | "queued" | "submitted" | "processing" | "running" => Ok(PollStep::Continue),
        "completed" | "succeeded" => {
            let url = parsed
                .result_urls
                .unwrap_or_default()
                .into_iter()
                .find(|u| !u.is_empty())
                .ok_or_else(|| "生图完成但没有返回图片 URL".to_string())?;
            Ok(PollStep::Done(url))
        }
        other => Err(parsed
            .error_msg
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| format!("生图任务失败：{other}"))),
    }
}

/// Submits, polls every ~3s (up to five minutes), and returns the hosted
/// result URL. Poll requests are independent connections, so a network that
/// drops long-held sockets cannot lose the task.
pub async fn generate(cfg: &ImageGenConfig, prompt: &str) -> Result<String, String> {
    let task_id = submit_task(cfg, prompt).await?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("client: {e}"))?;
    let url = format!("{}/v1/tasks/{task_id}", cfg.base_url.trim_end_matches('/'));
    // 100 polls x 3s ≈ 5 min: the observed render took ~25s; leave headroom.
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        let resp = client
            .get(&url)
            .header("authorization", format!("Bearer {}", cfg.api_key.trim()))
            .send()
            .await;
        let text = match resp {
            Ok(r) => r.text().await.unwrap_or_default(),
            // One dropped poll is not a failed task; keep polling.
            Err(_) => continue,
        };
        if text.is_empty() {
            continue;
        }
        match parse_task_response(&text) {
            Ok(PollStep::Continue) => continue,
            Ok(PollStep::Done(u)) => return Ok(u),
            Ok(PollStep::Failed(m)) => return Err(m),
            Err(e) => return Err(e),
        }
    }
    Err("生图超时：任务 5 分钟未完成".into())
}

/// Downloads the finished PNG into the app data dir so the persisted
/// markdown survives CDN cleanup and offline use. Caller falls back to the
/// remote URL when this fails (flaky CDN observed once: SSL reset).
pub async fn download_png(url: &str) -> Result<Vec<u8>, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| format!("client: {e}"))?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("下载生成图片失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("下载生成图片 HTTP {}", resp.status()));
    }
    resp.bytes().await.map(|b| b.to_vec()).map_err(|e| format!("读取生成图片失败：{e}"))
}

/// Marker the chat model emits to request one image. Returns the full marker
/// text and the inner prompt, capped at two per answer so a runaway loop
/// cannot spend unbounded credits.
pub fn extract_markers(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("[[GEN_IMAGE:") {
        let after = &rest[start + "[[GEN_IMAGE:".len()..];
        let Some(end_rel) = after.find("]]") else { break };
        let prompt = after[..end_rel].trim().to_string();
        let full_len = "[[GEN_IMAGE:".len() + end_rel + "]]".len();
        if !prompt.is_empty() {
            out.push((rest[start..start + full_len].to_string(), prompt));
            if out.len() == 2 {
                break;
            }
        }
        rest = &rest[start + full_len..];
    }
    out
}

/// Markdown that the chat bubble renders and the store persists. Local files
/// must go through Tauri's asset protocol; on macOS/WKWebView the webview URL
/// is `asset://localhost/<percent-encoded absolute path>` (same shape
/// `convertFileSrc` produces, encoded here so the persisted text renders
/// identically after a restart).
/// Percent-encodes an absolute path for the `asset://` custom scheme.
pub fn asset_url(path: &std::path::Path) -> String {
    let encoded = path
        .to_string_lossy()
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"()-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{:02X}", b)
            }
        })
        .collect::<String>();
    format!("asset://localhost/{encoded}")
}

pub fn local_image_markdown(path: &std::path::Path, alt: &str) -> String {
    format!("![{alt}]({})", asset_url(path))
}

/// Degraded placeholder shown when no image API key is configured.
pub const IMAGE_KEY_HINT: &str = "（未配置生图 API：请在 设置 → 生图 API 填写 API Key）";

/// Saves downloaded image bytes into `dir` with a unique stamp filename.
/// Pure file I/O so both the chat path and the research path can share it.
pub fn save_png(dir: &std::path::Path, bytes: &[u8]) -> Result<std::path::PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("mkdir: {e}"))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let path = dir.join(format!("gen-{stamp}-{}.png", std::process::id()));
    std::fs::write(&path, bytes).map_err(|e| format!("write: {e}"))?;
    Ok(path)
}

/// Resolves one `[[GEN_IMAGE: prompt]]` marker into rendered markdown: local
/// PNG copy first, hosted-URL fallback when the download flakes, a hint
/// without a key, and the generation error otherwise. Shared by the paper
/// chat path (`finalize_images`) and the research path (`run_turn`).
pub async fn resolve_marker(
    cfg: &ImageGenConfig,
    prompt: &str,
    save: &(dyn Fn(&[u8]) -> Result<std::path::PathBuf, String> + Send + Sync),
) -> String {
    if !cfg.is_configured() {
        return IMAGE_KEY_HINT.to_string();
    }
    match generate(cfg, prompt).await {
        Ok(url) => match download_png(&url).await {
            Ok(bytes) => save(&bytes)
                .map(|path| local_image_markdown(&path, "生成图片"))
                .unwrap_or_else(|e| format!("（保存生成图片失败：{e}）")),
            Err(_) => format!("![生成图片]({url})"),
        },
        Err(e) => format!("（生图失败：{e}）"),
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::ImageGenConfig;

    fn unconfigured() -> ImageGenConfig {
        ImageGenConfig {
            base_url: String::new(),
            api_key: String::new(),
            model: String::new(),
            resolution: "1K".into(),
            size: "auto".into(),
            quality: "auto".into(),
        }
    }

    #[tokio::test]
    async fn resolve_marker_hints_without_key() {
        let cfg = unconfigured();
        let markdown = super::resolve_marker(
            &cfg,
            "拓扑示意",
            &|_| Ok(std::path::PathBuf::from("/tmp/x.png")),
        )
        .await;
        assert_eq!(markdown, super::IMAGE_KEY_HINT);
    }

    #[test]
    fn save_png_writes_bytes_with_unique_name() {
        let dir = std::env::temp_dir().join(format!("mz-img-{}", std::process::id()));
        let bytes = b"png-bytes".to_vec();
        let path = super::save_png(&dir, &bytes).expect("save png");
        assert!(path.is_file());
        assert_eq!(path.extension().and_then(|e| e.to_str()), Some("png"));
        assert_eq!(std::fs::read(&path).expect("read back"), bytes);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn generation_prompt_carries_style_suffix() {
        let p = build_generation_prompt("a CNN diagram");
        assert!(p.starts_with("a CNN diagram\n\n统一风格要求"), "{p}");
        assert!(p.contains("白色背景") && p.contains("严禁臆造文字"));
    }

    #[test]
    fn parses_submit_response_task_id() {
        let body = r#"{"created":1797604805,"data":[{"task_id":"abc-123","status":"pending",
            "display_status":"submitted"}],"usage":{"total_cost":0.0081}}"#;
        assert_eq!(parse_submit_response(body).unwrap(), "abc-123");
    }

    #[test]
    fn rejects_submit_without_task_id() {
        assert!(parse_submit_response(r#"{"data":[]}"#).is_err());
        assert!(parse_submit_response("not json").is_err());
    }

    #[test]
    fn completed_task_yields_first_url() {
        let body = r#"{"id":"t","status":"completed","progress":100,
            "result_urls":["https://cdn/a.png","https://cdn/b.png"],"error_msg":null}"#;
        match parse_task_response(body).unwrap() {
            PollStep::Done(url) => assert_eq!(url, "https://cdn/a.png"),
            other => panic!("expected done, got {other:?}"),
        }
    }

    #[test]
    fn processing_states_continue_polling() {
        for status in ["pending", "submitted", "processing", "running"] {
            let body = format!(r#"{{"status":"{status}","progress":10}}"#);
            assert!(
                matches!(parse_task_response(&body).unwrap(), PollStep::Continue),
                "{status}"
            );
        }
    }

    #[test]
    fn failed_task_surfaces_error_message() {
        let body = r#"{"status":"failed","error_msg":"内容违规"}"#;
        let err = parse_task_response(body).unwrap_err();
        assert!(err.contains("内容违规"), "{err}");
    }

    #[test]
    fn completed_without_urls_is_an_error() {
        let body = r#"{"status":"completed","result_urls":null}"#;
        assert!(parse_task_response(body).is_err());
    }

    #[test]
    fn error_body_message_extracted_for_http_failures() {
        let openai = r#"{"error":{"message":"insufficient quota"}}"#;
        assert!(api_error_message(openai, reqwest::StatusCode::UNAUTHORIZED).contains("insufficient quota"));
        let fastapi = r#"{"detail":"Invalid API key"}"#;
        assert!(api_error_message(fastapi, reqwest::StatusCode::UNAUTHORIZED).contains("Invalid API key"));
        assert!(api_error_message("plain", reqwest::StatusCode::BAD_REQUEST).contains("HTTP 400"));
    }

    #[test]
    fn extracts_markers_with_prompts() {
        let text = "好的。\n[[GEN_IMAGE: a CNN diagram]] 看图。";
        let markers = extract_markers(text);
        assert_eq!(markers.len(), 1);
        assert_eq!(markers[0].1, "a CNN diagram");
        assert!(markers[0].0.starts_with("[[GEN_IMAGE:") && markers[0].0.ends_with("]]"));
    }

    #[test]
    fn caps_markers_at_two_and_skips_empty_prompts() {
        let text = "[[GEN_IMAGE:a]][[GEN_IMAGE:b]][[GEN_IMAGE:c]][[GEN_IMAGE: ]]";
        let markers = extract_markers(text);
        assert_eq!(markers.len(), 2);
        assert_eq!(markers[1].1, "b");
    }

    #[test]
    fn leaves_unclosed_marker_unmatched() {
        assert!(extract_markers("text [[GEN_IMAGE: partial").is_empty());
    }

    #[test]
    fn percent_encodes_local_paths() {
        let p = std::path::Path::new("/tmp/a b/gen 1.png");
        let md = local_image_markdown(p, "示意图");
        assert_eq!(
            md,
            "![示意图](asset://localhost/%2Ftmp%2Fa%20b%2Fgen%201.png)"
        );
    }
}
