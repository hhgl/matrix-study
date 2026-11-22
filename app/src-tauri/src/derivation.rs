//! Turn a captured video frame into a structured derivation.
//!
//! The user pauses on a slide/blackboard that contains a formula derivation and
//! presses "capture frame". We send the PNG to a vision model with a strict
//! JSON contract and store the result so it can be re-read later.
//!
//! Everything here except `parse_derivation`/`decode_base64`/`fingerprint` is a
//! plain data type shared with the store and the Tauri commands.

use serde::{Deserialize, Serialize};

/// Instruction sent alongside the frame. The JSON contract must stay in sync
/// with [`DerivationDraft`].
/// Used when the user crops a figure/diagram/page region out of a paper.
pub const FIGURE_PROMPT: &str = concat!(
    "你是专业论文阅读助手。用户给你一张从论文中截取的图表/公式/段落图片。",
    "请用中文输出一个 JSON 对象（不要代码块、不要解释），字段如下：\n",
    "{\"title\": \"图表的简短标题\", \"summary\": \"一句话说明它在讲什么\", ",
    "\"steps\": [{\"text\": \"观察到的要点\", \"latex\": \"\"}], ",
    "\"symbols\": [{\"name\": \"符号\", \"meaning\": \"含义\"}], ",
    "\"result\": \"结论/趋势/关键取值\", \"confidence\": \"high|medium|low\"}\n",
    "这张图是论文页面的局部裁剪：可能只有公式、可能图文混排、也可能只截到图表的一部分；",
    "只解读图中确实可见的内容，不要推测被裁掉的上下文；公式用 $...$ 或 $$...$$；",
    "看不清的字符写 ?；若图里没有可解读的数学内容（例如只剩图注），就在 summary 里说明。"
);

pub const DERIVATION_PROMPT: &str = r#"你是一名数学课程助教。用户会给你一帧课程视频截图，画面里通常是板书或幻灯片，可能包含公式推导。

请只转录画面中真实可见的内容：
1. 公式一律用 LaTeX 书写：行内 $...$，独立成行用 $$...$$，多行对齐用 \begin{aligned}...\end{aligned}。
2. 按画面上的顺序拆成步骤；每一步的 text 是一句简短中文，说明这一步在做什么；latex 是该步的公式（没有公式就留空字符串）。
3. 看不清的符号写成 ?，不要猜测，也不要补全画面里没有的推导。
4. 若画面只有标题或文字、没有推导，steps 可以是空数组，summary 描述画面内容即可。
5. title 用一句话概括这一帧在讲什么（不超过 30 字）。
6. confidence 取 high / medium / low：清晰印刷体为 high，手写或模糊为 medium，大片不清为 low。

7. 画面通常是教室：老师、课桌、走动的人都不是教学内容，**只关注黑板或投影区域**上的公式与文字。

只输出一个 JSON 对象，不要代码块、不要任何解释文字：
{"title":"...","summary":"...","steps":[{"text":"...","latex":"..."}],"symbols":[{"name":"\\mu","meaning":"X 的期望"}],"result":"...","confidence":"high"}"#;

/// One derivation step as returned by the model.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DerivationStep {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub latex: String,
}

/// A symbol the frame defines or uses.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DerivationSymbol {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub meaning: String,
}

/// Model output before it is attached to a course/episode/time.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DerivationDraft {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub steps: Vec<DerivationStep>,
    #[serde(default)]
    pub symbols: Vec<DerivationSymbol>,
    #[serde(default)]
    pub result: String,
    #[serde(default)]
    pub confidence: String,
}

/// One stored derivation. `image_path` is relative to the course directory so
/// the package stays self-contained.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Derivation {
    pub id: String,
    pub course_id: String,
    pub episode_id: String,
    pub video_time: f64,
    pub section: Option<String>,
    pub pdf_page: Option<i64>,
    pub image_path: String,
    pub image_fingerprint: String,
    pub title: String,
    pub summary: String,
    pub steps: Vec<DerivationStep>,
    pub symbols: Vec<DerivationSymbol>,
    pub result: String,
    pub confidence: String,
    pub model: String,
    pub created_at: i64,
    /// "derivation" for a video frame, "figure" for a cropped PDF figure.
    #[serde(default = "default_kind")]
    pub kind: String,
}

fn default_kind() -> String {
    "derivation".to_string()
}

/// Parses the model's JSON answer.
///
/// The model is asked to emit a bare object, but in practice it sometimes wraps
/// it in a code fence or adds a sentence before/after. Slicing from the first
/// `{` to the last `}` makes those variants work without weakening the contract.
pub fn parse_derivation(raw: &str) -> Result<DerivationDraft, String> {
    let text = raw.trim();
    if text.is_empty() {
        return Err("模型返回了空内容".to_string());
    }
    let start = text
        .find('{')
        .ok_or_else(|| "模型没有返回 JSON 对象".to_string())?;
    let end = text
        .rfind('}')
        .ok_or_else(|| "模型返回的 JSON 不完整".to_string())?;
    if end <= start {
        return Err("模型返回的 JSON 不完整".to_string());
    }
    let json = &text[start..=end];
    let mut draft: DerivationDraft =
        serde_json::from_str(json).map_err(|e| format!("无法解析模型返回的推导：{e}"))?;
    draft.title = draft.title.trim().to_string();
    draft.summary = draft.summary.trim().to_string();
    draft.result = draft.result.trim().to_string();
    draft.steps.retain(|s| !s.text.trim().is_empty() || !s.latex.trim().is_empty());
    draft.symbols.retain(|s| !s.name.trim().is_empty());
    draft.confidence = normalize_confidence(&draft.confidence);
    if draft.title.is_empty() {
        draft.title = if draft.steps.is_empty() {
            "画面内容".to_string()
        } else {
            "公式推导".to_string()
        };
    }
    Ok(draft)
}

fn normalize_confidence(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "high" => "high",
        "low" => "low",
        _ => "medium",
    }
    .to_string()
}

/// Cheap, stable content fingerprint used to de-duplicate repeat captures of
/// the same frame. FNV-1a is fine here: it is not security-relevant, only a
/// cache key that must survive app restarts.
pub fn fingerprint(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Fingerprint of a capture *set*: merged captures must not share their cache
/// key with either frame sent on its own.
pub fn fingerprint_of_frames(frames: &[&[u8]]) -> String {
    let mut joined = Vec::new();
    for frame in frames {
        joined.extend_from_slice(&(frame.len() as u64).to_le_bytes());
        joined.extend_from_slice(frame);
    }
    fingerprint(&joined)
}

/// Prompt accompanying the frames. `count` > 1 means the user captured the same
/// board twice and wants the missing steps stitched together.
pub fn frames_prompt(count: usize, cropped: bool) -> String {
    let area = if cropped {
        "这是课程视频中黑板/投影区域的截图（已裁掉教室环境）。"
    } else {
        "这是课程视频的一帧截图。"
    };
    if count <= 1 {
        format!("{area}请按要求输出 JSON。")
    } else {
        format!(
            "{area}前后共 {count} 帧，按时间先后排列：第一帧最早，最后一帧最晚；\n\
             同一块板书在后一帧里补全了被擦掉的内容，答案以最后一帧的完整板书为准。\n\
             请合并这些帧的信息，输出一条完整、不重复的推导。"
        )
    }
}

/// Decodes standard base64 (padding optional). The app only ever receives
/// canvas-produced PNG data, so strict handling of the alphabet is enough.
pub fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() / 4 * 3);
    let mut buffer: u32 = 0;
    let mut bits = 0u8;
    for c in input.chars() {
        if c.is_whitespace() || c == '=' {
            if c == '=' {
                break;
            }
            continue;
        }
        let value = match c {
            'A'..='Z' => c as u32 - 'A' as u32,
            'a'..='z' => c as u32 - 'a' as u32 + 26,
            '0'..='9' => c as u32 - '0' as u32 + 52,
            '+' => 62,
            '/' => 63,
            _ => return Err(format!("非法的 base64 字符：{c}")),
        };
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    if out.is_empty() {
        return Err("图片数据为空".to_string());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_plain_json_answer() {
        let raw = r#"{"title":"切比雪夫不等式","summary":"用马尔可夫不等式","steps":[{"text":"对 (X-μ)² 用马尔可夫","latex":"P \\le \\frac{\\sigma^2}{\\varepsilon^2}"}],"symbols":[{"name":"\\mu","meaning":"期望"}],"result":"P \\le \\sigma^2/\\varepsilon^2","confidence":"high"}"#;
        let draft = parse_derivation(raw).unwrap();
        assert_eq!(draft.title, "切比雪夫不等式");
        assert_eq!(draft.steps.len(), 1);
        assert_eq!(draft.symbols.len(), 1);
        assert_eq!(draft.confidence, "high");
    }

    #[test]
    fn parses_json_wrapped_in_a_code_fence() {
        let raw = "好的，识别结果如下：\n```json\n{\"title\":\"柯西不等式\",\"steps\":[]}\n```\n以上。";
        let draft = parse_derivation(raw).unwrap();
        assert_eq!(draft.title, "柯西不等式");
        assert!(draft.steps.is_empty());
        assert_eq!(draft.summary, "");
    }

    #[test]
    fn fills_missing_fields_and_normalises_confidence() {
        let raw = r#"{"summary":"一页幻灯片","confidence":"HIGH"}"#;
        let draft = parse_derivation(raw).unwrap();
        assert_eq!(draft.title, "画面内容");
        assert_eq!(draft.confidence, "high");
        assert!(draft.steps.is_empty());

        let unknown = parse_derivation(r#"{"title":"x","confidence":"very sure"}"#).unwrap();
        assert_eq!(unknown.confidence, "medium");
    }

    #[test]
    fn rejects_answers_without_json() {
        assert!(parse_derivation("对不起，我看不清").is_err());
        assert!(parse_derivation("").is_err());
        assert!(parse_derivation("{}").is_ok());
    }

    #[test]
    fn drops_empty_steps_and_symbols() {
        let raw = r#"{"title":"t","steps":[{"text":"","latex":""},{"text":"一步","latex":""}],"symbols":[{"name":"","meaning":"x"}]}"#;
        let draft = parse_derivation(raw).unwrap();
        assert_eq!(draft.steps.len(), 1);
        assert!(draft.symbols.is_empty());
    }

    #[test]
    fn fingerprint_is_stable_and_content_sensitive() {
        let a = fingerprint(b"png-bytes");
        assert_eq!(a, fingerprint(b"png-bytes"));
        assert_ne!(a, fingerprint(b"png-bytez"));
        assert_eq!(a.len(), 16);
    }

    #[test]
    fn decodes_base64_png_payloads() {
        assert_eq!(decode_base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(decode_base64("aGVs bG8=").unwrap(), b"hello");
        assert_eq!(decode_base64("YQ==").unwrap(), b"a");
        assert_eq!(decode_base64("YWJj").unwrap(), b"abc");
        assert!(decode_base64("").is_err());
        assert!(decode_base64("!!!!").is_err());
    }
}
