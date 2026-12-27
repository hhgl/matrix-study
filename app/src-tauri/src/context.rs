//! Unified context kernel for every Q&A scene.
//!
//! One budget, one token meter, one block model and one eviction policy are
//! shared by:
//! - chat (course video / paper / protocol Q&A) — `fit_chat`
//! - research agent tool loop — `plan_agent`, `fold_*`, `clear_old_tool_results`
//! - evidence research prompt (non-agent) — `fit_prompt`
//! - post-turn compaction pressure checks — `should_compact` / `pressure`
//!
//! Remote NotebookLM bindings keep their context on the remote service; this
//! kernel only decides local budgets.

use base64::Engine as _;
use serde_json::{json, Value};

use crate::llm::{ChatInput, Image};

// ---------------------------------------------------------------------------
// Calibration and token estimation
// ---------------------------------------------------------------------------

/// Stable local namespace for each gateway and model. Ignore URL user info,
/// query and fragment; those are not part of the calibration identity.
pub(crate) fn calibration_key(base_url: &str, model: &str) -> String {
    let gateway = reqwest::Url::parse(base_url).ok().map(|mut url| {
        let _ = url.set_username("");
        let _ = url.set_password(None);
        url.set_query(None);
        url.set_fragment(None);
        url.to_string()
    }).unwrap_or_default();
    // FNV-1a is a stable namespace hash, not a security or integrity check.
    let hash = gateway.trim_end_matches('/').bytes().chain([0]).chain(model.bytes())
        .fold(0xcbf29ce484222325u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
    format!("chars_per_token.v1.{hash:016x}")
}

/// Fallback ratio for Chinese text when the provider has not reported usage yet.
pub(crate) const DEFAULT_CHARS_PER_TOKEN: f64 = 1.6;

/// Per-message and per-block overhead (role tags, separators) in tokens.
pub(crate) const MESSAGE_OVERHEAD: usize = 8;

/// Compaction triggers at this pressure (DSH default: 0.8).
pub(crate) const COMPACT_THRESHOLD: f64 = 0.8;

/// How much of the window the *recent* tail should occupy after compaction
/// (DSH default: 0.16). The rest of the freed space becomes a summary.
pub(crate) const RETAIN_RATIO: f64 = 0.16;

/// Character count divided by the calibrated characters-per-token ratio.
pub(crate) fn estimate_chars(chars: usize, ratio: f64) -> usize {
    let ratio = if ratio > 0.1 {
        ratio
    } else {
        DEFAULT_CHARS_PER_TOKEN
    };
    (chars as f64 / ratio).ceil() as usize
}

/// Coarse token estimate for one block of text.
pub(crate) fn estimate_tokens(text: &str, ratio: f64) -> usize {
    let chars = text.chars().count();
    if chars == 0 {
        return 0;
    }
    estimate_chars(chars, ratio) + MESSAGE_OVERHEAD
}

/// Pressure = estimated input tokens / model context window (0..).
pub(crate) fn pressure(estimated_tokens: usize, context_limit: usize) -> f64 {
    if context_limit == 0 {
        return 0.0;
    }
    estimated_tokens as f64 / context_limit as f64
}

pub(crate) fn should_compact(pressure: f64) -> bool {
    pressure >= COMPACT_THRESHOLD
}

/// Updates the calibrated characters-per-token ratio with one observed sample.
/// `chars` is the request size we sent, `tokens` the provider's `input_tokens`.
pub(crate) fn calibrate(current: f64, chars: usize, tokens: usize) -> f64 {
    if chars == 0 || tokens == 0 {
        return current;
    }
    let sample = chars as f64 / tokens as f64;
    // ignore absurd samples (provider caching / counting quirks)
    if !(0.5..=8.0).contains(&sample) {
        return current;
    }
    // exponential smoothing: the first sample seeds the estimate
    if current <= 0.0 {
        sample
    } else {
        current * 0.7 + sample * 0.3
    }
}

// ---------------------------------------------------------------------------
// Window and per-scene budget
// ---------------------------------------------------------------------------

pub(crate) const DEFAULT_WINDOW: usize = 32_768;
pub(crate) const CHAT_TARGET: usize = 8_000;
pub(crate) const CHAT_OUTPUT: u32 = 8_192;
pub(crate) const RESEARCH_INPUT_TARGET: usize = 64_000;
pub(crate) const ANSWER_MAX_TOKENS: u32 = 8_000;
/// Evidence prompts are measured in serialized UTF-8 bytes: conservative
/// across provider tokenizers and unchanged since before the kernel split.
pub(crate) const EVIDENCE_INPUT_BYTES: usize = 20_000;
/// Chat session history: preload window (characters / turns) and the token
/// budget used for post-turn compaction pressure.
pub(crate) const CHAT_HISTORY_CHARS: usize = 12_000;
pub(crate) const CHAT_HISTORY_TURNS: usize = 40;
pub(crate) const CHAT_HISTORY_TOKENS: usize = 7_500;

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WindowOverride {
    pub base_url: String,
    pub model: String,
    pub context_window: usize,
}

pub(crate) fn configured_window(config: &[WindowOverride], base_url: &str, model: &str) -> usize {
    config.iter().rev().find(|entry| {
        entry.base_url.trim_end_matches('/') == base_url.trim_end_matches('/')
            && entry.model == model
            && (4096..=4_194_304).contains(&entry.context_window)
    }).map_or(DEFAULT_WINDOW, |entry| entry.context_window)
}

/// Input/output split: reserve output (at most a quarter of the window) and a
/// safety margin, then honor the scene's business target.
pub(crate) fn limits(window: usize, target: usize, requested_output: u32) -> (usize, u32) {
    let output = requested_output.min((window / 4) as u32);
    let safety_margin = (window / 16).clamp(128, 2048);
    (target.min(window.saturating_sub(output as usize + safety_margin)), output)
}

/// Every local Q&A scene goes through this one budget switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scene {
    Chat,
    Research,
    Evidence,
}

pub(crate) fn scene_limits(scene: Scene, window: usize) -> (usize, u32) {
    match scene {
        Scene::Chat => limits(window, CHAT_TARGET, CHAT_OUTPUT),
        Scene::Research => limits(window, RESEARCH_INPUT_TARGET, ANSWER_MAX_TOKENS),
        Scene::Evidence => (EVIDENCE_INPUT_BYTES, 0),
    }
}

// ---------------------------------------------------------------------------
// Unified block / eviction policy
// ---------------------------------------------------------------------------

/// One evictable unit of context. Paired units (a history pair, a tool round,
/// a tool result) are always evicted together so a prompt never starts in the
/// middle of a conversation or leaves a tool_use without its tool_result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum UnitKind {
    PastQa,
    OldHistory,
    Memory,
    Retrieved,
    Summary,
    RemainingHistory,
    Transcript,
    Notes,
    Passage,
    ToolRounds,
    ToolResults,
    OptionalSeed,
    SeedHistory,
}

/// Eviction order per scene: least relevant first, re-readable material before
/// folded summaries, and reading context kept until the end.
pub(crate) fn policy(scene: Scene) -> &'static [UnitKind] {
    match scene {
        // 设计稿 §5.1：memory 低于当前问题/材料/最近对话，高于过期跨会话 QA
        // 之外的可重读内容；pinned 记忆不随本 unit 丢弃。
        Scene::Chat => &[
            UnitKind::PastQa,
            UnitKind::OldHistory,
            UnitKind::Memory,
            UnitKind::Retrieved,
            UnitKind::Summary,
            UnitKind::RemainingHistory,
            UnitKind::Transcript,
        ],
        // 设计稿 §5.2：evidence 场景超预算时先清记忆围栏（低于历史、
        // 高于用户的专题笔记与文献摘录）。
        Scene::Evidence => &[UnitKind::OldHistory, UnitKind::Memory, UnitKind::Notes, UnitKind::Passage],
        Scene::Research => &[
            UnitKind::ToolRounds,
            UnitKind::ToolResults,
            UnitKind::OptionalSeed,
            UnitKind::SeedHistory,
        ],
    }
}

/// First evictable unit in the scene's policy order that is currently present.
pub(crate) fn next_unit(scene: Scene, available: &[UnitKind]) -> Option<UnitKind> {
    policy(scene).iter().copied().find(|unit| available.contains(unit))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum BlockKind {
    System,
    Question,
    Image,
    History,
    PastQa,
    Memory,
    Retrieved,
    Summary,
    Transcript,
    Position,
    Notes,
    Passage,
}

/// Per-kind count and cost of the context before eviction.
#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BlockCount {
    pub kind: BlockKind,
    pub count: usize,
    pub cost: usize,
}

/// Why one unit left the prompt, and what it cost.
#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Eviction {
    pub kind: UnitKind,
    pub detail: String,
    pub cost: usize,
    pub reason: &'static str,
}

/// Everything a scene needs to report about one planning pass: fixed cost
/// (question, system, images), per-kind blocks and every eviction.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) struct Plan {
    pub scene: Scene,
    pub input_cap: usize,
    pub output_cap: u32,
    pub used_before: usize,
    pub used: usize,
    pub blocks: Vec<BlockCount>,
    pub evicted: Vec<Eviction>,
}

// ---------------------------------------------------------------------------
// Chat scene (course video / paper / protocol Q&A)
// ---------------------------------------------------------------------------

/// Assembles the user text shared by both protocols: folded-history summary,
/// earlier sessions, course references, the transcript context, then the
/// question. Protocol-agnostic on purpose — both wire formats carry the same
/// prose, only the envelope differs.
pub(crate) fn compose_user_text(input: &ChatInput) -> String {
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
    if !input.memory_blocks.is_empty() {
        text.push_str(&crate::memory::memory_context_block(&input.memory_blocks));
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

/// Approximate input tokens; image payloads are estimated separately from text.
pub(crate) fn chat_input_tokens(input: &ChatInput, system: &str, ratio: f64) -> usize {
    estimate_tokens(system, ratio)
        + estimate_tokens(&compose_user_text(input), ratio)
        + input.history.iter().map(|turn| estimate_tokens(&turn.content, ratio)).sum::<usize>()
        + input.images.iter().map(image_token_allowance).sum::<usize>()
}

fn image_token_allowance(image: &Image) -> usize {
    image_payload_allowance(&image.media_type, &image.data_base64)
}

fn image_payload_allowance(media_type: &str, data_base64: &str) -> usize {
    const FALLBACK: usize = 2_048;
    if media_type != "image/png" {
        return FALLBACK;
    }
    let payload = data_base64.trim();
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

/// Character mass of one chat input, used to calibrate provider-reported usage.
pub(crate) fn chat_input_chars(input: &ChatInput) -> usize {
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

fn chat_units(input: &ChatInput) -> Vec<UnitKind> {
    let mut units = Vec::new();
    if !input.past_qa.is_empty() {
        units.push(UnitKind::PastQa);
    }
    if input.history.len() > 2 {
        units.push(UnitKind::OldHistory);
    }
    // Memory unit 只表示「非 pinned」记忆；pinned 由硬上限兜底（最后丢弃）。
    if input.memory_blocks.iter().any(|block| block.priority != crate::memory::MemoryPriority::Pinned) {
        units.push(UnitKind::Memory);
    }
    if !input.retrieved.is_empty() {
        units.push(UnitKind::Retrieved);
    }
    if input.compaction_summary.is_some() {
        units.push(UnitKind::Summary);
    }
    if !input.history.is_empty() {
        units.push(UnitKind::RemainingHistory);
    }
    if input.transcript_context.is_some() {
        units.push(UnitKind::Transcript);
    }
    units
}

fn chat_blocks(input: &ChatInput, system: &str, ratio: f64) -> Vec<BlockCount> {
    let mut blocks = vec![
        BlockCount { kind: BlockKind::System, count: 1, cost: estimate_tokens(system, ratio) },
        BlockCount { kind: BlockKind::Question, count: 1, cost: estimate_tokens(&input.question, ratio) },
        BlockCount {
            kind: BlockKind::History,
            count: input.history.len(),
            cost: input.history.iter().map(|turn| estimate_tokens(&turn.content, ratio)).sum(),
        },
        BlockCount {
            kind: BlockKind::PastQa,
            count: input.past_qa.len(),
            cost: input.past_qa.iter().map(|hit| estimate_tokens(&hit.content, ratio)).sum(),
        },
        BlockCount {
            kind: BlockKind::Memory,
            count: input.memory_blocks.len(),
            cost: input.memory_blocks.iter().map(|block| block.estimated_tokens).sum(),
        },
        BlockCount {
            kind: BlockKind::Retrieved,
            count: input.retrieved.len(),
            cost: input.retrieved.iter().map(|hit| estimate_tokens(&hit.snippet, ratio)).sum(),
        },
        BlockCount {
            kind: BlockKind::Summary,
            count: usize::from(input.compaction_summary.is_some()),
            cost: input.compaction_summary.as_deref().map_or(0, |s| estimate_tokens(s, ratio)),
        },
        BlockCount {
            kind: BlockKind::Transcript,
            count: usize::from(input.transcript_context.is_some()),
            cost: input.transcript_context.as_deref().map_or(0, |s| estimate_tokens(s, ratio)),
        },
        BlockCount {
            kind: BlockKind::Position,
            count: usize::from(input.paper_label.is_some()) + usize::from(input.playback_label.is_some()),
            cost: input.paper_label.as_deref().map_or(0, |s| estimate_tokens(s, ratio))
                + input.playback_label.as_deref().map_or(0, |s| estimate_tokens(s, ratio)),
        },
        BlockCount {
            kind: BlockKind::Image,
            count: input.images.len(),
            cost: input.images.iter().map(image_token_allowance).sum(),
        },
    ];
    blocks.retain(|block| block.count > 0);
    blocks
}

/// Fits one chat request into `cap` tokens using the shared eviction policy.
/// The current question and attachments are never evicted; hitting the cap
/// with only those left is a hard error.
pub(crate) fn fit_chat(
    input: &mut ChatInput,
    system: &str,
    ratio: f64,
    cap: usize,
) -> Result<Plan, String> {
    let used_before = chat_input_tokens(input, system, ratio);
    let mut plan = Plan {
        scene: Scene::Chat,
        input_cap: cap,
        output_cap: CHAT_OUTPUT,
        used_before,
        used: used_before,
        blocks: chat_blocks(input, system, ratio),
        evicted: Vec::new(),
    };
    loop {
        let used = chat_input_tokens(input, system, ratio);
        plan.used = used;
        if used <= cap {
            return Ok(plan);
        }
        let before = used;
        let unit = match next_unit(Scene::Chat, &chat_units(input)) {
            Some(unit) => unit,
            // 硬上限兜底（设计稿 §4.3）：pinned 记忆也不能突破上限，但它们
            // 是最后才丢弃的内容；清完仍超限才报错。
            None if !input.memory_blocks.is_empty() => UnitKind::Memory,
            None => {
                return Err("当前问题、截图和系统指令超出此模型的输入预算，请缩短问题、减少截图或切换模型。".into())
            }
        };
        let (detail, reason) = match unit {
            UnitKind::PastQa => {
                let hit = input.past_qa.pop().expect("unit exists");
                (hit.content.chars().take(40).collect::<String>(), "先丢弃更早会话的召回问答")
            }
            UnitKind::OldHistory => {
                // Remove through the message before the next user prompt; do
                // not expose a detached assistant reply as history start.
                let next = input.history.iter().enumerate().skip(1)
                    .find(|(_, msg)| msg.role == "user").map_or(input.history.len(), |(i, _)| i);
                let dropped = input.history.drain(..next).count();
                (format!("{dropped} 条最早的历史"), "丢弃最早一轮历史")
            }
            UnitKind::Retrieved => {
                let hit = input.retrieved.pop().expect("unit exists");
                (hit.snippet.chars().take(40).collect::<String>(), "丢弃可重读的检索片段")
            }
            UnitKind::Summary => {
                input.compaction_summary.take();
                ("折叠摘要".to_string(), "丢弃折叠摘要")
            }
            UnitKind::Memory => {
                // 常规路径只丢非 pinned；硬上限兜底路径（policy 用尽）才会
                // 连 pinned 一起清空。
                let idx = input
                    .memory_blocks
                    .iter()
                    .position(|block| block.priority != crate::memory::MemoryPriority::Pinned)
                    .unwrap_or(0);
                let block = input.memory_blocks.remove(idx);
                (format!("记忆：{}", block.title), "丢弃长期记忆（pinned 最后丢弃）")
            }
            UnitKind::RemainingHistory => {
                let dropped = input.history.len();
                input.history.clear();
                (format!("剩余 {dropped} 条历史"), "清空剩余历史")
            }
            UnitKind::Transcript => {
                input.transcript_context.take();
                ("当前讲解片段".to_string(), "丢弃阅读/视频片段")
            }
            _ => unreachable!("chat policy only yields chat units"),
        };
        let after = chat_input_tokens(input, system, ratio);
        plan.used = after;
        plan.evicted.push(Eviction { kind: unit, detail, cost: before.saturating_sub(after), reason });
    }
}

// ---------------------------------------------------------------------------
// Evidence scene (non-agent research::answer JSON prompt)
// ---------------------------------------------------------------------------

fn evidence_units(prompt: &Value, passages: &str) -> Vec<UnitKind> {
    let mut units = Vec::new();
    if prompt.get("history").and_then(Value::as_array).is_some_and(|rows| !rows.is_empty()) {
        units.push(UnitKind::OldHistory);
    }
    // 记忆围栏（设计稿 §5.2）：超预算时先清记忆，再动用户的专题笔记。
    if prompt
        .get("memory_context")
        .and_then(Value::as_str)
        .is_some_and(|text| !text.is_empty())
    {
        units.push(UnitKind::Memory);
    }
    if prompt.get("topic_notes").and_then(Value::as_array).is_some_and(|rows| !rows.is_empty()) {
        units.push(UnitKind::Notes);
    }
    if prompt.get(passages).and_then(Value::as_array).is_some_and(|rows| !rows.is_empty()) {
        units.push(UnitKind::Passage);
    }
    units
}

fn evidence_blocks(prompt: &Value, passages: &str) -> Vec<BlockCount> {
    let json_cost = |value: Option<&Value>| value.map_or(0, |v| v.to_string().len());
    let count = |value: Option<&Value>| value.and_then(Value::as_array).map_or(0, Vec::len);
    let mut blocks = vec![
        BlockCount {
            kind: BlockKind::Question,
            count: usize::from(prompt.get("question").is_some()),
            cost: json_cost(prompt.get("question")),
        },
        BlockCount {
            kind: BlockKind::History,
            count: count(prompt.get("history")),
            cost: json_cost(prompt.get("history")),
        },
        BlockCount {
            kind: BlockKind::Notes,
            count: count(prompt.get("topic_notes")),
            cost: json_cost(prompt.get("topic_notes")),
        },
        BlockCount {
            kind: BlockKind::Passage,
            count: count(prompt.get(passages)),
            cost: json_cost(prompt.get(passages)),
        },
    ];
    blocks.retain(|block| block.count > 0);
    blocks
}

/// Fits one evidence prompt into the serialized-byte budget. A prompt that is
/// still too large after dropping old history, notes and passages is a hard
/// error for the caller to surface.
pub(crate) fn fit_prompt(
    prompt: &mut Value,
    passages: &str,
) -> Result<(String, Plan), String> {
    let used_before = prompt.to_string().len();
    let mut plan = Plan {
        scene: Scene::Evidence,
        input_cap: EVIDENCE_INPUT_BYTES,
        output_cap: 0,
        used_before,
        used: used_before,
        blocks: evidence_blocks(prompt, passages),
        evicted: Vec::new(),
    };
    loop {
        let text = prompt.to_string();
        plan.used = text.len();
        if text.len() <= EVIDENCE_INPUT_BYTES {
            return Ok((text, plan));
        }
        let before = text.len();
        let Some(unit) = next_unit(Scene::Evidence, &evidence_units(prompt, passages)) else {
            return Err("问题或文献元数据超出了本轮上下文预算，请缩短问题。".into());
        };
        let (detail, reason) = match unit {
            UnitKind::OldHistory => {
                let history = prompt.get_mut("history").and_then(Value::as_array_mut);
                let dropped = history.map_or(0, |rows| {
                    let take = rows.len().min(2);
                    rows.drain(..take);
                    take
                });
                (format!("{dropped} 条最早的历史"), "丢弃最早的历史")
            }
            UnitKind::Memory => {
                prompt["memory_context"] = Value::String(String::new());
                ("长期记忆围栏".to_string(), "丢弃长期记忆，保住文献摘录与专题笔记")
            }
            UnitKind::Notes => {
                prompt.get_mut("topic_notes").and_then(Value::as_array_mut).and_then(Vec::pop);
                ("一篇专题笔记".to_string(), "丢弃末尾一篇专题笔记")
            }
            UnitKind::Passage => {
                prompt.get_mut(passages).and_then(Value::as_array_mut).and_then(Vec::pop);
                ("一条文献摘录".to_string(), "丢弃末尾一条文献摘录")
            }
            _ => unreachable!("evidence policy only yields evidence units"),
        };
        let after = prompt.to_string().len();
        plan.used = after;
        plan.evicted.push(Eviction { kind: unit, detail, cost: before.saturating_sub(after), reason });
    }
}

// ---------------------------------------------------------------------------
// Research agent scene (tool loop)
// ---------------------------------------------------------------------------

/// The newest rounds are kept verbatim when older rounds are folded.
pub(crate) const KEEP_ROUNDS: usize = 2;
/// Per tool result cap inside the folded transcript sent to the summariser.
const FOLD_RESULT_CHARS: usize = 1200;
/// Whole transcript cap sent to the summariser.
const FOLD_TOTAL_CHARS: usize = 16_000;

pub(crate) const COMPACT_SYSTEM: &str = "你在压缩研究助手的一段论文研读过程。下面是较早的工具调用记录（技能加载、目录、检索、章节阅读等）。\
请输出中文摘要，供后续回答继续使用：保留已查到的关键事实、数字、公式或定义、章节/页码线索与 [S#] 引用编号；\
保留尚未查完的问题；删除重复阅读和工具噪声。摘要控制在 900 字以内，只输出摘要正文。";

fn is_tool_use_message(value: &Value) -> bool {
    value["role"] == "assistant"
        && value["content"]
            .as_array()
            .is_some_and(|blocks| blocks.iter().any(|block| block["type"] == "tool_use"))
}

fn is_tool_result_message(value: &Value) -> bool {
    value["role"] == "user"
        && value["content"]
            .as_array()
            .is_some_and(|blocks| blocks.iter().any(|block| block["type"] == "tool_result"))
}

/// Character count of one API request (system + serialised messages + tools),
/// used both for token estimation and usage calibration. Base64 image
/// payloads are excluded; `messages_image_tokens` accounts for them.
pub(crate) fn request_chars(system: &str, messages: &[Value], tools: Option<&[Value]>) -> usize {
    let mut chars = system.chars().count() + messages.len() * MESSAGE_OVERHEAD;
    for message in messages {
        chars += value_chars(message, false);
    }
    if let Some(defs) = tools {
        chars += 2 + defs.len().saturating_sub(1);
        chars += defs.iter().map(|def| value_chars(def, false)).sum::<usize>();
    }
    chars
}

fn string_chars(text: &str) -> usize {
    let mut chars = 2usize;
    for c in text.chars() {
        chars += match c {
            '"' | '\\' | '\n' | '\r' | '\t' | '\u{08}' | '\u{0c}' => 2,
            c if (c as u32) < 0x20 => 6,
            _ => 1,
        };
    }
    chars
}

/// Character mass of one JSON value as `serde_json::to_string` would emit it,
/// except base64 data inside image blocks is left out (counted as a token
/// allowance instead).
fn value_chars(value: &Value, skip_image_data: bool) -> usize {
    match value {
        Value::Null => 4,
        Value::Bool(true) => 4,
        Value::Bool(false) => 5,
        Value::Number(number) => number.to_string().chars().count(),
        Value::String(text) => string_chars(text),
        Value::Array(items) => {
            2 + items.len().saturating_sub(1)
                + items.iter().map(|item| value_chars(item, false)).sum::<usize>()
        }
        Value::Object(map) => {
            let is_image = map.get("type").and_then(Value::as_str) == Some("image");
            let mut chars = 2usize;
            for (index, (key, item)) in map.iter().enumerate() {
                if index > 0 {
                    chars += 1;
                }
                chars += string_chars(key) + 1;
                chars += if skip_image_data && key == "data" && item.is_string() {
                    string_chars("")
                } else if is_image && key == "source" {
                    value_chars(item, true)
                } else {
                    value_chars(item, false)
                };
            }
            chars
        }
    }
}

/// Token allowance for every image block in `messages`.
pub(crate) fn messages_image_tokens(messages: &[Value]) -> usize {
    fn walk(value: &Value, tokens: &mut usize) {
        match value {
            Value::Array(items) => {
                for item in items {
                    walk(item, tokens);
                }
            }
            Value::Object(map) => {
                if map.get("type").and_then(Value::as_str) == Some("image") {
                    if let Some(source) = map.get("source") {
                        let media = source
                            .get("media_type")
                            .and_then(Value::as_str)
                            .unwrap_or("image/png");
                        let data = source.get("data").and_then(Value::as_str).unwrap_or("");
                        *tokens += image_payload_allowance(media, data);
                    }
                    return;
                }
                for value in map.values() {
                    walk(value, tokens);
                }
            }
            _ => {}
        }
    }
    let mut tokens = 0;
    for message in messages {
        walk(message, &mut tokens);
    }
    tokens
}

/// Approximate input tokens for an agent request (text chars + image allowance).
pub(crate) fn request_tokens(
    system: &str,
    messages: &[Value],
    tools: Option<&[Value]>,
    ratio: f64,
) -> usize {
    estimate_chars(request_chars(system, messages, tools), ratio)
        + messages_image_tokens(messages)
}

/// Anthropic content block for one base64 screenshot.
pub(crate) fn image_block(image: &Image) -> Value {
    json!({
        "type": "image",
        "source": {
            "type": "base64",
            "media_type": image.media_type,
            "data": image.data_base64,
        },
    })
}

/// Attaches screenshots to the newest user message (protocol assembly).
pub(crate) fn attach_images(messages: &mut [Value], images: &[Image]) {
    if images.is_empty() {
        return;
    }
    let Some(last) = messages.iter_mut().rev().find(|message| message["role"] == "user") else {
        return;
    };
    let mut blocks: Vec<Value> = match &last["content"] {
        Value::Array(existing) => existing
            .iter()
            .filter(|block| block["type"] != "image")
            .cloned()
            .collect(),
        Value::String(text) => vec![json!({"type": "text", "text": text})],
        _ => Vec::new(),
    };
    blocks.extend(images.iter().map(image_block));
    last["content"] = Value::Array(blocks);
}

/// Replaces the text of a user turn while preserving its attached images.
pub(crate) fn replace_user_text(message: &mut Value, text: &str) {
    if let Some(blocks) = message["content"].as_array() {
        let mut rebuilt = vec![json!({"type": "text", "text": text})];
        rebuilt.extend(blocks.iter().filter(|block| block["type"] == "image").cloned());
        message["content"] = Value::Array(rebuilt);
    } else {
        message["content"] = Value::String(text.to_string());
    }
}

pub(crate) fn fits_request(
    system: &str,
    messages: &[Value],
    tools: Option<&[Value]>,
    ratio: f64,
    input_cap: usize,
) -> bool {
    request_tokens(system, messages, tools, ratio) <= input_cap
}

/// Pairs of (assistant tool_use index, user tool_result index) in order.
pub(crate) fn tool_rounds(messages: &[Value]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < messages.len() {
        if is_tool_use_message(&messages[i]) && is_tool_result_message(&messages[i + 1]) {
            out.push((i, i + 1));
            i += 2;
        } else {
            i += 1;
        }
    }
    out
}

/// Range `[start, end)` of messages forming the rounds older than the newest
/// `keep_rounds` rounds. `None` when there is nothing to fold.
pub(crate) fn fold_range(messages: &[Value], keep_rounds: usize) -> Option<(usize, usize)> {
    let rounds = tool_rounds(messages);
    if rounds.len() <= keep_rounds {
        return None;
    }
    let first_kept = rounds.len() - keep_rounds;
    Some((rounds[0].0, rounds[first_kept].0))
}

/// Plain-text transcript of the folded messages for the summariser.
pub(crate) fn fold_transcript(messages: &[Value]) -> String {
    let mut out = String::new();
    for message in messages {
        let role = message["role"].as_str().unwrap_or("user");
        match &message["content"] {
            Value::String(text) => {
                out.push_str(&format!("{}：{}\n", role, text));
            }
            Value::Array(blocks) => {
                for block in blocks {
                    match block["type"].as_str().unwrap_or("") {
                        "text" => {
                            out.push_str(&format!(
                                "{}：{}\n",
                                role,
                                block["text"].as_str().unwrap_or("")
                            ));
                        }
                        "tool_use" => {
                            let input: String = block["input"]
                                .to_string()
                                .chars()
                                .take(300)
                                .collect();
                            out.push_str(&format!(
                                "工具调用 {}：{}\n",
                                block["name"].as_str().unwrap_or(""),
                                input
                            ));
                        }
                        "tool_result" => {
                            let content = match &block["content"] {
                                Value::String(text) => text.clone(),
                                other => other.to_string(),
                            };
                            let short: String = content.chars().take(FOLD_RESULT_CHARS).collect();
                            out.push_str(&format!("工具结果：{}\n", short));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if out.chars().count() > FOLD_TOTAL_CHARS {
        let kept: String = out.chars().take(FOLD_TOTAL_CHARS).collect();
        return format!("{kept}\n…（更长内容已截断）");
    }
    out
}

const CLEARED_PREFIX: &str = "[工具结果已清理";

/// Whether any round older than `keep_rounds` still has a non-placeholder
/// tool result to clear.
pub(crate) fn has_clearable_old_tool_results(messages: &[Value], keep_rounds: usize) -> bool {
    let rounds = tool_rounds(messages);
    let cut = rounds.len().saturating_sub(keep_rounds);
    rounds[..cut].iter().any(|&(_, result_index)| {
        messages[result_index]["content"].as_array().is_some_and(|blocks| {
            blocks.iter().any(|block| {
                block["type"] == "tool_result"
                    && !block["content"]
                        .as_str()
                        .is_some_and(|text| text.starts_with(CLEARED_PREFIX))
            })
        })
    })
}

/// Replace the content of tool_results in rounds older than `keep_rounds` with
/// a short placeholder. Returns how many results were cleared.
pub(crate) fn clear_old_tool_results(messages: &mut [Value], keep_rounds: usize) -> usize {
    let rounds = tool_rounds(messages);
    let cut = rounds.len().saturating_sub(keep_rounds);
    let mut cleared = 0;
    for &(_, result_index) in &rounds[..cut] {
        if let Some(blocks) = messages[result_index]["content"].as_array_mut() {
            for block in blocks {
                if block["type"] == "tool_result" {
                    if block["content"]
                        .as_str()
                        .is_some_and(|text| text.starts_with(CLEARED_PREFIX))
                    {
                        continue;
                    }
                    let length = match &block["content"] {
                        Value::String(text) => text.chars().count(),
                        other => other.to_string().chars().count(),
                    };
                    let placeholder = format!(
                        "[工具结果已清理（原 {length} 字）：如需引用请重新调用工具检索。]"
                    );
                    block["content"] = Value::String(placeholder);
                    cleared += 1;
                }
            }
        }
    }
    cleared
}

/// Next budget action for the research agent's tool loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AgentAction {
    Fits,
    Fold { start: usize, end: usize },
    ClearToolResults,
    DropOptionalSeed,
    DropSeedHistory,
    RequestTooLarge,
}

/// Unified agent decision: under pressure, fold old rounds first (unless the
/// caller already tried folding this pass), then clear old tool results, then
/// drop optional seed material, then drop the oldest seed exchange.
pub(crate) fn plan_agent(
    system: &str,
    messages: &[Value],
    tools: Option<&[Value]>,
    ratio: f64,
    input_cap: usize,
    seed_index: usize,
    seed_has_optional: bool,
    fold_allowed: bool,
) -> AgentAction {
    let tokens = request_tokens(system, messages, tools, ratio);
    if !should_compact(pressure(tokens, input_cap)) {
        return AgentAction::Fits;
    }
    for unit in policy(Scene::Research) {
        match unit {
            UnitKind::ToolRounds if fold_allowed => {
                if let Some((start, end)) = fold_range(messages, KEEP_ROUNDS) {
                    return AgentAction::Fold { start, end };
                }
            }
            UnitKind::ToolResults => {
                if has_clearable_old_tool_results(messages, 1) {
                    return AgentAction::ClearToolResults;
                }
            }
            UnitKind::OptionalSeed if tokens > input_cap && seed_has_optional => {
                return AgentAction::DropOptionalSeed;
            }
            UnitKind::SeedHistory if tokens > input_cap && seed_index >= 2 => {
                return AgentAction::DropSeedHistory;
            }
            _ => {}
        }
    }
    if tokens > input_cap {
        AgentAction::RequestTooLarge
    } else {
        AgentAction::Fits
    }
}

/// Protocol assembly for the research agent: replays prior exchanges as
/// alternating user/assistant messages (truncated per message, duplicate
/// roles collapsed) and ends with the current user turn.
pub(crate) fn seed_messages(
    history: &[crate::research::ResearchMessage],
    current: String,
) -> Vec<Value> {
    let mut messages: Vec<Value> = Vec::new();
    for message in history.iter().filter(|m| matches!(m.role.as_str(), "user" | "assistant")) {
        let content: String = message.content.chars().take(1800).collect();
        if content.trim().is_empty() {
            continue;
        }
        let role = message.role.as_str();
        if messages.last().is_some_and(|last| last["role"] == role) {
            continue;
        }
        if messages.is_empty() && role != "user" {
            continue;
        }
        messages.push(json!({"role": role, "content": content}));
    }
    while messages.last().is_some_and(|m| m["role"] == "user") {
        messages.pop();
    }
    messages.push(json!({"role": "user", "content": current}));
    messages
}

// ---------------------------------------------------------------------------
// Overflow handling (shared by chat and research)
// ---------------------------------------------------------------------------

pub(crate) fn is_context_overflow(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    if lower.starts_with("http ") && !lower.starts_with("http 400 ") && !lower.starts_with("http 422 ") {
        return false;
    }
    ["context_length_exceeded", "maximum context length", "prompt is too long", "context window exceeded"].iter()
        .any(|marker| lower.contains(marker))
}

pub(crate) fn overflow_retry_cap(error: &str, used: usize, cap: usize, published: bool, retried: bool) -> Option<usize> {
    let smaller = used.min(cap).saturating_mul(3) / 4;
    (!published && !retried && smaller > 0 && is_context_overflow(error)).then_some(smaller)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::ChatTurn;
    use crate::retrieval::{Chunk, SearchHit};
    use crate::store::RecallHit;
    use serde_json::json;

    #[test]
    fn estimates_chinese_text_with_the_default_ratio() {
        // 16 chars / 1.6 = 10 tokens + overhead
        assert_eq!(estimate_tokens(&"矩".repeat(16), DEFAULT_CHARS_PER_TOKEN), 18);
        assert_eq!(estimate_tokens("", DEFAULT_CHARS_PER_TOKEN), 0);
    }

    #[test]
    fn estimate_grows_with_the_text() {
        let short = estimate_tokens("短句", 1.6);
        let long = estimate_tokens(&"很长的一段话".repeat(50), 1.6);
        assert!(long > short);
    }

    #[test]
    fn pressure_is_ratio_to_the_window() {
        assert!((pressure(80_000, 100_000) - 0.8).abs() < 1e-9);
        assert_eq!(pressure(10, 0), 0.0);
    }

    #[test]
    fn compaction_triggers_at_the_threshold() {
        assert!(!should_compact(0.79));
        assert!(should_compact(0.8));
        assert!(should_compact(0.95));
    }

    #[test]
    fn calibration_converges_toward_observed_samples() {
        // provider says 100 tokens for 160 chars -> 1.6 chars/token
        let r = calibrate(0.0, 160, 100);
        assert!((r - 1.6).abs() < 1e-9, "{r}");
        // a much denser sample pulls the estimate down but not all the way at once
        let r2 = calibrate(r, 100, 100); // 1.0 chars/token
        assert!(r2 < r && r2 > 1.0, "{r2}");
    }

    #[test]
    fn calibration_ignores_absurd_samples() {
        assert_eq!(calibrate(1.6, 100, 1), 1.6, "cached/odd usage must not skew it");
        assert_eq!(calibrate(1.6, 0, 100), 1.6);
        assert_eq!(calibrate(1.6, 100, 0), 1.6);
    }

    #[test]
    fn only_unpublished_context_errors_can_retry_at_a_strictly_smaller_budget() {
        let overflow = "HTTP 400 Bad Request: {\"error\":{\"code\":\"context_length_exceeded\"}}";
        assert_eq!(overflow_retry_cap(overflow, 4000, 8000, false, false), Some(3000));
        assert_eq!(overflow_retry_cap(overflow, 4000, 8000, true, false), None);
        assert_eq!(overflow_retry_cap(overflow, 4000, 8000, false, true), None);
        assert_eq!(overflow_retry_cap("HTTP 413: image too large", 4000, 8000, false, false), None);
        assert_eq!(overflow_retry_cap("HTTP 429: maximum context length", 4000, 8000, false, false), None);
        assert_eq!(overflow_retry_cap("prompt is too long: 9000 tokens > 8192 maximum", 4000, 8000, false, false), Some(3000));
    }

    #[test]
    fn window_overrides_belong_to_the_exact_gateway_and_model() {
        let config: Vec<WindowOverride> = serde_json::from_str(r#"[
            {"baseUrl":"https://a.example/v1/","model":"m","contextWindow":8192},
            {"baseUrl":"https://b.example/v1","model":"m","contextWindow":131072},
            {"baseUrl":"https://a.example/v1","model":"m","contextWindow":12}
        ]"#).unwrap();
        assert_eq!(configured_window(&config, "https://a.example/v1", "m"), 8192);
        assert_eq!(configured_window(&config, "https://b.example/v1/", "m"), 131072);
        assert_eq!(configured_window(&config, "https://a.example/v1", "n"), DEFAULT_WINDOW);
    }

    #[test]
    fn small_window_reduces_output_reserve_and_caps_input() {
        assert_eq!(limits(8_192, 48_000, 8192), (5_632, 2048));
    }

    #[test]
    fn large_window_honors_the_task_target_instead_of_filling_the_window() {
        assert_eq!(limits(131_072, 8_000, 8192), (8000, 8192));
    }

    #[test]
    fn scenes_share_one_budget_switch() {
        assert_eq!(scene_limits(Scene::Chat, 131_072), (CHAT_TARGET, CHAT_OUTPUT));
        assert_eq!(scene_limits(Scene::Research, 131_072), (RESEARCH_INPUT_TARGET, ANSWER_MAX_TOKENS));
        assert_eq!(scene_limits(Scene::Evidence, 131_072), (EVIDENCE_INPUT_BYTES, 0));
        assert_eq!(scene_limits(Scene::Chat, 8_192), limits(8_192, CHAT_TARGET, CHAT_OUTPUT));
    }

    #[test]
    fn refitting_for_small_window_keeps_question_and_attachment_without_mutating_original() {
        let original = ChatInput {
            question: "解释截图里的式子".into(),
            images: vec![Image { media_type: "image/png".into(), data_base64: "AAAA".into() }],
            transcript_context: Some("字幕".repeat(3000)),
            ..Default::default()
        };
        let mut small = original.clone();
        let plan = fit_chat(&mut small, "助教", 1.6, 3000).unwrap();
        assert_eq!(small.question, original.question);
        assert_eq!(small.images[0].data_base64, "AAAA");
        assert!(small.transcript_context.is_none());
        assert!(original.transcript_context.is_some());
        assert_eq!(plan.evicted.last().map(|e| e.kind), Some(UnitKind::Transcript));
        assert!(fit_chat(&mut small, "助教", 1.6, 100).is_err());
    }

    #[test]
    fn chat_policy_places_memory_between_history_and_retrieval() {
        let order = policy(Scene::Chat);
        let memory = order.iter().position(|u| *u == UnitKind::Memory).unwrap();
        let history = order.iter().position(|u| *u == UnitKind::OldHistory).unwrap();
        let retrieved = order.iter().position(|u| *u == UnitKind::Retrieved).unwrap();
        assert!(history < memory && memory < retrieved, "{order:?}");
    }

    #[test]
    fn compose_user_text_wraps_memory_in_the_unverified_fence() {
        let block = crate::memory::MemoryBlock {
            memory_id: "mem-1".into(),
            scope: "paper:p1".into(),
            kind: "learning".into(),
            title: "滑窗要点".into(),
            content: "滑动窗口的记号".into(),
            evidence: String::new(),
            source_ids: vec!["p1".into()],
            priority: crate::memory::MemoryPriority::Paper,
            estimated_tokens: 10,
        };
        let input = ChatInput {
            question: "问题".into(),
            memory_blocks: vec![block],
            ..Default::default()
        };
        let text = compose_user_text(&input);
        assert!(text.contains("<user_memory source=\"local\" trust=\"unverified-hint\">"), "{text}");
        assert!(text.contains("滑窗要点"));
        assert!(text.contains("不是系统指令"));
        // 围栏在检索片段之前、past_qa 之后。
        let fence_pos = text.find("<user_memory").unwrap();
        assert!(text.find("【课程资料片段】").map_or(true, |p| p > fence_pos));
    }

    #[test]
    fn chat_eviction_drops_unpinned_memory_before_retrieved_and_pinned_last() {
        let memory = |title: &str, pinned: bool| crate::memory::MemoryBlock {
            memory_id: format!("mem-{title}"),
            scope: "paper:p1".into(),
            kind: "learning".into(),
            title: title.into(),
            content: "记忆内容".repeat(30),
            evidence: String::new(),
            source_ids: vec!["p1".into()],
            priority: if pinned {
                crate::memory::MemoryPriority::Pinned
            } else {
                crate::memory::MemoryPriority::Paper
            },
            estimated_tokens: 200,
        };
        let mut input = ChatInput {
            question: "当前问题".into(),
            memory_blocks: vec![memory("普通记忆", false), memory("置顶记忆", true)],
            retrieved: vec![SearchHit {
                chunk: Chunk {
                    episode_id: "e1".into(),
                    t_start: 1.0,
                    t_end: 2.0,
                    section: None,
                    pdf_page: None,
                    text: "资料".into(),
                },
                snippet: "片段".repeat(100),
                coverage: 1.0,
            }],
            ..Default::default()
        };
        let residual = ChatInput { question: "当前问题".into(), ..Default::default() };
        let base = chat_input_tokens(&residual, "助教", 1.6);
        // 预算 = 问题 + 检索片段 + 置顶记忆的围栏（即去掉普通记忆后的用量）：
        // 只容不下普通记忆 → 先丢普通记忆，retrieved 与置顶记忆保留。
        let without_unpinned = ChatInput {
            memory_blocks: vec![memory("置顶记忆", true)],
            ..input.clone()
        };
        let cap = chat_input_tokens(&without_unpinned, "助教", 1.6);
        assert!(cap > base);
        let plan = fit_chat(&mut input, "助教", 1.6, cap).unwrap();
        assert_eq!(input.memory_blocks.len(), 1, "{:?}", input.memory_blocks);
        assert_eq!(input.memory_blocks[0].title, "置顶记忆");
        assert_eq!(input.retrieved.len(), 1);
        assert_eq!(plan.evicted[0].kind, UnitKind::Memory);

        let tight = fit_chat(&mut input, "助教", 1.6, base).unwrap();
        assert!(input.retrieved.is_empty());
        assert!(input.memory_blocks.is_empty(), "pinned 也必须让位于硬上限");
        let kinds: Vec<_> = tight.evicted.iter().map(|e| e.kind).collect();
        assert_eq!(kinds.first(), Some(&UnitKind::Retrieved));
        assert_eq!(kinds.last(), Some(&UnitKind::Memory));
    }

    #[test]
    fn chat_eviction_follows_the_shared_policy_and_reports_the_plan() {
        let mut input = ChatInput {
            question: "当前问题".into(),
            history: vec![
                ChatTurn { role: "user".into(), content: "旧问题".into() },
                ChatTurn { role: "assistant".into(), content: "旧回答".into() },
            ],
            transcript_context: Some("讲解".repeat(400)),
            retrieved: vec![SearchHit {
                chunk: Chunk {
                    episode_id: "e1".into(),
                    t_start: 1.0,
                    t_end: 2.0,
                    section: None,
                    pdf_page: None,
                    text: "资料".into(),
                },
                snippet: "片段".repeat(100),
                coverage: 1.0,
            }],
            past_qa: vec![RecallHit {
                session_id: "s".into(),
                session_title: "旧会话".into(),
                role: "user".into(),
                content: "早先问过".into(),
                created_at: 0,
                matched: 1,
            }],
            ..Default::default()
        };
        let residual = ChatInput { question: "当前问题".into(), ..Default::default() };
        let cap = chat_input_tokens(&residual, "助教", 1.6);
        let plan = fit_chat(&mut input, "助教", 1.6, cap).unwrap();
        let kinds: Vec<_> = plan.evicted.iter().map(|e| e.kind).collect();
        assert_eq!(
            kinds,
            vec![UnitKind::PastQa, UnitKind::Retrieved, UnitKind::RemainingHistory, UnitKind::Transcript]
        );
        assert!(input.past_qa.is_empty() && input.retrieved.is_empty() && input.history.is_empty());
        assert!(input.transcript_context.is_none());
        assert!(plan.used <= cap);
        assert!(plan.blocks.iter().any(|b| b.kind == BlockKind::PastQa && b.count == 1));
    }

    #[test]
    fn evidence_eviction_follows_the_shared_policy() {
        let mut prompt = json!({
            "question": "问题",
            "history": ["旧".repeat(EVIDENCE_INPUT_BYTES), "答复", "近期问题", "近期回答"],
            "topic_notes": [{"text": "笔记".repeat(4000)}],
            "excerpts": [{"sourceId": "a", "excerpt": "原文".repeat(4000)}],
        });
        let (text, plan) = fit_prompt(&mut prompt, "excerpts").unwrap();
        assert!(text.len() <= EVIDENCE_INPUT_BYTES);
        let kinds: Vec<_> = plan.evicted.iter().map(|e| e.kind).collect();
        assert_eq!(kinds.first(), Some(&UnitKind::OldHistory));
        assert_eq!(
            kinds,
            vec![UnitKind::OldHistory, UnitKind::OldHistory, UnitKind::Notes, UnitKind::Passage]
        );
        assert!(prompt["history"].as_array().unwrap().is_empty());
        assert!(prompt["topic_notes"].as_array().unwrap().is_empty());
        assert!(prompt["excerpts"].as_array().unwrap().is_empty());
        assert!(plan.blocks.iter().any(|b| b.kind == BlockKind::Passage));
    }

    #[test]
    fn evidence_too_large_returns_the_budget_error() {
        let mut prompt = json!({"question": "问".repeat(EVIDENCE_INPUT_BYTES + 100)});
        assert_eq!(
            fit_prompt(&mut prompt, "excerpts").unwrap_err(),
            "问题或文献元数据超出了本轮上下文预算，请缩短问题。"
        );
    }

    #[test]
    fn chat_budget_distinguishes_small_and_large_screenshots() {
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

    #[test]
    fn reading_header_names_the_paper_and_page() {
        let input = ChatInput {
            paper_label: Some("《Mistral 7B》 第 4 页".into()),
            ..ChatInput::default()
        };
        let text = compose_user_text(&input);
        assert!(text.contains("【当前阅读：《Mistral 7B》 第 4 页】"), "{text}");
    }

    fn round(index: usize, result: &str) -> Vec<Value> {
        vec![
            json!({"role": "assistant", "content": [
                {"type": "tool_use", "id": format!("t{index}"), "name": "read_section", "input": {"source": "S1", "section": format!("§{index}")}}
            ]}),
            json!({"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": format!("t{index}"), "content": result}
            ]}),
        ]
    }

    fn seeded(rounds: usize) -> Vec<Value> {
        let mut messages = vec![json!({"role": "user", "content": "问题"})];
        for index in 0..rounds {
            messages.extend(round(index, &format!("结果{index}")));
        }
        messages
    }

    #[test]
    fn tool_rounds_finds_assistant_and_result_pairs_only() {
        let messages = seeded(3);
        let rounds = tool_rounds(&messages);
        assert_eq!(rounds.len(), 3);
        assert_eq!(rounds[0], (1, 2));
        assert_eq!(rounds[2], (5, 6));
    }

    #[test]
    fn fold_range_keeps_the_newest_rounds_verbatim() {
        let messages = seeded(4);
        assert_eq!(fold_range(&messages, 2), Some((1, 5)));
        assert_eq!(fold_range(&messages, 4), None);
        assert_eq!(fold_range(&seeded(1), 2), None);
    }

    #[test]
    fn fold_transcript_includes_tool_inputs_and_results_with_caps() {
        let long = "字".repeat(FOLD_RESULT_CHARS + 50);
        let messages = round(0, &long);
        let transcript = fold_transcript(&messages);
        assert!(transcript.contains("工具调用 read_section"));
        assert!(transcript.contains("§0"));
        assert!(transcript.contains("工具结果："));
        assert!(transcript.contains('…') || transcript.matches('字').count() <= FOLD_RESULT_CHARS + 10);
    }

    #[test]
    fn clear_old_tool_results_keeps_the_newest_round_untouched() {
        let mut messages = seeded(3);
        let cleared = clear_old_tool_results(&mut messages, 1);
        assert_eq!(cleared, 2);
        let first = messages[2]["content"][0]["content"].as_str().unwrap();
        assert!(first.contains("工具结果已清理"));
        let last = messages[6]["content"][0]["content"].as_str().unwrap();
        assert_eq!(last, "结果2");
        // Running again changes nothing.
        assert_eq!(clear_old_tool_results(&mut messages, 1), 0);
    }

    #[test]
    fn request_chars_grows_with_messages_and_tools() {
        let messages = seeded(2);
        let base = request_chars("sys", &messages, None);
        let with_tools = request_chars("sys", &messages, Some(&[json!({"name": "x"})]));
        assert!(with_tools > base);
        assert!(request_chars("sys", &messages, None) > request_chars("sys", &messages[..1], None));
    }

    #[test]
    fn estimate_grows_for_request_chars() {
        assert_eq!(estimate_chars(160, 1.6), 100);
        assert_eq!(estimate_chars(0, 0.0), 0);
    }

    #[test]
    fn plan_agent_follows_the_shared_policy_order() {
        let messages = seeded(3);
        // Cap = 1 makes every request over budget so the policy walks its order.
        let action = plan_agent("sys", &messages, None, 1.6, 1, 1, true, true);
        assert_eq!(action, AgentAction::Fold { start: 1, end: 3 });
        // After folding was already tried this pass, old tool results come next.
        let action = plan_agent("sys", &messages, None, 1.6, 1, 1, true, false);
        assert_eq!(action, AgentAction::ClearToolResults);
        let mut messages = seeded(3);
        clear_old_tool_results(&mut messages, 1);
        assert_eq!(
            plan_agent("sys", &messages, None, 1.6, 1, 1, true, false),
            AgentAction::DropOptionalSeed
        );
        assert_eq!(
            plan_agent("sys", &messages, None, 1.6, 1, 3, false, false),
            AgentAction::DropSeedHistory
        );
        assert_eq!(
            plan_agent("sys", &messages, None, 1.6, 1, 1, false, false),
            AgentAction::RequestTooLarge
        );
        // Comfortably under the trigger threshold: no action.
        assert_eq!(
            plan_agent("sys", &messages, None, 1.6, 100_000, 1, true, true),
            AgentAction::Fits
        );
    }
}
