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

/// Wire protocol spoken by an endpoint.
///
/// `Anthropic` is the native Messages API the app was built on; `OpenAi` is
/// the chat-completions shape spoken by relays that reject `/v1/messages`
/// dispatch (observed: "This group does not allow /v1/messages dispatch").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Protocol {
    #[default]
    Anthropic,
    OpenAi,
}

impl Protocol {
    /// Parses the wire format used in `provider_protocols.json` and the
    /// catalog payload. Unknown values fall back to `None` so a typo cannot
    /// silently reroute traffic.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "anthropic" => Some(Self::Anthropic),
            "openai" => Some(Self::OpenAi),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
        }
    }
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
    /// "《集数》 m:ss" for the transcript header, when the video is playing.
    pub playback_label: Option<String>,
    /// "《论文题》 第 N 页" for the reading header, when a paper is open.
    pub paper_label: Option<String>,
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

    content.push(json!({ "type": "text", "text": compose_user_text(input) }));

    messages.push(json!({ "role": "user", "content": content }));

    Ok(json!({
        "model": model,
        "max_tokens": 8192,
        "stream": true,
        "system": system,
        "messages": messages,
    }))
}

/// Assembles the user text shared by both protocols: folded-history summary,
/// earlier sessions, course references, the transcript context, then the
/// question. Protocol-agnostic on purpose — both wire formats carry the same
/// prose, only the envelope differs.
fn compose_user_text(input: &ChatInput) -> String {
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
    if let Some(label) = &input.paper_label {
        text.push_str(&format!("【当前阅读：{label}】\n\n"));
    }
    if let Some(ctx) = &input.transcript_context {
        if !ctx.trim().is_empty() {
            match &input.playback_label {
                Some(label) => text.push_str(&format!("【当前视频：{label} · 讲解片段】\n")),
                None => text.push_str("【当前视频讲解片段】\n"),
            }
            text.push_str(ctx.trim());
            text.push_str("\n\n【我的问题】\n");
        }
    }
    text.push_str(&input.question);
    text
}

/// Builds the JSON body for `POST /v1/chat/completions` (OpenAI shape).
/// Mirrors [`build_request_body`]: same history replay, same composed user
/// text, same "images always sent" stance — only the envelope differs.
pub fn build_openai_request_body(
    model: &str,
    system: &str,
    input: &ChatInput,
    vision: bool,
) -> Result<Value, String> {
    let _ = vision;
    let mut messages: Vec<Value> = Vec::new();
    // OpenAI carries the system prompt as the first chat message. Skip an
    // empty one: strict relays reject empty message content.
    if !system.trim().is_empty() {
        messages.push(json!({ "role": "system", "content": system }));
    }
    for turn in &input.history {
        if turn.role != "user" && turn.role != "assistant" {
            continue;
        }
        if turn.content.trim().is_empty() {
            continue;
        }
        messages.push(json!({ "role": turn.role, "content": turn.content }));
    }
    messages.push(json!({
        "role": "user",
        "content": openai_parts(&compose_user_text(input), &input.images),
    }));

    Ok(json!({
        "model": model,
        "max_tokens": 8192,
        "stream": true,
        // Ask for the usage chunk so the token calibration keeps working on
        // relays that would otherwise omit counts entirely.
        "stream_options": { "include_usage": true },
        "messages": messages,
    }))
}

/// Content payload for one OpenAI message: a plain string when there are no
/// images, otherwise a parts array (`image_url` data URLs + text).
fn openai_parts(text: &str, images: &[Image]) -> Value {
    if images.is_empty() {
        return json!(text);
    }
    let mut parts: Vec<Value> = images
        .iter()
        .map(|img| {
            json!({
                "type": "image_url",
                "image_url": {
                    "url": format!("data:{};base64,{}", img.media_type, img.data_base64),
                }
            })
        })
        .collect();
    parts.push(json!({ "type": "text", "text": text }));
    Value::Array(parts)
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
/// chunks. Understands both wire dialects: Anthropic's typed `event:` blocks
/// and OpenAI's bare `data:` lines (selected via `with_protocol`).
pub struct SseParser {
    buf: String,
    protocol: Protocol,
}

impl SseParser {
    pub fn new() -> Self {
        Self {
            buf: String::new(),
            protocol: Protocol::Anthropic,
        }
    }

    /// Parser for the given wire dialect (OpenAI default otherwise).
    pub fn with_protocol(protocol: Protocol) -> Self {
        Self {
            buf: String::new(),
            protocol,
        }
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
            let ev = match self.protocol {
                Protocol::Anthropic => parse_event(&raw),
                Protocol::OpenAi => parse_openai_event(&raw),
            };
            if let Some(ev) = ev {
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

/// Parses one OpenAI-style SSE event block (bare `data:` lines, no `event:`
/// typing) into an SseEvent, or None for chunks we don't surface. The stream
/// ends with a literal `data: [DONE]` sentinel.
fn parse_openai_event(raw: &str) -> Option<SseEvent> {
    let mut data_lines: Vec<&str> = Vec::new();
    for line in raw.lines() {
        if let Some((k, v)) = line.split_once(':') {
            let v = v.strip_prefix(' ').unwrap_or(v);
            if k == "data" {
                data_lines.push(v);
            }
        }
    }
    let data = data_lines.join("\n");
    if data.trim() == "[DONE]" {
        return Some(SseEvent::Done);
    }
    let v = serde_json::from_str::<Value>(&data).ok()?;
    // Relay errors arrive in the same `{"error": {...}}` envelope as the
    // non-streaming API.
    if let Some(msg) = v["error"]["message"].as_str() {
        return Some(SseEvent::Error(msg.to_string()));
    }
    // `finish_reason: "length"` means the answer was cut off by the output
    // cap — same semantics as Anthropic's `max_tokens`. A normal "stop" is
    // ignored; the [DONE] sentinel ends the stream.
    if v["choices"][0]["finish_reason"].as_str() == Some("length") {
        return Some(SseEvent::Truncated);
    }
    if let Some(text) = v["choices"][0]["delta"]["content"].as_str() {
        if !text.is_empty() {
            return Some(SseEvent::TextDelta(text.to_string()));
        }
    }
    // The usage chunk (last one, thanks to include_usage) carries the prompt
    // token count; surfaced for the same calibration Anthropic input serves.
    if let Some(tokens) = v["usage"]["prompt_tokens"].as_u64() {
        return Some(SseEvent::Usage(tokens as usize));
    }
    None
}

/// Connection parameters for one chat request.
#[derive(Debug, Clone, Default)]
pub struct ChatEndpoint {
    pub base_url: String,
    pub auth_token: String,
    pub model: String,
    pub system: String,
    pub vision: bool,
    /// Which wire dialect this endpoint speaks. Defaults to Anthropic so
    /// existing construction sites stay valid.
    pub protocol: Protocol,
}

/// The endpoint's chat URL, per protocol. OpenAI bases may already end in
/// `/v1` (the OpenAI SDK convention) — don't double it.
fn chat_url(ep: &ChatEndpoint) -> String {
    let base = ep.base_url.trim_end_matches('/');
    match ep.protocol {
        Protocol::Anthropic => format!("{base}/v1/messages"),
        Protocol::OpenAi => {
            if base.ends_with("/v1") {
                format!("{base}/chat/completions")
            } else {
                format!("{base}/v1/chat/completions")
            }
        }
    }
}

/// Applies the auth headers each protocol expects. Anthropic gets its
/// `x-api-key` + `anthropic-version` combo (some relays require them);
/// OpenAI relays are Bearer-only — the extra headers confuse strict gateways.
fn apply_auth(
    rb: reqwest::RequestBuilder,
    ep: &ChatEndpoint,
) -> reqwest::RequestBuilder {
    let rb = rb
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {}", ep.auth_token));
    match ep.protocol {
        Protocol::Anthropic => rb
            .header("x-api-key", &ep.auth_token)
            .header("anthropic-version", "2023-06-01"),
        Protocol::OpenAi => rb,
    }
}

/// Minimal, non-streaming request for the settings "test connection" button.
/// Returns a short human-readable success line; the error carries the server's
/// own message (that is how the 401 "API key format is incorrect" surfaced).
pub async fn ping(ep: &ChatEndpoint) -> Result<String, String> {
    let url = chat_url(ep);
    let body = match ep.protocol {
        Protocol::Anthropic => json!({
            "model": ep.model,
            "max_tokens": 8,
            "system": "连通性测试，忽略内容。",
            "messages": [ { "role": "user", "content": "ping" } ],
        }),
        Protocol::OpenAi => json!({
            "model": ep.model,
            "max_tokens": 8,
            "messages": [ { "role": "user", "content": "ping" } ],
        }),
    };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("client: {e}"))?;
    let resp = apply_auth(client.post(&url), ep)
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
    let tokens = match ep.protocol {
        Protocol::Anthropic => value["usage"]["input_tokens"].as_u64().unwrap_or(0),
        Protocol::OpenAi => value["usage"]["prompt_tokens"].as_u64().unwrap_or(0),
    };
    Ok(format!("{} 可用（输入 {} tokens）", ep.model, tokens))
}

/// Approximate input tokens; image payloads are estimated separately from text.
pub(crate) fn chat_input_tokens(input: &ChatInput, system: &str, ratio: f64) -> usize {
    use crate::meter::estimate_tokens;
    estimate_tokens(system, ratio)
        + estimate_tokens(&compose_user_text(input), ratio)
        + input.history.iter().map(|turn| estimate_tokens(&turn.content, ratio)).sum::<usize>()
        + input.images.iter().map(image_token_allowance).sum::<usize>()
}

fn image_token_allowance(image: &Image) -> usize {
    use base64::Engine as _;
    const FALLBACK: usize = 2_048;
    if image.media_type != "image/png" {
        return FALLBACK;
    }
    let payload = image.data_base64.trim();
    let payload = payload.strip_prefix("data:image/png;base64,").unwrap_or(payload);
    // PNG width and height end at byte 24. Decode only the first 32 ASCII
    // base64 characters, not the full attachment or any compressed pixels.
    let Some(prefix) = payload.as_bytes().get(..32) else { return FALLBACK };
    let Ok(header) = base64::engine::general_purpose::STANDARD.decode(prefix) else { return FALLBACK };
    if !header.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") || header.len() != 24 {
        return FALLBACK;
    }
    let width = u32::from_be_bytes(header[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(header[20..24].try_into().unwrap());
    if width == 0 || height == 0 || width > i32::MAX as u32 || height > i32::MAX as u32 {
        return FALLBACK;
    }
    // Provider-neutral planning heuristic, not a billing estimate. Use the
    // encoded pixel area with bounded headroom; providers may downscale.
    (u64::from(width) * u64::from(height)).div_ceil(750).clamp(256, 8_192) as usize
}

#[cfg(test)]
#[test]
fn chat_budget_distinguishes_small_and_large_screenshots() {
    use base64::Engine as _;
    let with_png = |width: u32, height: u32| {
        let mut header = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        header.extend(width.to_be_bytes());
        header.extend(height.to_be_bytes());
        ChatInput {
            images: vec![Image {
                media_type: "image/png".into(),
                data_base64: base64::engine::general_purpose::STANDARD.encode(header),
            }],
            ..Default::default()
        }
    };
    let base = chat_input_tokens(&ChatInput::default(), "助教", 1.6);
    let small = chat_input_tokens(&with_png(320, 240), "助教", 1.6) - base;
    let large = chat_input_tokens(&with_png(2400, 1800), "助教", 1.6) - base;
    assert!(small < 2048 && large > 2048, "small={small}, large={large}");
    assert_eq!(chat_input_tokens(&with_png(0, 1800), "助教", 1.6) - base, 2048);
}

pub fn input_chars(input: &ChatInput) -> usize {
    let mut chars = input.question.chars().count();
    if let Some(ctx) = &input.transcript_context {
        chars += ctx.chars().count();
    }
    if let Some(label) = &input.paper_label {
        chars += label.chars().count() + 8;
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
    complete_with_timeout(ep, system, prompt, max_tokens, ONE_SHOT_TIMEOUT_SECS).await
}

/// [`complete`] with an explicit client timeout, for slow generations:
/// a 16-section paper card on a relay can take minutes non-streaming,
/// and the default [`ONE_SHOT_TIMEOUT_SECS`] aborts mid-generation with a
/// bare "error sending request".
pub async fn complete_with_timeout(
    ep: &ChatEndpoint,
    system: &str,
    prompt: &str,
    max_tokens: u32,
    timeout_secs: u64,
) -> Result<String, String> {
    post_messages(ep, system, json!(prompt), max_tokens, timeout_secs).await
}

/// Default client timeout for the small one-shot helpers (summaries, frame
/// analysis): fail fast enough that the UI does not feel hung.
const ONE_SHOT_TIMEOUT_SECS: u64 = 120;

/// Paper cards ask for a 16-section essay at up to 8000 tokens; slow relays
/// buffer the whole completion before responding, which blew the old
/// fixed 120s budget (the 23:5x 研读卡片 failure).
pub const CARD_TIMEOUT_SECS: u64 = 600;

/// Card generation and other slow, long one-shot outputs. Streams the
/// completion and returns the joined text: Cloudflare-fronted relays kill
/// non-streaming requests whose origin buffers past the ~100s edge window
/// (HTTP 524, the 00:07 研读卡片 failure), while a streaming reply keeps
/// bytes flowing and is read without a deadline.
pub async fn complete_streaming(
    ep: &ChatEndpoint,
    system: &str,
    prompt: &str,
    max_tokens: u32,
) -> Result<String, String> {
    let body = json!({
        "model": ep.model,
        "max_tokens": max_tokens,
        "system": system,
        "messages": [ { "role": "user", "content": prompt } ],
    });
    let mut stream = Box::pin(stream_chat_with_body(ep, body, max_tokens).await?);
    let mut text = String::new();
    while let Some(event) = stream.next().await {
        match event? {
            SseEvent::TextDelta(delta) => text.push_str(&delta),
            SseEvent::Error(msg) => return Err(msg),
            _ => {}
        }
    }
    if text.trim().is_empty() {
        return Err("模型没有返回文本（流式回复为空）".to_string());
    }
    Ok(text)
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
    post_messages(ep, system, Value::Array(content), max_tokens, ONE_SHOT_TIMEOUT_SECS).await
}

/// reqwest's Display is just "error sending request for url (...)"; the
/// real cause (DNS / connect refused / operation timed out / TLS) lives in
/// the `source` chain. Flatten the chain so failures are diagnosable.
pub fn error_chain(err: &(dyn std::error::Error + 'static)) -> String {
    let mut parts = vec![err.to_string()];
    let mut source = err.source();
    while let Some(cause) = source {
        let text = cause.to_string();
        if parts.last() != Some(&text) {
            parts.push(text);
        }
        source = cause.source();
    }
    parts.join(" ← ")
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
/// content blocks (Anthropic shape; converted per protocol).
async fn post_messages(
    ep: &ChatEndpoint,
    system: &str,
    content: Value,
    max_tokens: u32,
    timeout_secs: u64,
) -> Result<String, String> {
    let url = chat_url(ep);
    let mut body = match ep.protocol {
        Protocol::Anthropic => {
            let mut body = json!({
                "model": ep.model,
                "max_tokens": max_tokens,
                "system": system,
                "messages": [ { "role": "user", "content": content } ],
            });
            // One-shot helpers (summaries, frame analysis) want the answer,
            // not a reasoning trace: measured 69s -> 8s on a 720p board photo.
            // Only ask for that where it is allowed — MiniMax rejects
            // `disabled` outright and requires adaptive thinking, so the field
            // is omitted there.
            if allows_disabled_thinking(&ep.model) {
                body["thinking"] = json!({ "type": "disabled" });
            }
            body
        }
        Protocol::OpenAi => {
            let mut messages: Vec<Value> = Vec::new();
            if !system.trim().is_empty() {
                messages.push(json!({ "role": "system", "content": system }));
            }
            messages.push(json!({
                "role": "user",
                "content": anthropic_content_to_openai_parts(&content),
            }));
            json!({
                "model": ep.model,
                "max_tokens": max_tokens,
                "messages": messages,
            })
        }
    };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| format!("client: {e}"))?;

    // Reasoning models (MiniMax in particular) can burn the whole budget on the
    // thinking block and return no text at all. Retry once with a larger budget
    // instead of surfacing a bare "empty" error.
    let mut budget = max_tokens;
    for attempt in 0..2 {
        body["max_tokens"] = json!(budget);
        let resp = apply_auth(client.post(&url), ep)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("摘要请求失败: {}", error_chain(&e)))?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            return Err(format!("HTTP {status}: {}", text.trim()));
        }
        let value: Value = resp.json().await.map_err(|e| format!("摘要解析失败: {e}"))?;
        let (text, truncated) = match ep.protocol {
            Protocol::Anthropic => {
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
                let truncated = value["stop_reason"].as_str() == Some("max_tokens");
                (text, truncated)
            }
            Protocol::OpenAi => {
                let text = value["choices"][0]["message"]["content"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let truncated = value["choices"][0]["finish_reason"].as_str() == Some("length");
                (text, truncated)
            }
        };
        if !text.trim().is_empty() {
            return Ok(text);
        }
        if truncated && attempt == 0 {
            budget = (budget * 3).min(8192);
            continue;
        }
        let only_thinking = ep.protocol == Protocol::Anthropic
            && value["content"]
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

/// Converts an Anthropic content payload (string, or blocks array with
/// `image`/`text` entries) into the OpenAI message-content shape: a plain
/// string when there are no images, otherwise a parts array.
fn anthropic_content_to_openai_parts(content: &Value) -> Value {
    match content {
        Value::String(s) => json!(s),
        Value::Array(blocks) => {
            let mut parts: Vec<Value> = Vec::new();
            let mut text = String::new();
            for block in blocks {
                match block["type"].as_str().unwrap_or("") {
                    "image" => parts.push(json!({
                        "type": "image_url",
                        "image_url": {
                            "url": format!(
                                "data:{};base64,{}",
                                block["source"]["media_type"].as_str().unwrap_or("image/png"),
                                block["source"]["data"].as_str().unwrap_or(""),
                            ),
                        }
                    })),
                    "text" => {
                        if let Some(t) = block["text"].as_str() {
                            text.push_str(t);
                        }
                    }
                    _ => {}
                }
            }
            if parts.is_empty() {
                return json!(text);
            }
            parts.push(json!({ "type": "text", "text": text }));
            Value::Array(parts)
        }
        other => other.clone(),
    }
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
    chat_url(ep)
}

/// Request body for the agent loop: full message list plus optional tools.
/// Anthropic shape — [`messages_with_tools`] converts per protocol.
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

/// OpenAI counterpart of [`build_tool_body`]: converts the agent loop's
/// Anthropic-shaped messages and tool definitions into chat-completions form.
pub fn build_openai_tool_body(
    model: &str,
    system: &str,
    messages: &[Value],
    tools: Option<&[Value]>,
    max_tokens: u32,
) -> Value {
    let mut body = json!({
        "model": model,
        "max_tokens": max_tokens,
        "messages": anthropic_messages_to_openai(system, messages),
    });
    if let Some(tools) = tools.filter(|t| !t.is_empty()) {
        body["tools"] = json!(anthropic_tools_to_openai(tools));
    }
    body
}

/// Converts the agent loop's Anthropic-shaped message list into OpenAI
/// chat-completions messages. `system` becomes the leading system message.
///
/// Conversions that matter for the research loop:
/// - `tool_use` blocks on an assistant turn → `assistant.tool_calls[]`
///   (arguments re-serialized as the JSON string OpenAI expects);
/// - `tool_result` blocks on a user turn → one `role:"tool"` message each
///   (consecutive tool messages are legal; they must directly follow the
///   assistant tool_calls turn, which the loop's shape already guarantees);
/// - image + text blocks on a user turn → content parts.
pub fn anthropic_messages_to_openai(system: &str, messages: &[Value]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    if !system.trim().is_empty() {
        out.push(json!({ "role": "system", "content": system }));
    }
    for msg in messages {
        let role = msg["role"].as_str().unwrap_or("user");
        match msg["content"] {
            Value::String(ref s) => {
                out.push(json!({ "role": role, "content": s }));
            }
            Value::Array(ref blocks) => {
                if role == "assistant" {
                    let mut text = String::new();
                    let mut tool_calls: Vec<Value> = Vec::new();
                    for block in blocks {
                        match block["type"].as_str().unwrap_or("") {
                            "text" => {
                                if let Some(t) = block["text"].as_str() {
                                    text.push_str(t);
                                }
                            }
                            "tool_use" => {
                                tool_calls.push(json!({
                                    "id": block["id"],
                                    "type": "function",
                                    "function": {
                                        "name": block["name"],
                                        "arguments": block["input"].to_string(),
                                    },
                                }));
                            }
                            _ => {}
                        }
                    }
                    let content = if text.is_empty() {
                        Value::Null
                    } else {
                        json!(text)
                    };
                    let mut m = json!({ "role": "assistant", "content": content });
                    if !tool_calls.is_empty() {
                        m["tool_calls"] = Value::Array(tool_calls);
                    }
                    out.push(m);
                } else {
                    // user (or system) blocks: tool results become tool
                    // messages, text/images become a trailing user turn.
                    for block in blocks {
                        if block["type"].as_str() == Some("tool_result") {
                            out.push(json!({
                                "role": "tool",
                                "tool_call_id": block["tool_use_id"],
                                "content": tool_result_text(&block["content"]),
                            }));
                        }
                    }
                    let parts: Vec<Value> = blocks
                        .iter()
                        .filter(|b| b["type"].as_str() != Some("tool_result"))
                        .map(|b| anthropic_content_to_openai_parts(b))
                        .filter(|p| !p.as_str().map(|s| s.is_empty()).unwrap_or(false))
                        .collect();
                    if !parts.is_empty() {
                        if parts.iter().all(|p| p["type"].as_str() == Some("text")) {
                            let joined: String = parts
                                .iter()
                                .filter_map(|p| p["text"].as_str())
                                .collect::<Vec<_>>()
                                .join("");
                            out.push(json!({ "role": role, "content": joined }));
                        } else {
                            out.push(json!({ "role": role, "content": Value::Array(parts) }));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Flattens a `tool_result` content (string or blocks array) into plain text.
fn tool_result_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        other => other.to_string(),
    }
}

/// Converts Anthropic tool definitions (`{name, description, input_schema}`)
/// into OpenAI function-tool shape.
pub fn anthropic_tools_to_openai(tools: &[Value]) -> Vec<Value> {
    tools
        .iter()
        .map(|t| {
            json!({
                "type": "function",
                "function": {
                    "name": t["name"],
                    "description": t.get("description").cloned().unwrap_or(json!("")),
                    "parameters": t.get("input_schema").cloned().unwrap_or(json!({
                        "type": "object",
                        "properties": {},
                    })),
                },
            })
        })
        .collect()
}

/// Parse a non-streaming OpenAI chat-completions reply: message content plus
/// `tool_calls` (whose `arguments` is a JSON string that must be parsed).
pub fn parse_openai_reply(value: &Value) -> Result<MessagesReply, String> {
    if let Some(message) = value["error"]["message"].as_str() {
        return Err(format!("模型返回错误：{message}"));
    }
    let choice = &value["choices"][0];
    let message = &choice["message"];
    let text = message["content"].as_str().unwrap_or("").to_string();
    let mut tool_calls = Vec::new();
    for call in message["tool_calls"].as_array().into_iter().flatten() {
        let input = call["function"]["arguments"]
            .as_str()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .unwrap_or_else(|| json!({}));
        tool_calls.push(ApiToolCall {
            id: call["id"].as_str().unwrap_or("").to_string(),
            name: call["function"]["name"].as_str().unwrap_or("").to_string(),
            input,
        });
    }
    let stop_reason = match choice["finish_reason"].as_str() {
        Some("length") => "max_tokens".to_string(),
        Some(other) => other.to_string(),
        None => String::new(),
    };
    Ok(MessagesReply {
        text,
        tool_calls,
        stop_reason,
        input_tokens: value["usage"]["prompt_tokens"].as_u64().unwrap_or(0),
        output_tokens: value["usage"]["completion_tokens"].as_u64().unwrap_or(0),
    })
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
    let body = match ep.protocol {
        Protocol::Anthropic => build_tool_body(&ep.model, system, messages, tools, max_tokens),
        Protocol::OpenAi => build_openai_tool_body(&ep.model, system, messages, tools, max_tokens),
    };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(180))
        .build()
        .map_err(|e| format!("client: {e}"))?;
    let builder = apply_auth(client.post(messages_url(ep)), ep).json(&body);
    let resp = send_with_retry(&client, &builder, "研究请求失败").await?;
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        return Err(format!("HTTP {}: {}", status.as_u16(), text.trim()));
    }
    let value: Value = resp.json().await.map_err(|e| format!("研究解析失败: {e}"))?;
    match ep.protocol {
        Protocol::Anthropic => parse_messages_reply(&value),
        Protocol::OpenAi => parse_openai_reply(&value),
    }
}

/// POSTs to `{base_url}/v1/messages` and returns a stream of parsed SSE events.
/// Network/HTTP errors are surfaced as `Err` items; a server `error` event is
/// also surfaced as `Err` so the caller can stop.
pub async fn stream_chat(
    ep: &ChatEndpoint,
    input: &ChatInput,
) -> Result<impl futures_util::Stream<Item = Result<SseEvent, String>>, String> {
    stream_chat_budgeted(ep, input, crate::context_budget::CHAT_OUTPUT).await
}

pub(crate) async fn stream_chat_budgeted(
    ep: &ChatEndpoint,
    input: &ChatInput,
    max_tokens: u32,
) -> Result<impl futures_util::Stream<Item = Result<SseEvent, String>>, String> {
    let body = build_request_body(&ep.model, &ep.system, input, ep.vision)?;
    stream_chat_with_body(ep, body, max_tokens).await
}

/// Streams a reply for a request body built by the caller (a translation
/// batch, say) with its own `max_tokens`. The body is expected in the
/// Anthropic shape (what [`build_request_body`] produces); when the endpoint
/// speaks OpenAI it is rebuilt into chat-completions form here so callers
/// stay protocol-agnostic. The body's `stream` flag must already be set.
pub async fn stream_chat_with_body(
    ep: &ChatEndpoint,
    mut body: Value,
    max_tokens: u32,
) -> Result<impl futures_util::Stream<Item = Result<SseEvent, String>>, String> {
    body["max_tokens"] = json!(max_tokens);
    body["stream"] = json!(true);
    let mut parser = match ep.protocol {
        Protocol::Anthropic => {
            if allows_disabled_thinking(&ep.model) {
                body["thinking"] = json!({ "type": "disabled" });
            }
            SseParser::new()
        }
        Protocol::OpenAi => {
            body = rebuild_openai_stream_body(body);
            SseParser::with_protocol(Protocol::OpenAi)
        }
    };
    let url = chat_url(ep);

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

    let send_fut = apply_auth(client.post(&url), ep)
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

/// Rebuilds a caller-supplied Anthropic-shaped streaming body
/// (`system` + `messages` [+ `tools`]) into OpenAI chat-completions form.
/// Unknown Anthropic-only fields (`thinking`) are dropped — strict relays
/// reject unknown parameters outright.
fn rebuild_openai_stream_body(body: Value) -> Value {
    let system = match &body["system"] {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    };
    let messages = body["messages"].as_array().cloned().unwrap_or_default();
    let tools = body["tools"].as_array().cloned();
    let mut out = json!({
        "model": body["model"],
        "max_tokens": body["max_tokens"],
        "stream": true,
        "stream_options": { "include_usage": true },
        "messages": anthropic_messages_to_openai(&system, &messages),
    });
    if let Some(tools) = tools.filter(|t| !t.is_empty()) {
        out["tools"] = json!(anthropic_tools_to_openai(&tools));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;
    use std::error::Error as StdError;
    use tokio::io::AsyncWriteExt;

    /// Raw-TCP server that answers with an SSE body (content-length framed,
    /// like the other mock servers here).
    async fn spawn_sse_server(reply: String) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut reader = tokio::io::BufReader::new(&mut socket);
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                    break;
                }
                if line == "\r\n" {
                    break;
                }
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                reply.len(),
                reply
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.flush().await.unwrap();
            let _ = socket.shutdown().await;
        });
        format!("http://{addr}")
    }

    /// The card path must stream: a Cloudflare-fronted relay killed the
    /// non-streaming card request with HTTP 524 once generation passed the
    /// edge's ~100s window. Both wire dialects must join their deltas.
    #[tokio::test]
    async fn complete_streaming_joins_streamed_text() {
        let sse = "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"卡片\"}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"正文\"}}\n\n\
event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n".to_string();
        let base_url = spawn_sse_server(sse).await;
        let ep = ChatEndpoint {
            base_url,
            auth_token: "tok".into(),
            model: "claude-test".into(),
            system: String::new(),
            vision: false,
            protocol: Protocol::Anthropic,
        };
        let out = complete_streaming(&ep, "sys", "prompt", 500).await.unwrap();
        assert_eq!(out, "卡片正文");
    }

    #[tokio::test]
    async fn complete_streaming_works_over_openai_protocol() {
        let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"content\":\"世界\"}}]}\n\n\
data: [DONE]\n\n".to_string();
        let base_url = spawn_sse_server(sse).await;
        let ep = ChatEndpoint {
            base_url,
            auth_token: "tok".into(),
            model: "gpt-test".into(),
            system: String::new(),
            vision: false,
            protocol: Protocol::OpenAi,
        };
        let out = complete_streaming(&ep, "sys", "prompt", 500).await.unwrap();
        assert_eq!(out, "你好世界");
    }

    /// The reqwest-style display hides the real cause; the chain must end
    /// with it (the 23:5x 研读卡片 "error sending request" diagnosis).
    #[test]
    fn error_chain_flattens_the_source_chain() {
        #[derive(Debug)]
        struct Wrapper(std::io::Error);
        impl std::fmt::Display for Wrapper {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "error sending request for url (https://x)")
            }
        }
        impl StdError for Wrapper {
            fn source(&self) -> Option<&(dyn StdError + 'static)> {
                Some(&self.0)
            }
        }
        let wrapped = Wrapper(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "operation timed out",
        ));
        let text = error_chain(&wrapped);
        assert!(text.starts_with("error sending request for url (https://x)"));
        assert!(text.contains("← operation timed out"));
    }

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
            protocol: crate::llm::Protocol::Anthropic,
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
            protocol: crate::llm::Protocol::Anthropic,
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
            protocol: crate::llm::Protocol::Anthropic,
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
            protocol: crate::llm::Protocol::Anthropic,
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
    fn reading_header_names_the_paper_and_page() {
        let input = ChatInput {
            paper_label: Some("《Mistral 7B》 第 4 页".into()),
            ..ChatInput::default()
        };
        let text = compose_user_text(&input);
        assert!(text.contains("【当前阅读：《Mistral 7B》 第 4 页】"), "{text}");
    }

    #[test]
    fn transcript_header_names_the_episode_and_playhead() {
        let input = ChatInput {
            transcript_context: Some("这一段讲满秩分解。".into()),
            playback_label: Some("《E1》 2:00".into()),
            question: "它在说什么".into(),
            ..Default::default()
        };
        let text = compose_user_text(&input);
        assert!(text.contains("【当前视频：《E1》 2:00 · 讲解片段】"), "{text}");
        // 无播放点时保持旧头部，不出现空标签。
        let plain = compose_user_text(&ChatInput {
            transcript_context: Some("片段".into()),
            question: "q".into(),
            ..Default::default()
        });
        assert!(plain.contains("【当前视频讲解片段】"));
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
            protocol: crate::llm::Protocol::Anthropic,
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
            protocol: crate::llm::Protocol::Anthropic,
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
            protocol: crate::llm::Protocol::Anthropic,
        };
        let stream = stream_chat(&ep, &ChatInput::default())
            .await
            .expect("request ok");
        let results: Vec<Result<SseEvent, String>> = stream.collect().await;
        assert_eq!(results.len(), 1);
        assert!(results[0].is_err());
        assert!(results[0].as_ref().unwrap_err().contains("overloaded"));
    }

    // ---------- OpenAI protocol ----------

    /// Capturing server that answers with an SSE stream, so an OpenAI
    /// endpoint test can assert both the rebuilt request body and the parsed
    /// events.
    async fn spawn_capturing_sse_server(
        sse: &'static str,
    ) -> (String, tokio::sync::oneshot::Receiver<Value>, tokio::sync::oneshot::Sender<()>)
    {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let (keep_tx, keep_rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = &keep_rx; // hold until test end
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
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                sse.len(),
                sse
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.flush().await.unwrap();
            let _ = socket.shutdown().await;
        });
        (format!("http://{addr}"), rx, keep_tx)
    }

    #[test]
    fn openai_request_body_shape() {
        let input = ChatInput {
            question: "什么是秩?".into(),
            history: vec![ChatTurn {
                role: "user".into(),
                content: "上一问".into(),
            }],
            images: vec![Image {
                media_type: "image/png".into(),
                data_base64: "AAAA".into(),
            }],
            ..Default::default()
        };
        let body = build_openai_request_body("gpt-6.3-astra", "你是助教。", &input, true).unwrap();
        assert_eq!(body["model"], "gpt-6.3-astra");
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][0]["content"], "你是助教。");
        assert_eq!(body["messages"][1]["role"], "user");
        assert_eq!(body["messages"][1]["content"], "上一问");
        let parts = body["messages"][2]["content"].as_array().unwrap();
        assert_eq!(parts[0]["type"], "image_url");
        assert_eq!(
            parts[0]["image_url"]["url"],
            "data:image/png;base64,AAAA"
        );
        assert_eq!(parts[1]["type"], "text");
        assert_eq!(body["stream_options"]["include_usage"], true);
        // No Anthropic-only fields leak into the OpenAI envelope.
        assert!(body.get("system").is_none());
        assert!(body.get("thinking").is_none());
    }

    #[test]
    fn openai_sse_parses_deltas_usage_and_done() {
        let mut p = SseParser::with_protocol(Protocol::OpenAi);
        p.feed(
            "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n\
             data: {\"choices\":[{\"delta\":{\"content\":\"矩阵\"}}]}\n\n\
             data: {\"choices\":[{\"delta\":{\"content\":\"的秩\"},\"finish_reason\":null}]}\n\n\
             data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":42,\"completion_tokens\":7}}\n\n\
             data: [DONE]\n\n",
        );
        assert_eq!(
            p.drain(),
            vec![
                SseEvent::TextDelta("矩阵".into()),
                SseEvent::TextDelta("的秩".into()),
                SseEvent::Usage(42),
                SseEvent::Done,
            ]
        );
    }

    #[test]
    fn openai_sse_length_maps_to_truncated() {
        let mut p = SseParser::with_protocol(Protocol::OpenAi);
        p.feed(
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n\n\
             data: [DONE]\n\n",
        );
        assert_eq!(p.drain(), vec![SseEvent::Truncated, SseEvent::Done]);
    }

    #[test]
    fn openai_sse_surfaces_error_envelope() {
        let mut p = SseParser::with_protocol(Protocol::OpenAi);
        p.feed("data: {\"error\":{\"message\":\"group not allowed\"}}\n\n");
        assert_eq!(
            p.drain(),
            vec![SseEvent::Error("group not allowed".into())]
        );
    }

    #[test]
    fn parse_openai_reply_extracts_text_and_tool_calls() {
        let reply = serde_json::json!({
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": "先查资料",
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": {
                            "name": "search",
                            "arguments": "{\"query\":\"秩\"}",
                        },
                    }],
                },
                "finish_reason": "tool_calls",
            }],
            "usage": {"prompt_tokens": 10, "completion_tokens": 5},
        });
        let parsed = parse_openai_reply(&reply).unwrap();
        assert_eq!(parsed.text, "先查资料");
        assert_eq!(parsed.tool_calls.len(), 1);
        assert_eq!(parsed.tool_calls[0].id, "call_1");
        assert_eq!(parsed.tool_calls[0].name, "search");
        assert_eq!(parsed.tool_calls[0].input["query"], "秩");
        assert_eq!(parsed.stop_reason, "tool_calls");
        assert_eq!(parsed.input_tokens, 10);
        assert_eq!(parsed.output_tokens, 5);

        let truncated = parse_openai_reply(&json!({
            "choices": [{"message": {"content": "截断"}, "finish_reason": "length"}],
        }))
        .unwrap();
        assert_eq!(truncated.stop_reason, "max_tokens");

        let err = parse_openai_reply(&json!({
            "error": {"message": "no dispatch"},
        }));
        assert!(err.unwrap_err().contains("no dispatch"));
    }

    #[test]
    fn anthropic_messages_to_openai_converts_tool_loop() {
        let system = "研究助手";
        let messages = vec![
            json!({"role": "user", "content": "总结这篇论文"}),
            json!({"role": "assistant", "content": json!([
                {"type": "text", "text": "我先搜索。"},
                {"type": "tool_use", "id": "call_1", "name": "search", "input": {"q": "秩"}},
            ])}),
            json!({"role": "user", "content": json!([
                {"type": "tool_result", "tool_use_id": "call_1", "content": "搜索结果文本"},
            ])}),
        ];
        let out = anthropic_messages_to_openai(system, &messages);
        assert_eq!(out.len(), 4);
        assert_eq!(out[0]["role"], "system");
        assert_eq!(out[1]["role"], "user");
        assert_eq!(out[2]["role"], "assistant");
        assert_eq!(out[2]["content"], "我先搜索。");
        assert_eq!(out[2]["tool_calls"][0]["id"], "call_1");
        assert_eq!(out[2]["tool_calls"][0]["function"]["name"], "search");
        // arguments is the JSON-string OpenAI expects
        let args = out[2]["tool_calls"][0]["function"]["arguments"].as_str().unwrap();
        let args: Value = serde_json::from_str(args).unwrap();
        assert_eq!(args["q"], "秩");
        assert_eq!(out[3]["role"], "tool");
        assert_eq!(out[3]["tool_call_id"], "call_1");
        assert_eq!(out[3]["content"], "搜索结果文本");
    }

    #[test]
    fn anthropic_tools_to_openai_wraps_input_schema() {
        let out = anthropic_tools_to_openai(&[json!({
            "name": "search",
            "description": "搜索文献",
            "input_schema": {"type": "object", "properties": {"q": {"type": "string"}}},
        })]);
        assert_eq!(out[0]["type"], "function");
        assert_eq!(out[0]["function"]["name"], "search");
        assert_eq!(out[0]["function"]["parameters"]["type"], "object");
    }

    #[test]
    fn chat_url_handles_v1_suffixed_openai_bases() {
        let mk = |base: &str| ChatEndpoint {
            base_url: base.into(),
            auth_token: "t".into(),
            model: "m".into(),
            system: String::new(),
            vision: false,
            protocol: Protocol::OpenAi,
        };
        assert_eq!(
            chat_url(&mk("https://timicc.com")),
            "https://timicc.com/v1/chat/completions"
        );
        assert_eq!(
            chat_url(&mk("http://127.0.0.1:11434/v1")),
            "http://127.0.0.1:11434/v1/chat/completions"
        );
        assert_eq!(
            chat_url(&mk("https://ark.example/api/coding/")),
            "https://ark.example/api/coding/v1/chat/completions"
        );
    }

    #[tokio::test]
    async fn stream_chat_with_body_rebuilds_anthropic_body_for_openai() {
        let sse = "\
            data: {\"choices\":[{\"delta\":{\"content\":\"秩定义\"}}]}\n\n\
            data: [DONE]\n\n";
        let (base_url, rx, _keep) = spawn_capturing_sse_server(sse).await;
        let ep = ChatEndpoint {
            base_url,
            auth_token: "tok".into(),
            model: "gpt-6.3-astra".into(),
            system: "你是助教".into(),
            vision: false,
            protocol: Protocol::OpenAi,
        };
        // Caller supplies the Anthropic-shaped body (the translation path).
        let input = ChatInput {
            question: "定义".into(),
            ..Default::default()
        };
        let anthropic_body = build_request_body(&ep.model, &ep.system, &input, false).unwrap();
        let stream = stream_chat_with_body(&ep, anthropic_body, 2048)
            .await
            .expect("stream ok");
        let events: Vec<SseEvent> = stream
            .map(|r| r.expect("no error"))
            .collect()
            .await;
        assert_eq!(events, vec![SseEvent::TextDelta("秩定义".into()), SseEvent::Done]);

        let posted = rx.await.unwrap();
        assert!(posted.get("system").is_none(), "system must fold into messages");
        assert!(posted.get("thinking").is_none());
        assert_eq!(posted["max_tokens"], 2048);
        assert_eq!(posted["messages"][0]["role"], "system");
        assert_eq!(posted["messages"][0]["content"], "你是助教");
        assert_eq!(posted["messages"][1]["role"], "user");
    }

    #[tokio::test]
    async fn stream_chat_openai_end_to_end() {
        let sse = "\
            data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\n\
            data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":9}}\n\n\
            data: [DONE]\n\n";
        let (base_url, _keep) = spawn_mock_sse_server("200 OK", sse).await;
        let ep = ChatEndpoint {
            base_url,
            auth_token: "tok".into(),
            model: "gpt-6.3-astra".into(),
            system: "sys".into(),
            vision: false,
            protocol: Protocol::OpenAi,
        };
        let stream = stream_chat(&ep, &ChatInput::default()).await.expect("ok");
        let events: Vec<SseEvent> = stream.map(|r| r.expect("no error")).collect().await;
        assert_eq!(
            events,
            vec![
                SseEvent::TextDelta("你好".into()),
                SseEvent::Usage(9),
                SseEvent::Done,
            ]
        );
    }

    #[tokio::test]
    async fn messages_with_tools_openai_converts_and_parses() {
        let reply = r#"{"choices":[{"message":{"role":"assistant","content":"","tool_calls":[{"id":"c1","type":"function","function":{"name":"search","arguments":"{\"q\":\"秩\"}"}}]},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":3,"completion_tokens":4}}"#;
        let (base_url, rx) = spawn_capturing_server(reply.to_string()).await;
        let ep = ChatEndpoint {
            base_url,
            auth_token: "tok".into(),
            model: "gpt-6.3-astra".into(),
            system: String::new(),
            vision: false,
            protocol: Protocol::OpenAi,
        };
        let messages = vec![
            json!({"role": "user", "content": "查一下"}),
            json!({"role": "assistant", "content": json!([
                {"type": "tool_use", "id": "c0", "name": "search", "input": {"q": "旧"}},
            ])}),
            json!({"role": "user", "content": json!([
                {"type": "tool_result", "tool_use_id": "c0", "content": "旧结果"},
            ])}),
        ];
        let tools = Some(&[json!({
            "name": "search",
            "description": "搜索",
            "input_schema": {"type": "object", "properties": {}},
        })][..]);
        let parsed = messages_with_tools(&ep, "sys", &messages, tools, 100).await.unwrap();
        assert_eq!(parsed.tool_calls[0].name, "search");
        assert_eq!(parsed.tool_calls[0].input["q"], "秩");

        let posted = rx.await.unwrap();
        assert_eq!(posted["messages"][0]["role"], "system");
        assert_eq!(posted["messages"][1]["role"], "user");
        assert_eq!(posted["messages"][2]["tool_calls"][0]["id"], "c0");
        assert_eq!(posted["messages"][3]["role"], "tool");
        assert_eq!(posted["tools"][0]["type"], "function");
    }
}
