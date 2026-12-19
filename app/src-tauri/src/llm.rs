//! Anthropic Messages API request construction and SSE stream parsing.
//!
//! The app talks to an Anthropic-compatible endpoint (ccSwitch's active
//! provider, e.g. Volcengine Ark). This module is pure logic with no network:
//! it builds the JSON request body and parses the `text/event-stream`
//! response so those pieces are testable without a live API or key.

use futures_util::StreamExt;
use serde_json::{json, Value};

/// A PNG (or other) image to attach to a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub media_type: String, // e.g. "image/png"
    pub data_base64: String,
}

/// One already-finished turn replayed to the model (multi-turn support).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChatTurn {
    pub role: String,
    pub content: String,
}

/// User input for one chat turn.
#[derive(Debug, Clone, Default)]
pub struct ChatInput {
    pub question: String,
    /// Earlier turns of this session, oldest first. Rendered before the new
    /// user message so the model sees the conversation it is continuing.
    pub history: Vec<ChatTurn>,
    /// Optional transcript snippet (paused-video context), pre-formatted text.
    pub transcript_context: Option<String>,
    /// Course passages retrieved for this question; rendered as numbered
    /// references so the answer can cite them back to the UI.
    pub retrieved: Vec<crate::retrieval::SearchHit>,
    /// Summary of the folded part of this conversation (compaction).
    pub compaction_summary: Option<String>,
    /// Earlier sessions' exchanges that matched this question.
    pub past_qa: Vec<crate::store::RecallHit>,
    pub images: Vec<Image>,
}

/// Builds the JSON body for `POST /v1/messages`.
///
/// `system` is the assistant role prompt. Returns an error if images are
/// present but `vision` is false.
pub fn build_request_body(
    model: &str,
    system: &str,
    input: &ChatInput,
    vision: bool,
) -> Result<Value, String> {
    // Model names are a poor signal for image support (names like
    // "deepseek-v4-flash" look text-only but accept images), so images are
    // always sent; providers that reject them explain it themselves.
    let _ = vision;
    // Replay finished turns first so the model continues the conversation.
    // Only user/assistant are legal here (system goes in `system`); unknown
    // roles are dropped rather than rejected so a bad stored row cannot break
    // an otherwise valid request.
    let mut messages: Vec<Value> = Vec::new();
    for turn in &input.history {
        if turn.role != "user" && turn.role != "assistant" {
            continue;
        }
        if turn.content.trim().is_empty() {
            continue;
        }
        messages.push(json!({ "role": turn.role, "content": turn.content }));
    }

    let mut content: Vec<Value> = Vec::new();

    // Images come first, then text (Anthropic accepts a content array).
    for img in &input.images {
        content.push(json!({
            "type": "image",
            "source": {
                "type": "base64",
                "media_type": img.media_type,
                "data": img.data_base64,
            }
        }));
    }

    // Build the user text: folded-history summary, earlier sessions, course
    // references, the transcript context, then the question.
    let mut text = String::new();
    if let Some(summary) = &input.compaction_summary {
        text.push_str(&crate::compaction::prompt_block(summary));
    }
    if !input.past_qa.is_empty() {
        text.push_str("【之前问过（来自更早的对话，可能不准确）】\n");
        for hit in &input.past_qa {
            let who = if hit.role == "user" { "学生" } else { "助教" };
            let snippet: String = hit.content.chars().take(120).collect();
            text.push_str(&format!("- （{}）{}：{}\n", hit.session_title, who, snippet));
        }
        text.push_str("\n");
    }
    if !input.retrieved.is_empty() {
        text.push_str("【课程资料片段】\n");
        for (i, hit) in input.retrieved.iter().enumerate() {
            let where_ = match (&hit.chunk.section, hit.chunk.pdf_page) {
                (Some(sec), Some(page)) => format!("§{sec} · p.{page}"),
                (Some(sec), None) => format!("§{sec}"),
                (None, Some(page)) => format!("p.{page}"),
                (None, None) => format!("{} 集", hit.chunk.episode_id),
            };
            text.push_str(&format!(
                "[{}] （{}，第 {:.0} 秒）{}\n",
                i + 1,
                where_,
                hit.chunk.t_start,
                hit.snippet
            ));
        }
        text.push_str("\n");
    }
    if let Some(ctx) = &input.transcript_context {
        if !ctx.trim().is_empty() {
            text.push_str("【当前视频讲解片段】\n");
            text.push_str(ctx.trim());
            text.push_str("\n\n【我的问题】\n");
        }
    }
    text.push_str(&input.question);

    content.push(json!({ "type": "text", "text": text }));

    messages.push(json!({ "role": "user", "content": content }));

    Ok(json!({
        "model": model,
        "max_tokens": 8192,
        "stream": true,
        "system": system,
        "messages": messages,
    }))
}

/// An event extracted from the Anthropic SSE stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SseEvent {
    /// A chunk of assistant text from `content_block_delta`/`text_delta`.
    TextDelta(String),
    /// The model hit the output-token cap (`message_delta` with
    /// `stop_reason: "max_tokens"`); the answer is incomplete. The frontend
    /// should warn the user rather than presenting it as a full answer.
    Truncated,
    /// Provider-reported input token count (`message_start`). Used to calibrate
    /// the local token estimate; harmless if a provider omits it.
    Usage(usize),
    /// The stream finished (`message_stop`).
    Done,
    /// The server sent an `error` event.
    Error(String),
}

/// Incremental SSE parser. Feed raw chunks as they arrive; `drain` returns the
/// events parsed so far and clears the queue. Buffers partial lines across
/// chunks.
pub struct SseParser {
    buf: String,
}

impl SseParser {
    pub fn new() -> Self {
        Self { buf: String::new() }
    }

    /// Feeds a raw chunk of the SSE response. Complete events (terminated by a
    /// blank line) are parsed and queued; a trailing partial event stays in the
    /// buffer until the next feed.
    pub fn feed(&mut self, chunk: &str) {
        // Normalize CRLF so event boundaries are always "\n\n".
        self.buf.push_str(&chunk.replace("\r\n", "\n"));
    }

    /// Returns all events parsed so far and clears the queue.
    pub fn drain(&mut self) -> Vec<SseEvent> {
        let mut events = Vec::new();
        while let Some(end) = self.buf.find("\n\n") {
            let raw: String = self.buf.drain(..end).collect();
            self.buf.drain(..2); // drop the "\n\n" separator
            if let Some(ev) = parse_event(&raw) {
                events.push(ev);
            }
        }
        events
    }
}

impl Default for SseParser {
    fn default() -> Self {
        Self::new()
    }
}

/// Parses one SSE event block (lines of `field: value`) into an SseEvent, or
/// None for events we don't surface.
fn parse_event(raw: &str) -> Option<SseEvent> {
    let mut event_type = String::new();
    let mut data_lines: Vec<&str> = Vec::new();
    for line in raw.lines() {
        if let Some((k, v)) = line.split_once(':') {
            // SSE allows a single leading space after the colon; strip it.
            let v = v.strip_prefix(' ').unwrap_or(v);
            match k {
                "event" => event_type = v.to_string(),
                "data" => data_lines.push(v),
                _ => {}
            }
        }
    }
    let data = data_lines.join("\n");

    match event_type.as_str() {
        "content_block_delta" => {
            if let Ok(v) = serde_json::from_str::<Value>(&data) {
                if v["delta"]["type"].as_str() == Some("text_delta") {
                    if let Some(text) = v["delta"]["text"].as_str() {
                        return Some(SseEvent::TextDelta(text.to_string()));
                    }
                }
            }
            None
        }
        "message_start" => {
            if let Ok(v) = serde_json::from_str::<Value>(&data) {
                let tokens = v["message"]["usage"]["input_tokens"]
                    .as_u64()
                    .or_else(|| v["usage"]["input_tokens"].as_u64());
                if let Some(t) = tokens {
                    return Some(SseEvent::Usage(t as usize));
                }
            }
            None
        }
        "message_delta" => {
            // Surfaced only when the model ran out of output tokens; a normal
            // end_turn/stop_sequence is ignored (message_stop ends the stream).
            if let Ok(v) = serde_json::from_str::<Value>(&data) {
                if v["delta"]["stop_reason"].as_str() == Some("max_tokens") {
                    return Some(SseEvent::Truncated);
                }
            }
            None
        }
        "message_stop" => Some(SseEvent::Done),
        "error" => {
            if let Ok(v) = serde_json::from_str::<Value>(&data) {
                let msg = v["error"]["message"]
                    .as_str()
                    .or_else(|| v["message"].as_str())
                    .unwrap_or("unknown error")
                    .to_string();
                Some(SseEvent::Error(msg))
            } else {
                Some(SseEvent::Error(data))
            }
        }
        _ => None,
    }
}

/// Connection parameters for one chat request.
pub struct ChatEndpoint {
    pub base_url: String,
    pub auth_token: String,
    pub model: String,
    pub system: String,
    pub vision: bool,
}

/// Minimal, non-streaming request for the settings "test connection" button.
/// Returns a short human-readable success line; the error carries the server's
/// own message (that is how the 401 "API key format is incorrect" surfaced).
pub async fn ping(ep: &ChatEndpoint) -> Result<String, String> {
    let url = format!("{}/v1/messages", ep.base_url.trim_end_matches('/'));
    let body = json!({
        "model": ep.model,
        "max_tokens": 8,
        "system": "连通性测试，忽略内容。",
        "messages": [ { "role": "user", "content": "ping" } ],
    });
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("client: {e}"))?;
    let resp = client
        .post(&url)
        .header("content-type", "application/json")
        .header("x-api-key", &ep.auth_token)
        .header("authorization", format!("Bearer {}", ep.auth_token))
        .header("anthropic-version", "2023-06-01")
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("请求失败: {e}"))?;

    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        return Err(format!("HTTP {}: {}", status.as_u16(), text.trim()));
    }
    let value: Value = resp.json().await.map_err(|e| format!("响应解析失败: {e}"))?;
    let tokens = value["usage"]["input_tokens"].as_u64().unwrap_or(0);
    Ok(format!("{} 可用（输入 {} tokens）", ep.model, tokens))
}

/// Approximate size of the request we are about to send, in characters. Used to
/// calibrate the token estimate against the provider's own `input_tokens`.
pub fn input_chars(input: &ChatInput) -> usize {
    let mut chars = input.question.chars().count();
    if let Some(ctx) = &input.transcript_context {
        chars += ctx.chars().count();
    }
    if let Some(sum) = &input.compaction_summary {
        chars += sum.chars().count();
    }
    for turn in &input.history {
        chars += turn.content.chars().count();
    }
    for hit in &input.retrieved {
        chars += hit.snippet.chars().count() + 40;
    }
    for past in &input.past_qa {
        chars += past.content.chars().count().min(120) + 40;
    }
    chars
}

/// Non-streaming completion, used for compaction summaries. Returns the text.
pub async fn complete(
    ep: &ChatEndpoint,
    system: &str,
    prompt: &str,
    max_tokens: u32,
) -> Result<String, String> {
    post_messages(ep, system, json!(prompt), max_tokens).await
}

/// Same as [`complete`] but attaches images to the user turn (vision model
/// required). Used by the automatic chapter generator, which reads frames.
pub async fn complete_with_images(
    ep: &ChatEndpoint,
    system: &str,
    prompt: &str,
    images: &[Image],
    max_tokens: u32,
) -> Result<String, String> {
    let mut content: Vec<Value> = images
        .iter()
        .map(|image| {
            json!({
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": image.media_type,
                    "data": image.data_base64,
                },
            })
        })
        .collect();
    content.push(json!({"type": "text", "text": prompt}));
    post_messages(ep, system, Value::Array(content), max_tokens).await
}

/// Whether a provider accepts `thinking.type = "disabled"`.
///
/// Enabled for the providers verified to accept it; unknown/newer models are
/// left alone because some (e.g. MiniMax) return HTTP 400 for it.
pub fn allows_disabled_thinking(model: &str) -> bool {
    let m = model.to_lowercase();
    m.contains("deepseek")
        || m.contains("glm")
        || m.contains("ark-code")
        || m.contains("claude")
        || m.contains("doubao")
}

/// Shared non-streaming POST: `content` is either a plain string or a list of
/// content blocks.
async fn post_messages(
    ep: &ChatEndpoint,
    system: &str,
    content: Value,
    max_tokens: u32,
) -> Result<String, String> {
    let url = format!("{}/v1/messages", ep.base_url.trim_end_matches('/'));
    let mut body = json!({
        "model": ep.model,
        "max_tokens": max_tokens,
        "system": system,
        "messages": [ { "role": "user", "content": content } ],
    });
    // One-shot helpers (summaries, frame analysis) want the answer, not a
    // reasoning trace: measured 69s -> 8s on a 720p board photo. Only ask for
    // that where it is allowed — MiniMax rejects `disabled` outright and
    // requires adaptive thinking, so the field is omitted there.
    if allows_disabled_thinking(&ep.model) {
        body["thinking"] = json!({ "type": "disabled" });
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .map_err(|e| format!("client: {e}"))?;

    // Reasoning models (MiniMax in particular) can burn the whole budget on the
    // thinking block and return no text at all. Retry once with a larger budget
    // instead of surfacing a bare "empty" error.
    let mut budget = max_tokens;
    for attempt in 0..2 {
        body["max_tokens"] = json!(budget);
        let resp = client
            .post(&url)
            .header("content-type", "application/json")
            .header("x-api-key", &ep.auth_token)
            .header("authorization", format!("Bearer {}", ep.auth_token))
            .header("anthropic-version", "2023-06-01")
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("摘要请求失败: {e}"))?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            return Err(format!("HTTP {status}: {}", text.trim()));
        }
        let value: Value = resp.json().await.map_err(|e| format!("摘要解析失败: {e}"))?;
        let text: String = value["content"]
            .as_array()
            .map(|blocks| {
                blocks
                    .iter()
                    .filter(|b| b["type"] == "text")
                    .filter_map(|b| b["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("")
            })
            .unwrap_or_default();
        if !text.trim().is_empty() {
            return Ok(text);
        }
        let truncated = value["stop_reason"].as_str() == Some("max_tokens");
        if truncated && attempt == 0 {
            budget = (budget * 3).min(8192);
            continue;
        }
        let only_thinking = value["content"]
            .as_array()
            .map(|b| b.iter().any(|x| x["type"] == "thinking"))
            .unwrap_or(false);
        let hint = if only_thinking {
            "：模型的输出额度全部用在了思考上（请换非思考模型，或提高 max_tokens）"
        } else {
            ""
        };
        return Err(format!(
            "模型没有返回正文（stop_reason={}，max_tokens={}）{}",
            value["stop_reason"].as_str().unwrap_or("?"),
            budget,
            hint
        ));
    }
    Err("模型没有返回正文".to_string())
}

/// One `tool_use` block returned by the model.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ApiToolCall {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub input: Value,
}

#[derive(Debug, Clone, Default)]
pub struct MessagesReply {
    pub text: String,
    pub tool_calls: Vec<ApiToolCall>,
    pub stop_reason: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

fn messages_url(ep: &ChatEndpoint) -> String {
    format!("{}/v1/messages", ep.base_url.trim_end_matches('/'))
}

/// Request body for the agent loop: full message list plus optional tools.
pub fn build_tool_body(
    model: &str,
    system: &str,
    messages: &[Value],
    tools: Option<&[Value]>,
    max_tokens: u32,
) -> Value {
    let mut body = json!({
        "model": model,
        "max_tokens": max_tokens,
        "system": system,
        "messages": messages,
    });
    if let Some(tools) = tools.filter(|t| !t.is_empty()) {
        body["tools"] = json!(tools);
    }
    if allows_disabled_thinking(model) {
        body["thinking"] = json!({ "type": "disabled" });
    }
    body
}

/// Parse a non-streaming `/v1/messages` reply: text blocks plus `tool_use` blocks.
pub fn parse_messages_reply(value: &Value) -> Result<MessagesReply, String> {
    if value["type"] == "error" {
        let message = value["error"]["message"].as_str().unwrap_or("未知错误");
        return Err(format!("模型返回错误：{message}"));
    }
    let blocks = value["content"].as_array();
    let mut text = String::new();
    let mut tool_calls = Vec::new();
    for block in blocks.into_iter().flatten() {
        match block["type"].as_str().unwrap_or("") {
            "text" => {
                if let Some(t) = block["text"].as_str() {
                    text.push_str(t);
                }
            }
            "tool_use" => {
                tool_calls.push(ApiToolCall {
                    id: block["id"].as_str().unwrap_or("").to_string(),
                    name: block["name"].as_str().unwrap_or("").to_string(),
                    input: block["input"].clone(),
                });
            }
            _ => {}
        }
    }
    Ok(MessagesReply {
        text,
        tool_calls,
        stop_reason: value["stop_reason"].as_str().unwrap_or("").to_string(),
        input_tokens: value["usage"]["input_tokens"].as_u64().unwrap_or(0),
        output_tokens: value["usage"]["output_tokens"].as_u64().unwrap_or(0),
    })
}

/// Non-streaming call with a full message list and optional tools (the research
/// agent's loop). One request; the caller decides whether to continue.
/// Sends a built request builder, retrying once on transport-level send
/// errors (the "error sending request" class: connection resets, DNS or
/// gateway hiccups — observed once in a real research turn). HTTP error
/// statuses are provider answers, not transport noise, and are NOT retried.
async fn send_with_retry(
    client: &reqwest::Client,
    builder: &reqwest::RequestBuilder,
    err_label: &str,
) -> Result<reqwest::Response, String> {
    let mut last_err = String::new();
    for attempt in 0..2 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(800)).await;
        }
        let owned = builder
            .try_clone()
            .expect("json request bodies are always cloneable");
        match owned.send().await {
            Ok(resp) => return Ok(resp),
            Err(e) => last_err = format!("{err_label}: {e}"),
        }
    }
    Err(last_err)
}

pub async fn messages_with_tools(
    ep: &ChatEndpoint,
    system: &str,
    messages: &[Value],
    tools: Option<&[Value]>,
    max_tokens: u32,
) -> Result<MessagesReply, String> {
    let body = build_tool_body(&ep.model, system, messages, tools, max_tokens);
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(180))
        .build()
        .map_err(|e| format!("client: {e}"))?;
    let builder = client
        .post(messages_url(ep))
        .header("content-type", "application/json")
        .header("x-api-key", &ep.auth_token)
        .header("authorization", format!("Bearer {}", ep.auth_token))
        .header("anthropic-version", "2023-06-01")
        .json(&body);
    let resp = send_with_retry(&client, &builder, "研究请求失败").await?;
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        return Err(format!("HTTP {}: {}", status.as_u16(), text.trim()));
    }
    let value: Value = resp.json().await.map_err(|e| format!("研究解析失败: {e}"))?;
    parse_messages_reply(&value)
}

/// POSTs to `{base_url}/v1/messages` and returns a stream of parsed SSE events.
/// Network/HTTP errors are surfaced as `Err` items; a server `error` event is
/// also surfaced as `Err` so the caller can stop.
pub async fn stream_chat(
    ep: &ChatEndpoint,
    input: &ChatInput,
) -> Result<impl futures_util::Stream<Item = Result<SseEvent, String>>, String> {
    let body = build_request_body(&ep.model, &ep.system, input, ep.vision)?;
    stream_chat_with_body(ep, body, 8192).await
}

/// Streams a reply for a request body built by the caller (a translation
/// batch, say) with its own `max_tokens`. One-shot helpers turn thinking off
/// where the provider allows it; the body's `stream` flag must already be set.
pub async fn stream_chat_with_body(
    ep: &ChatEndpoint,
    mut body: Value,
    max_tokens: u32,
) -> Result<impl futures_util::Stream<Item = Result<SseEvent, String>>, String> {
    body["max_tokens"] = json!(max_tokens);
    body["stream"] = json!(true);
    if allows_disabled_thinking(&ep.model) {
        body["thinking"] = json!({ "type": "disabled" });
    }
    let url = format!("{}/v1/messages", ep.base_url.trim_end_matches('/'));

    // No overall request timeout: a step-by-step derivation can legitimately
    // stream for a long time. We do cap connection setup and the wait for
    // response HEADERS, though — without this, a gateway that accepts the TCP
    // connection but never responds (e.g. choking on an oversized image) leaves
    // the UI spinning forever with no error. Once headers arrive, the body is a
    // live SSE stream and is read without a deadline.
    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| format!("build http client failed: {e}"))?;

    let send_fut = client
        .post(&url)
        .header("anthropic-version", "2023-06-01")
        .header("content-type", "application/json")
        .header("x-api-key", &ep.auth_token)
        .header("authorization", format!("Bearer {}", ep.auth_token))
        .json(&body)
        .send();

    let resp = match tokio::time::timeout(std::time::Duration::from_secs(60), send_fut).await {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => return Err(format!("request failed: {e}")),
        Err(_) => {
            return Err(
                "请求超时：模型在 60 秒内没有开始响应（可能是附图过大或网关繁忙，请重试或缩小截图）"
                    .to_string(),
            )
        }
    };

    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        return Err(format!("HTTP {status}: {text}"));
    }

    let mut parser = SseParser::new();
    let byte_stream = resp.bytes_stream();
    let stream = byte_stream
        .map(move |chunk_result| {
            let chunk = match chunk_result {
                Ok(b) => b,
                Err(e) => return vec![Err(format!("stream read error: {e}"))],
            };
            let text = String::from_utf8_lossy(&chunk);
            parser.feed(&text);
            parser
                .drain()
                .into_iter()
                .map(|ev| match ev {
                    SseEvent::Error(msg) => Err(msg),
                    other => Ok(other),
                })
                .collect::<Vec<_>>()
        })
        .flat_map(futures_util::stream::iter);

    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;

    /// A transient transport error (the 11:20 "error sending request" class)
    /// must be retried once inside `messages_with_tools`; the second attempt
    /// succeeding means the research turn survives instead of aborting.
    #[tokio::test]
    async fn messages_with_tools_retries_transport_error_once() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            use tokio::io::{AsyncBufReadExt, AsyncReadExt};
            // First connection: accept and drop without replying -> transport error.
            let (first, _) = listener.accept().await.unwrap();
            drop(first);
            // Second connection: minimal Anthropic-style reply.
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            let body = r#"{"content":[{"type":"text","text":"ok"}],"stop_reason":"end_turn","usage":{"input_tokens":1,"output_tokens":1}}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(response.as_bytes()).await.unwrap();
        });
        let ep = ChatEndpoint {
            base_url: format!("http://{addr}"),
            auth_token: "test".into(),
            model: "test-model".into(),
            system: String::new(),
            vision: false,
        };
        let reply = messages_with_tools(
            &ep,
            "sys",
            &[serde_json::json!({"role": "user", "content": "hi"})],
            None,
            32,
        )
        .await;
        assert!(
            reply.is_ok(),
            "retry should recover a transient transport error: {:?}",
            reply.err()
        );
        assert_eq!(reply.unwrap().text, "ok");
    }

    fn body(input: &ChatInput, vision: bool) -> Value {
        build_request_body("ark-code-latest", "You are a TA.", input, vision).unwrap()
    }

    /// Minimal one-shot server that records the JSON body it was posted.
    async fn spawn_capturing_server(reply: String) -> (String, tokio::sync::oneshot::Receiver<Value>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            use tokio::io::{AsyncBufReadExt, AsyncReadExt};
            let mut reader = tokio::io::BufReader::new(&mut socket);
            let mut content_length = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                    break;
                }
                if line == "\r\n" {
                    break;
                }
                if let Some(rest) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    content_length = rest.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0u8; content_length];
            reader.read_exact(&mut body).await.unwrap();
            let _ = tx.send(serde_json::from_slice(&body).unwrap_or(Value::Null));
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                reply.len(),
                reply
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.flush().await.unwrap();
            let _ = socket.shutdown().await;
        });
        (format!("http://{addr}"), rx)
    }


    /// Server that answers two requests in order and records both bodies.
    async fn spawn_two_reply_server(
        first: String,
        second: String,
    ) -> (String, tokio::sync::oneshot::Receiver<Vec<Value>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            use tokio::io::{AsyncBufReadExt, AsyncReadExt};
            let replies = [first, second];
            let mut bodies = Vec::new();
            for reply in replies {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut reader = tokio::io::BufReader::new(&mut socket);
                let mut content_length = 0usize;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                        break;
                    }
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(rest) =
                        line.to_ascii_lowercase().strip_prefix("content-length:")
                    {
                        content_length = rest.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0u8; content_length];
                reader.read_exact(&mut body).await.unwrap();
                bodies.push(serde_json::from_slice(&body).unwrap_or(Value::Null));
                let response = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    reply.len(),
                    reply
                );
                socket.write_all(response.as_bytes()).await.unwrap();
                socket.flush().await.unwrap();
                let _ = socket.shutdown().await;
            }
            let _ = tx.send(bodies);
        });
        (format!("http://{addr}"), rx)
    }

    #[tokio::test]
    async fn retries_with_a_bigger_budget_when_the_model_only_thinks() {
        let thinking_only = serde_json::json!({
            "stop_reason": "max_tokens",
            "content": [{ "type": "thinking", "thinking": "…", "signature": "s" }]
        })
        .to_string();
        let good = serde_json::json!({
            "stop_reason": "end_turn",
            "content": [{ "type": "text", "text": "{\"title\":\"t\"}" }]
        })
        .to_string();
        let (base_url, captured) = spawn_two_reply_server(thinking_only, good).await;
        let ep = ChatEndpoint {
            base_url,
            auth_token: "token".into(),
            model: "MiniMax-M3.1-Flash".into(),
            system: String::new(),
            vision: true,
        };
        let out = complete_with_images(&ep, "system", "look", &[], 1200)
            .await
            .unwrap();
        assert!(out.contains("title"), "out: {out}");
        let bodies = captured.await.unwrap();
        assert_eq!(bodies.len(), 2);
        assert_eq!(bodies[0]["max_tokens"], 1200);
        assert_eq!(bodies[1]["max_tokens"], 3600);
    }

    #[tokio::test]
    async fn one_shot_requests_send_the_image_without_a_reasoning_trace() {
        let reply = serde_json::json!({
            "content": [{ "type": "text", "text": "{\"title\":\"t\",\"summary\":\"\",\"steps\":[],\"symbols\":[],\"result\":\"\",\"confidence\":\"high\"}" }]
        })
        .to_string();
        let (base_url, captured) = spawn_capturing_server(reply).await;
        let ep = ChatEndpoint {
            base_url,
            auth_token: "token".into(),
            model: "ark-code-latest".into(),
            system: String::new(),
            vision: true,
        };
        let image = Image {
            media_type: "image/png".into(),
            data_base64: "aGVsbG8=".into(),
        };
        let out = complete_with_images(&ep, "system", "look", &[image], 100).await.unwrap();
        assert!(out.contains("title"));

        let sent = captured.await.unwrap();
        assert_eq!(sent["thinking"]["type"], "disabled");
        assert_eq!(sent["messages"][0]["content"][0]["type"], "image");
        assert_eq!(sent["messages"][0]["content"][1]["type"], "text");
    }

    #[test]
    fn providers_that_forbid_disabled_thinking_are_not_sent_the_field() {
        assert!(allows_disabled_thinking("ark-code-latest"));
        assert!(allows_disabled_thinking("glm-5.3-Flash"));
        assert!(allows_disabled_thinking("deepseek-flash"));
        assert!(!allows_disabled_thinking("MiniMax-M3.1-Flash"));
    }

    #[tokio::test]
    async fn minimax_requests_omit_the_thinking_field() {
        let reply = serde_json::json!({
            "content": [{ "type": "text", "text": "{\"title\":\"t\",\"summary\":\"\",\"steps\":[],\"symbols\":[],\"result\":\"\",\"confidence\":\"high\"}" }]
        })
        .to_string();
        let (base_url, captured) = spawn_capturing_server(reply).await;
        let ep = ChatEndpoint {
            base_url,
            auth_token: "token".into(),
            model: "MiniMax-M3.1-Flash".into(),
            system: String::new(),
            vision: true,
        };
        let image = Image {
            media_type: "image/png".into(),
            data_base64: "aGVsbG8=".into(),
        };
        complete_with_images(&ep, "system", "look", &[image], 100).await.unwrap();

        let sent = captured.await.unwrap();
        assert!(sent.get("thinking").is_none(), "sent: {sent}");
    }

    #[test]
    fn renders_past_sessions_before_the_question() {
        let b = body(
            &ChatInput {
                question: "那若当块呢".into(),
                past_qa: vec![crate::store::RecallHit {
                    session_id: "s-old".into(),
                    session_title: "若当标准形".into(),
                    role: "assistant".into(),
                    content: "先求特征值，再看特征向量个数".into(),
                    created_at: 1,
                    matched: 3,
                }],
                ..Default::default()
            },
            false,
        );
        let text = b["messages"][0]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("【之前问过"), "{text}");
        assert!(text.contains("若当标准形"), "{text}");
        assert!(text.contains("特征向量"), "{text}");
        assert!(text.find("【之前问过").unwrap() < text.find("那若当块呢").unwrap());
    }

    #[test]
    fn renders_the_compaction_summary_before_everything_else() {
        let b = body(
            &ChatInput {
                question: "接着讲".into(),
                compaction_summary: Some("早前讲了分块矩阵".into()),
                ..Default::default()
            },
            false,
        );
        let text = b["messages"][0]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("<compacted-summary>"), "{text}");
        assert!(text.contains("早前讲了分块矩阵"), "{text}");
        assert!(
            text.find("早前讲了分块矩阵").unwrap() < text.find("接着讲").unwrap(),
            "{text}"
        );
    }

    #[test]
    fn omits_the_quotation_block_when_nothing_was_retrieved() {
        let b = body(
            &ChatInput {
                question: "工程应用有什么场景".into(),
                retrieved: Vec::new(),
                ..Default::default()
            },
            false,
        );
        let text = b["messages"][0]["content"][0]["text"].as_str().unwrap();
        assert!(!text.contains("【课程资料片段】"), "{text}");
        assert_eq!(text, "工程应用有什么场景");
    }

    #[test]
    fn quotes_retrieved_passages_with_numbered_markers() {
        let hit = crate::retrieval::SearchHit {
            chunk: crate::retrieval::Chunk {
                episode_id: "p03".into(),
                t_start: 1200.0,
                t_end: 1240.0,
                section: Some("1.2".into()),
                pdf_page: Some(31),
                text: "基、维数与坐标".into(),
            },
            snippet: "…基、维数与坐标…".into(),
            coverage: 1.0,
        };
        let b = body(
            &ChatInput {
                question: "基是什么".into(),
                retrieved: vec![hit],
                ..Default::default()
            },
            false,
        );
        let text = b["messages"][0]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("【课程资料片段】"), "{text}");
        assert!(text.contains("[1]"), "{text}");
        assert!(text.contains("§1.2"), "{text}");
        assert!(text.contains("p.31"), "{text}");
        assert!(text.contains("基是什么"), "{text}");
        // references come before the question
        assert!(text.find("【课程资料片段】").unwrap() < text.find("基是什么").unwrap());
    }

    #[test]
    fn replays_history_before_the_new_question() {
        let b = body(
            &ChatInput {
                history: vec![
                    ChatTurn { role: "user".into(), content: "什么是分块矩阵？".into() },
                    ChatTurn { role: "assistant".into(), content: "把矩阵分成若干小块。".into() },
                ],
                question: "举个例子".into(),
                ..Default::default()
            },
            false,
        );
        let msgs = b["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs[0]["role"], "user");
        assert_eq!(msgs[0]["content"], "什么是分块矩阵？");
        assert_eq!(msgs[1]["role"], "assistant");
        assert_eq!(msgs[2]["role"], "user");
        assert_eq!(msgs[2]["content"][0]["text"], "举个例子");
    }

    #[test]
    fn drops_unknown_history_roles() {
        let b = body(
            &ChatInput {
                history: vec![
                    ChatTurn { role: "system".into(), content: "ignore".into() },
                    ChatTurn { role: "user".into(), content: "hi".into() },
                ],
                question: "q".into(),
                ..Default::default()
            },
            false,
        );
        let msgs = b["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 2, "system turns must not be replayed");
    }

    #[test]
    fn images_attach_only_to_the_new_user_message() {
        let b = body(
            &ChatInput {
                history: vec![ChatTurn { role: "user".into(), content: "earlier".into() }],
                question: "solve".into(),
                images: vec![Image { media_type: "image/png".into(), data_base64: "AAA=".into() }],
                ..Default::default()
            },
            true,
        );
        let msgs = b["messages"].as_array().unwrap();
        assert_eq!(msgs[0]["content"], "earlier");
        let last = msgs.last().unwrap()["content"].as_array().unwrap();
        assert_eq!(last[0]["type"], "image");
    }

    #[test]
    fn builds_basic_streaming_request() {
        let b = body(
            &ChatInput {
                question: "what is rank?".into(),
                ..Default::default()
            },
            false,
        );
        assert_eq!(b["model"], "ark-code-latest");
        assert_eq!(b["stream"], true);
        // Step-by-step matrix derivations with LaTeX easily exceed 1024 tokens;
        // doubao-seed-2.0-lite supports up to 128k output, so 8192 is a safe
        // default that won't truncate normal answers.
        assert_eq!(b["max_tokens"], 8192);
        assert_eq!(b["system"], "You are a TA.");
        let msgs = b["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0]["role"], "user");
        let content = msgs[0]["content"].as_array().unwrap();
        assert_eq!(content.len(), 1);
        assert_eq!(content[0]["type"], "text");
        assert_eq!(content[0]["text"], "what is rank?");
    }

    #[test]
    fn includes_transcript_context_as_quoted_prefix() {
        let b = body(
            &ChatInput {
                question: "explain that".into(),
                transcript_context: Some("the rank is the dimension...".into()),
                ..Default::default()
            },
            false,
        );
        let text = b["messages"][0]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("the rank is the dimension..."), "text was: {text}");
        assert!(text.contains("explain that"), "text was: {text}");
        // transcript must come before the question
        assert!(
            text.find("the rank is the dimension").unwrap() < text.find("explain that").unwrap()
        );
    }

    #[test]
    fn attaches_image_as_anthropic_image_block() {
        let b = body(
            &ChatInput {
                question: "solve this".into(),
                images: vec![Image {
                    media_type: "image/png".into(),
                    data_base64: "AAA=".into(),
                }],
                ..Default::default()
            },
            true,
        );
        let content = b["messages"][0]["content"].as_array().unwrap();
        // image first, then text
        assert_eq!(content[0]["type"], "image");
        assert_eq!(content[0]["source"]["type"], "base64");
        assert_eq!(content[0]["source"]["media_type"], "image/png");
        assert_eq!(content[0]["source"]["data"], "AAA=");
        assert_eq!(content[1]["type"], "text");
    }

    #[test]
    fn sends_images_even_when_the_model_name_looks_text_only() {
        let body = build_request_body(
            "deepseek-v4-flash",
            "s",
            &ChatInput {
                question: "q".into(),
                images: vec![Image {
                    media_type: "image/png".into(),
                    data_base64: "AAA=".into(),
                }],
                ..Default::default()
            },
            false,
        )
        .expect("images must not be blocked by a name heuristic");
        let content = body["messages"].as_array().unwrap()[0]["content"]
            .as_array()
            .unwrap();
        assert_eq!(content[0]["type"], "image");
    }

    #[test]
    fn parses_text_delta_and_done_events() {
        let mut p = SseParser::new();
        p.feed(
            "event: message_start\ndata: {\"type\":\"message_start\"}\n\n\
             event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello\"}}\n\n\
             event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\" world\"}}\n\n\
             event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
        );
        let evs = p.drain();
        assert_eq!(
            evs,
            vec![
                SseEvent::TextDelta("Hello".into()),
                SseEvent::TextDelta(" world".into()),
                SseEvent::Done,
            ]
        );
    }

    #[test]
    fn parses_error_event_with_message() {
        let mut p = SseParser::new();
        p.feed("event: error\ndata: {\"error\":{\"message\":\"bad key\"}}\n\n");
        assert_eq!(p.drain(), vec![SseEvent::Error("bad key".into())]);
    }

    #[test]
    fn ignores_unknown_and_non_text_delta_events() {
        let mut p = SseParser::new();
        p.feed(
            "event: content_block_start\ndata: {\"type\":\"content_block_start\"}\n\n\
             event: ping\ndata: {\"type\":\"ping\"}\n\n\
             event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}\n\n",
        );
        // message_delta with a normal (non-truncation) stop reason is not surfaced.
        assert_eq!(p.drain(), vec![]);
    }

    #[test]
    fn surfaces_max_tokens_stop_reason_as_truncated() {
        // When the model hits the output cap, Anthropic sends a message_delta
        // with stop_reason "max_tokens" BEFORE message_stop. We must surface it
        // so the UI can warn the user the answer was cut off.
        let mut p = SseParser::new();
        p.feed(
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"...partial\"}}\n\n\
             event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"max_tokens\"}}\n\n\
             event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
        );
        assert_eq!(
            p.drain(),
            vec![
                SseEvent::TextDelta("...partial".into()),
                SseEvent::Truncated,
                SseEvent::Done,
            ]
        );
    }

    #[test]
    fn buffers_events_split_across_chunks() {
        let mut p = SseParser::new();
        // first chunk ends mid-event, no trailing blank line yet
        p.feed("event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"ab");
        assert_eq!(p.drain(), vec![]); // nothing complete yet
        p.feed("cd\"}}\n\n");
        assert_eq!(p.drain(), vec![SseEvent::TextDelta("abcd".into())]);
    }

    /// Spawns a minimal HTTP/1.1 server that returns a canned response, then
    /// closes the connection (`connection: close`). Returns the base URL to
    /// point `stream_chat` at and a sender whose drop keeps the task alive
    /// until the test ends.
    async fn spawn_mock_sse_server(
        status: &'static str,
        body: &'static str,
    ) -> (String, tokio::sync::oneshot::Sender<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, _rx) = tokio::sync::oneshot::channel::<()>();

        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            // Read and discard the request up through the end of headers.
            use tokio::io::AsyncBufReadExt;
            let reader = tokio::io::BufReader::new(&mut socket);
            let mut lines = reader.lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if line.is_empty() {
                    break;
                }
            }
            drop(lines);

            let response = format!(
                "HTTP/1.1 {status}\r\n\
                 content-type: text/event-stream\r\n\
                 content-length: {}\r\n\
                 connection: close\r\n\r\n\
                 {body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.flush().await.unwrap();
            let _ = socket.shutdown().await;
        });

        (format!("http://{addr}"), tx)
    }

    #[tokio::test]
    async fn stream_chat_parses_deltas_and_done_from_server() {
        let sse = "\
            event: message_start\ndata: {\"type\":\"message_start\"}\n\n\
            event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"矩阵的秩\"}}\n\n\
            event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"是\"}}\n\n\
            event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";
        let (base_url, _keep) =
            spawn_mock_sse_server("200 OK", sse).await;

        let ep = ChatEndpoint {
            base_url,
            auth_token: "test-token".into(),
            model: "ark-code-latest".into(),
            system: "You are a TA.".into(),
            vision: false,
        };
        let input = ChatInput {
            question: "什么是秩?".into(),
            ..Default::default()
        };

        let stream = stream_chat(&ep, &input).await.expect("stream should start");
        let events: Vec<SseEvent> = stream
            .map(|r| r.expect("no error events expected"))
            .collect()
            .await;

        assert_eq!(
            events,
            vec![
                SseEvent::TextDelta("矩阵的秩".into()),
                SseEvent::TextDelta("是".into()),
                SseEvent::Done,
            ]
        );
    }

    #[tokio::test]
    async fn stream_chat_surfaces_http_error_status() {
        let (base_url, _keep) = spawn_mock_sse_server("401 Unauthorized", "").await;
        let ep = ChatEndpoint {
            base_url,
            auth_token: "bad".into(),
            model: "m".into(),
            system: "s".into(),
            vision: false,
        };
        let result = stream_chat(&ep, &ChatInput::default()).await;
        let err = match result {
            Ok(_) => panic!("expected an error for 401"),
            Err(e) => e,
        };
        assert!(err.contains("401"), "got: {err}");
    }

    #[tokio::test]
    async fn stream_chat_surfaces_server_error_event_as_err() {
        let sse =
            "event: error\ndata: {\"error\":{\"message\":\"overloaded\"}}\n\n";
        let (base_url, _keep) = spawn_mock_sse_server("200 OK", sse).await;
        let ep = ChatEndpoint {
            base_url,
            auth_token: "t".into(),
            model: "m".into(),
            system: "s".into(),
            vision: false,
        };
        let stream = stream_chat(&ep, &ChatInput::default())
            .await
            .expect("request ok");
        let results: Vec<Result<SseEvent, String>> = stream.collect().await;
        assert_eq!(results.len(), 1);
        assert!(results[0].is_err());
        assert!(results[0].as_ref().unwrap_err().contains("overloaded"));
    }
}
