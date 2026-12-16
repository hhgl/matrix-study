//! 划词标注：把一段被选中的文字变成「译文 + 解释」，用于 PDF 右侧页边批注。
//!
//! 只做协议层（prompt / JSON 解析 / 数据结构），网络与缓存留在 `service`。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One annotation shown in the margin next to the selection.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TextAnnotation {
    #[serde(default)]
    pub translation: String,
    #[serde(default)]
    pub explanation: String,
}

pub const MAX_CHARS: usize = 2000;

pub const ANNOTATE_SYSTEM: &str = "你是学术阅读助手。用户会给出一段论文或教材中的原文，\
请同时给出中文译文和一个简短解释。译文要求：准确、通畅，术语首次出现时在括号里保留英文原词，\
公式与符号原样保留。解释要求：用 2-3 句话说清这段话在文中的意思、作用或上下文（必要时点出\
关键概念），不要复述译文，不要评价。只输出一个 JSON 对象，形如 \
{\"translation\":\"…\",\"explanation\":\"…\"}，不要加代码块或任何其他文字。";

pub fn annotate_prompt(text: &str) -> String {
    format!("请标注下面这段原文：\n\n{text}")
}

// ---------------------------------------------------------------------------
// 精读 (close reading): 难句拆解 + 论文写法
// ---------------------------------------------------------------------------

/// A sentence taken apart for a reader who also wants to learn how to write
/// like the paper: what the sentence says, why it is hard, and how its
/// construction can be reused.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CloseReading {
    /// From the main clause outward, one step per item.
    #[serde(default)]
    pub structure: Vec<String>,
    /// Words or terms that made the sentence hard.
    #[serde(default)]
    pub words: Vec<HardWord>,
    #[serde(default)]
    pub translation: String,
    #[serde(default)]
    pub writing: WritingNotes,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HardWord {
    #[serde(default)]
    pub w: String,
    /// Part of speech, abbreviated ("v.", "n.", "phr.").
    #[serde(default)]
    pub pos: String,
    /// Meaning in this sentence, in Chinese.
    #[serde(default)]
    pub meaning: String,
    /// IPA, in slashes (`/hɛdʒ/`); a phrase gets its joined pronunciation.
    /// Empty on cards filed before phonetics existed, or when the model gave none.
    #[serde(default)]
    pub phonetic: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WritingNotes {
    /// What the sentence does rhetorically (先结论后展开, 用从句把条件嵌进主句 …).
    #[serde(default)]
    pub technique: String,
    /// The reusable skeleton, with the variable parts as X / Y.
    #[serde(default)]
    pub pattern: String,
    /// A new sentence in the paper's own domain built on the pattern.
    #[serde(default)]
    pub rewrite: String,
    /// One line of advice on when to use it.
    #[serde(default)]
    pub tip: String,
}

pub const CLOSE_READING_SYSTEM: &str = "你是学术英语精读教练。用户会给出论文里的一个难句（可能附带前后文），\
请帮读者既读懂这句话，也学会这种写法。只输出一个 JSON 对象，不要加代码块或任何其他文字：\
{\"structure\":[\"主干：…\",\"…\"],\"words\":[{\"w\":\"…\",\"pos\":\"v.\",\"meaning\":\"…\",\"phonetic\":\"/…/\"}],\
\"translation\":\"…\",\"writing\":{\"technique\":\"…\",\"pattern\":\"…\",\"rewrite\":\"…\",\"tip\":\"…\"}}。\
structure 是语法拆解：从主句主干开始一层层往外剥，每条一行，标出每个从句或短语的类型（定语从句、状语从句、宾语从句、分词短语、介词短语等）以及它修饰谁；\
words 收句中的专业术语（按这篇论文的语境解释含义，pos 填 \"term\"）和真正难懂或容易误读的词（最多 6 条），不收常见词，每个都给 phonetic：美式 IPA 音标，用 / / 包住，多词术语给整个短语的连读音标；translation 准确通畅，术语首次出现括注英文；writing 说明这句话的写作手法和可复用句型，\
pattern 用 X/Y/Z 代替可变部分，rewrite 用同一句型、论文所属领域的内容另写一句完整的英文，tip 一句话说什么时候用。\
全部用中文解释，引用原文保留英文。";

/// `context` is the text right before and after the sentence on the page.
pub fn close_reading_prompt(sentence: &str, context: Option<&str>) -> String {
    let mut prompt = String::from("请精读下面这个句子：\n\n");
    prompt.push_str(sentence.trim());
    if let Some(context) = context.map(str::trim).filter(|c| !c.is_empty()) {
        prompt.push_str("\n\n它所在的上下文（前一句 / 后一句）：\n\n");
        prompt.push_str(context);
    }
    prompt
}

/// Lenient parse, same rules as `parse_annotation`: take the outermost JSON
/// object even when the model wrapped it in prose or fences.
pub fn parse_close_reading(raw: &str) -> Result<CloseReading, String> {
    let start = raw.find('{').ok_or_else(|| "回答里没有 JSON 对象".to_string())?;
    let end = raw.rfind('}').ok_or_else(|| "回答里的 JSON 不完整".to_string())?;
    if end <= start {
        return Err("回答里的 JSON 不完整".to_string());
    }
    let mut parsed: CloseReading =
        serde_json::from_str(&raw[start..=end]).map_err(|err| format!("精读 JSON 解析失败：{err}"))?;
    parsed.structure = parsed
        .structure
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    parsed.words.retain(|w| !w.w.trim().is_empty());
    for w in &mut parsed.words {
        w.phonetic = normalize_phonetic(&w.phonetic);
    }
    parsed.translation = parsed.translation.trim().to_string();
    parsed.writing.technique = parsed.writing.technique.trim().to_string();
    parsed.writing.pattern = parsed.writing.pattern.trim().to_string();
    parsed.writing.rewrite = parsed.writing.rewrite.trim().to_string();
    parsed.writing.tip = parsed.writing.tip.trim().to_string();
    if parsed.structure.is_empty() || parsed.translation.is_empty() {
        return Err("精读内容为空".to_string());
    }
    Ok(parsed)
}

/// The one way a phonetic is written: `/…/`. Models sometimes give `[…]`,
/// a bare `ˈhɛdʒ`, or a placeholder (`-`, `无`, `N/A`), which is no phonetic.
pub fn normalize_phonetic(raw: &str) -> String {
    let raw = raw.trim();
    let inner = raw
        .strip_prefix('/')
        .and_then(|s| s.strip_suffix('/'))
        .or_else(|| raw.strip_prefix('[').and_then(|s| s.strip_suffix(']')))
        .unwrap_or(raw)
        .trim();
    let lower = inner.to_ascii_lowercase();
    // `-` and `无` are placeholders, not phonetics: a real one has letters and no Chinese.
    let cjk = |c: char| matches!(c, '\u{3000}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}');
    if inner.is_empty()
        || !inner.chars().any(char::is_alphabetic)
        || inner.chars().any(cjk)
        || matches!(lower.as_str(), "n/a" | "none" | "null")
    {
        return String::new();
    }
    format!("/{inner}/")
}

/// The key a word is looked up under: case and whitespace differences do not
/// make a different word.
pub fn word_key(word: &str) -> String {
    word.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// The words of a reading that have no phonetic yet, each once, in order.
pub fn missing_phonetics(reading: &CloseReading) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    reading
        .words
        .iter()
        .filter(|w| w.phonetic.is_empty() && !w.w.trim().is_empty())
        .filter(|w| {
            let key = word_key(&w.w);
            if seen.contains(&key) {
                false
            } else {
                seen.push(key);
                true
            }
        })
        .map(|w| w.w.trim().to_string())
        .collect()
}

/// Writes the phonetics of `table` into the words that have none. A phonetic
/// already on a word is never replaced.
pub fn apply_phonetics(reading: &mut CloseReading, table: &BTreeMap<String, String>) {
    for w in &mut reading.words {
        if !w.phonetic.is_empty() {
            continue;
        }
        if let Some(phonetic) = table.get(&word_key(&w.w)) {
            w.phonetic = phonetic.clone();
        }
    }
}

// ---------------------------------------------------------------------------
// 音标 (phonetics): a separate ask, for words that came back without one
// ---------------------------------------------------------------------------

/// The most words one phonetics ask carries.
pub const PHONETICS_CHUNK: usize = 40;

pub const PHONETICS_SYSTEM: &str = "你是英语发音词典。用户会给出一个英文词或术语的列表，请给出每一个的美式 IPA 音标。\
只输出一个 JSON 数组，不要加代码块或任何其他文字：[{\"w\":\"…\",\"phonetic\":\"/…\"}]。\
phonetic 用 / / 包住；多词术语给整个短语的连读音标；w 原样照抄用户给出的写法，顺序不变，一个都不漏。";

pub fn phonetics_prompt(words: &[String]) -> String {
    let mut prompt = String::from("请给出下面这些词的音标：\n");
    for word in words {
        prompt.push_str(word.trim());
        prompt.push('\n');
    }
    prompt
}

#[derive(Deserialize)]
struct PhoneticItem {
    #[serde(default)]
    w: String,
    #[serde(default)]
    phonetic: String,
}

/// Word (lowercased key) → phonetic. A placeholder or a word the model left
/// out is simply absent; the caller keeps going without it.
pub fn parse_phonetics(raw: &str) -> Result<BTreeMap<String, String>, String> {
    let start = raw.find('[').ok_or_else(|| "回答里没有 JSON 数组".to_string())?;
    let end = raw.rfind(']').ok_or_else(|| "回答里的 JSON 不完整".to_string())?;
    if end <= start {
        return Err("回答里的 JSON 不完整".to_string());
    }
    let items: Vec<PhoneticItem> =
        serde_json::from_str(&raw[start..=end]).map_err(|err| format!("音标 JSON 解析失败：{err}"))?;
    let mut out = BTreeMap::new();
    for item in items {
        let word = word_key(&item.w);
        let phonetic = normalize_phonetic(&item.phonetic);
        if word.is_empty() || phonetic.is_empty() {
            continue;
        }
        out.entry(word).or_insert(phonetic);
    }
    Ok(out)
}

/// Lenient parse: models sometimes wrap the JSON in prose or code fences.
pub fn parse_annotation(raw: &str) -> Result<TextAnnotation, String> {
    let start = raw.find('{').ok_or_else(|| "回答里没有 JSON 对象".to_string())?;
    let end = raw.rfind('}').ok_or_else(|| "回答里的 JSON 不完整".to_string())?;
    if end <= start {
        return Err("回答里的 JSON 不完整".to_string());
    }
    let slice = &raw[start..=end];
    let mut parsed: TextAnnotation =
        serde_json::from_str(slice).map_err(|err| format!("标注 JSON 解析失败：{err}"))?;
    parsed.translation = parsed.translation.trim().to_string();
    parsed.explanation = parsed.explanation.trim().to_string();
    if parsed.translation.is_empty() && parsed.explanation.is_empty() {
        return Err("标注内容为空".to_string());
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- 精读 (close reading) ----

    #[test]
    fn close_reading_prompt_carries_the_sentence_and_its_context() {
        let prompt = close_reading_prompt("We propose X, in which Y.", Some("Intro sentence. Closing sentence."));
        assert!(prompt.contains("We propose X, in which Y."), "{prompt}");
        assert!(prompt.contains("Intro sentence."), "{prompt}");
        assert!(prompt.contains("Closing sentence."), "{prompt}");
        assert!(CLOSE_READING_SYSTEM.contains("另写一句"), "the system prompt asks for a rewrite: {CLOSE_READING_SYSTEM}");
    }

    #[test]
    fn close_reading_prompt_covers_grammar_and_terminology() {
        assert!(CLOSE_READING_SYSTEM.contains("术语"), "the system prompt asks for terms: {CLOSE_READING_SYSTEM}");
        assert!(CLOSE_READING_SYSTEM.contains("\"term\""), "terms are tagged so the panel can tell them from hard words: {CLOSE_READING_SYSTEM}");
        assert!(CLOSE_READING_SYSTEM.contains("从句"), "the system prompt asks for clause types: {CLOSE_READING_SYSTEM}");
    }

    #[test]
    fn close_reading_asks_for_the_pronunciation_of_every_word() {
        assert!(CLOSE_READING_SYSTEM.contains("音标"), "the system prompt asks for phonetics: {CLOSE_READING_SYSTEM}");
        assert!(CLOSE_READING_SYSTEM.contains("\"phonetic\""), "the JSON shape carries a phonetic field: {CLOSE_READING_SYSTEM}");
    }

    #[test]
    fn parses_the_phonetic_of_a_word_and_tolerates_its_absence() {
        let got = parse_close_reading(
            r#"{"structure":["主干：X"],"translation":"X。",
                "words":[{"w":"hedge","pos":"v.","meaning":"规避","phonetic":"/hɛdʒ/"},
                         {"w":"coup","pos":"n.","meaning":"政变","phonetic":"[kuː]"},
                         {"w":"byte","pos":"n.","meaning":"字节","phonetic":"-"}]}"#,
        )
        .unwrap();
        assert_eq!(got.words[0].phonetic, "/hɛdʒ/");
        assert_eq!(got.words[1].phonetic, "/kuː/", "brackets are written as slashes");
        assert_eq!(got.words[2].phonetic, "", "a placeholder is not a phonetic");
        // A card filed before phonetics existed still loads.
        let old = parse_close_reading(
            r#"{"structure":["主干：X"],"translation":"X。","words":[{"w":"hedge","pos":"v.","meaning":"规避"}]}"#,
        )
        .unwrap();
        assert_eq!(old.words[0].phonetic, "");
    }

    #[test]
    fn phonetics_are_filled_only_where_missing() {
        let mut reading = parse_close_reading(
            r#"{"structure":["主干：X"],"translation":"X。",
                "words":[{"w":"hedge","pos":"v.","meaning":"规避"},
                         {"w":"coup","pos":"n.","meaning":"政变","phonetic":"/kuː/"},
                         {"w":"Hedge","pos":"n.","meaning":"树篱"}]}"#,
        )
        .unwrap();
        // Case does not make a different word: one question covers both.
        assert_eq!(missing_phonetics(&reading), vec!["hedge"]);
        let table = parse_phonetics(
            "```json\n[{\"w\":\"hedge\",\"phonetic\":\"ˈhɛdʒ\"},{\"w\":\"other\",\"phonetic\":\"/x/\"}]\n```",
        )
        .unwrap();
        assert_eq!(table.get("hedge").unwrap(), "/ˈhɛdʒ/", "a bare phonetic gets its slashes");
        apply_phonetics(&mut reading, &table);
        assert_eq!(reading.words[0].phonetic, "/ˈhɛdʒ/");
        assert_eq!(reading.words[2].phonetic, "/ˈhɛdʒ/");
        assert_eq!(reading.words[1].phonetic, "/kuː/", "a phonetic already there is never replaced");
        assert!(missing_phonetics(&reading).is_empty());
    }

    #[test]
    fn phonetics_reply_must_be_json_and_placeholders_are_dropped() {
        let prompt = phonetics_prompt(&["hedge".to_string(), "coup d'état".to_string()]);
        assert!(prompt.contains("\nhedge\n"), "{prompt}");
        assert!(prompt.contains("\ncoup d'état\n"), "{prompt}");
        assert!(parse_phonetics("抱歉").is_err());
        let table = parse_phonetics(
            r#"[{"w":"hedge","phonetic":"-"},{"w":"coup","phonetic":"无"},{"w":"byte","phonetic":"/baɪt/"}]"#,
        )
        .unwrap();
        assert_eq!(table.len(), 1, "only real phonetics are kept");
        assert_eq!(table.get("byte").unwrap(), "/baɪt/");
    }

    #[test]
    fn close_reading_prompt_omits_the_context_section_when_there_is_none() {
        let prompt = close_reading_prompt("Only the sentence.", None);
        assert!(!prompt.contains("上下文"), "{prompt}");
    }

    #[test]
    fn parses_a_close_reading_reply() {
        let got = parse_close_reading(
            r#"{"structure":["主干：We propose [X]","in which 从句修饰 X"],
                "words":[{"w":"hedge","pos":"v.","meaning":"规避"}],
                "translation":"我们提出 X，其中 Y。",
                "writing":{"technique":"先结论后展开","pattern":"We propose X, in which Y","rewrite":"We propose a light encoder, in which …","tip":"写方法段先说提出什么"}}"#,
        )
        .unwrap();
        assert_eq!(got.structure, vec!["主干：We propose [X]", "in which 从句修饰 X"]);
        assert_eq!(got.words[0].w, "hedge");
        assert_eq!(got.words[0].pos, "v.");
        assert!(got.translation.starts_with("我们提出"));
        assert_eq!(got.writing.pattern, "We propose X, in which Y");
        assert!(got.writing.rewrite.starts_with("We propose a light encoder"));
        assert!(got.writing.tip.contains("方法段"));
    }

    #[test]
    fn close_reading_tolerates_fences_and_missing_optional_parts() {
        let raw = "```json\n{\"structure\":[\"主干：Y is Z\"],\"translation\":\"Y 是 Z。\",\"writing\":{\"pattern\":\"Y is Z\"}}\n```";
        let got = parse_close_reading(raw).unwrap();
        assert!(got.words.is_empty(), "words may be absent");
        assert_eq!(got.writing.technique, "");
        assert_eq!(got.writing.rewrite, "");
    }

    #[test]
    fn close_reading_rejects_a_reply_without_structure_or_translation() {
        assert!(parse_close_reading(r#"{"structure":[],"translation":"","writing":{"pattern":"x"}}"#).is_err());
        assert!(parse_close_reading("抱歉").is_err());
    }

    #[test]
    fn parses_a_plain_json_reply() {
        let got = parse_annotation(
            r#"{"translation":"滑动窗口注意力","explanation":"一种降低 KV 缓存占用的注意力变体。"}"#,
        )
        .unwrap();
        assert_eq!(got.translation, "滑动窗口注意力");
        assert!(got.explanation.contains("KV"));
    }

    #[test]
    fn tolerates_code_fences_and_prose() {
        let raw = "好的：\n```json\n{\"translation\":\"矩阵\",\"explanation\":\"线性映射的表示。\"}\n```";
        let got = parse_annotation(raw).unwrap();
        assert_eq!(got.translation, "矩阵");
    }

    #[test]
    fn rejects_a_reply_without_json() {
        assert!(parse_annotation("抱歉，我无法完成。").is_err());
    }

    #[test]
    fn rejects_an_empty_annotation() {
        assert!(parse_annotation(r#"{"translation":"","explanation":""}"#).is_err());
    }

    #[test]
    fn prompt_carries_the_passage() {
        assert!(annotate_prompt("self-attention").contains("self-attention"));
    }
}
