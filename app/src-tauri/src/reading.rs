//! 英语学习知识库：精读卡片的正式存储与导出。
//!
//! `annotations.close_reading` 是按内容指纹做的缓存，没有来源、可以丢；这里是读者
//! 真正积累下来的东西：哪篇论文、哪一页、哪句话、怎么拆的、怎么仿写。一张卡就是
//! 一句。句型和词汇不单独建表——它们是从卡片里现算出来的视图，来源永远只有卡片。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// 上下文（前后各一句）的上限，防止把整页塞进来。
pub const MAX_CONTEXT_CHARS: usize = 4000;
/// 文件名上限：Obsidian 和 macOS 都宽松，但太长的名字没法看。
const MAX_NAME_CHARS: usize = 80;
const MAX_PAPER_CHARS: usize = 60;
/// 导出文件夹名（用户选的目录下）。
pub const VAULT_DIR: &str = "英语句库";
/// 每个导出文件头部都带这一行；清理旧导出时只删带标记的文件。
const MARKER: &str = "matrixstudy_readings: true";

/// 一张精读卡片：论文里的一个句子 + 它的精读 + 来源。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingCard {
    pub id: i64,
    pub course_id: String,
    pub pdf_page: i64,
    #[serde(default)]
    pub section: Option<String>,
    pub sentence: String,
    #[serde(default)]
    pub context: String,
    /// `reading.writing.pattern`，单独存一列便于按句型归组。
    #[serde(default)]
    pub pattern: String,
    pub reading: crate::annotation::CloseReading,
    #[serde(default)]
    pub model: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// 入库请求：精读刚完成时前端知道的那点来源信息。
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingSource {
    pub course_id: String,
    pub pdf_page: i64,
    #[serde(default)]
    pub section: Option<String>,
    #[serde(default)]
    pub context: String,
}

/// 校验后的入库内容（来源 + 精读 + 模型）。
#[derive(Debug, Clone)]
pub struct NewReading {
    pub source: ReadingSource,
    pub sentence: String,
    pub reading: crate::annotation::CloseReading,
    pub model: String,
}

pub fn validate(source: &ReadingSource, sentence: &str, reading: &crate::annotation::CloseReading) -> Result<(), String> {
    if source.course_id.trim().is_empty() {
        return Err("精读卡片缺少论文".into());
    }
    if source.pdf_page < 1 {
        return Err("页码从 1 开始".into());
    }
    let chars = sentence.trim().chars().count();
    if chars < 2 {
        return Err("句子太短".into());
    }
    if chars > crate::annotation::MAX_CHARS {
        return Err("句子太长，请只选一句".into());
    }
    if reading.translation.trim().is_empty() && reading.structure.is_empty() && reading.words.is_empty() {
        return Err("精读内容为空".into());
    }
    if source.context.chars().count() > MAX_CONTEXT_CHARS {
        return Err("上下文太长".into());
    }
    Ok(())
}

/// 折叠空白：同一句话在 PDF 文本层里可能带换行，入库时归一，去重才靠得住。
pub fn normalize_space(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 句型归组的 key：大小写与空白差异不算不同句型。
pub fn pattern_key(pattern: &str) -> String {
    normalize_space(pattern).to_lowercase()
}

/// 词汇归组的 key。
pub fn word_key(word: &str) -> String {
    normalize_space(word).to_lowercase()
}

/// 全文检索的正文：原句、译文、术语释义、句型、手法都搜得到。
pub fn search_body(sentence: &str, reading: &crate::annotation::CloseReading) -> String {
    let mut parts = vec![sentence.to_string(), reading.translation.clone()];
    for w in &reading.words {
        parts.push(format!("{} {}", w.w, w.meaning));
    }
    parts.push(reading.writing.pattern.clone());
    parts.push(reading.writing.technique.clone());
    parts.push(reading.writing.tip.clone());
    crate::retrieval::index_text(&parts.join("\n"))
}

pub fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// ── Obsidian 导出 ──────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportReport {
    /// 实际写入的文件夹。
    pub dir: String,
    pub files: usize,
    pub sentences: usize,
    pub patterns: usize,
    pub words: usize,
}

/// 文件名里不能出现的字符换成全角，剩下的问题字符直接去掉；限长。
pub fn safe_name(name: &str) -> String {
    let mut out = String::new();
    for c in normalize_space(name).chars() {
        let c = match c {
            '/' => '／',
            '\\' => '＼',
            ':' => '：',
            '*' => '＊',
            '?' => '？',
            '"' => '＂',
            '<' => '＜',
            '>' => '＞',
            '|' => '｜',
            '#' => '＃',
            '[' => '【',
            ']' => '】',
            '^' => '＾',
            '`' => '＇',
            '\u{0}'..='\u{1f}' => ' ',
            _ => c,
        };
        out.push(c);
        if out.chars().count() >= MAX_NAME_CHARS {
            break;
        }
    }
    let trimmed = out.trim().trim_matches('.').to_string();
    if trimmed.is_empty() {
        "未命名".to_string()
    } else {
        trimmed
    }
}

fn short_safe(name: &str, max: usize) -> String {
    let full = safe_name(name);
    if full.chars().count() <= max {
        return full;
    }
    let cut: String = full.chars().take(max).collect();
    format!("{}…", cut.trim_end())
}

/// wikilink 里不能有 `|` 和方括号。
fn link_label(text: &str) -> String {
    normalize_space(text)
        .replace('[', "［")
        .replace(']', "］")
        .replace('|', "｜")
}

fn link(path: &str, label: &str) -> String {
    format!("[[{}|{}]]", path, link_label(label))
}

fn yaml_str(text: &str) -> String {
    format!("\"{}\"", normalize_space(text).replace('\\', "\\\\").replace('"', "\\\""))
}

#[derive(Default)]
struct Names {
    used: std::collections::HashMap<String, usize>,
}

impl Names {
    /// 同一文件夹里重名时追加序号。
    fn unique(&mut self, name: &str) -> String {
        let n = self.used.entry(name.to_string()).or_insert(0);
        *n += 1;
        if *n == 1 {
            name.to_string()
        } else {
            format!("{name} ({})", *n)
        }
    }
}

struct PatternGroup<'a> {
    pattern: String,
    cards: Vec<&'a ReadingCard>,
}

struct WordGroup<'a> {
    word: String,
    /// The first phonetic any card gave the word (empty when none did).
    phonetic: String,
    pos: String,
    meanings: Vec<String>,
    cards: Vec<&'a ReadingCard>,
}

fn group_patterns<'a>(cards: &[&'a ReadingCard]) -> Vec<PatternGroup<'a>> {
    let mut groups: BTreeMap<String, PatternGroup<'a>> = BTreeMap::new();
    for card in cards {
        let pattern = normalize_space(&card.reading.writing.pattern);
        if pattern.is_empty() {
            continue;
        }
        let key = pattern_key(&pattern);
        let group = groups.entry(key).or_insert_with(|| PatternGroup { pattern: pattern.clone(), cards: Vec::new() });
        group.cards.push(card);
    }
    let mut out: Vec<PatternGroup<'a>> = groups.into_values().collect();
    out.sort_by(|a, b| b.cards.len().cmp(&a.cards.len()).then_with(|| a.pattern.to_lowercase().cmp(&b.pattern.to_lowercase())));
    out
}

fn group_words<'a>(cards: &[&'a ReadingCard]) -> Vec<WordGroup<'a>> {
    let mut groups: BTreeMap<String, WordGroup<'a>> = BTreeMap::new();
    for card in cards {
        for w in &card.reading.words {
            let word = normalize_space(&w.w);
            if word.is_empty() {
                continue;
            }
            let key = word_key(&word);
            let meaning = normalize_space(&w.meaning);
            let group = groups.entry(key).or_insert_with(|| WordGroup {
                word: word.clone(),
                phonetic: String::new(),
                pos: w.pos.clone(),
                meanings: Vec::new(),
                cards: Vec::new(),
            });
            if group.phonetic.is_empty() && !w.phonetic.is_empty() {
                group.phonetic = w.phonetic.clone();
            }
            if !meaning.is_empty() && !group.meanings.contains(&meaning) {
                group.meanings.push(meaning);
            }
            group.cards.push(card);
        }
    }
    let mut out: Vec<WordGroup<'a>> = groups.into_values().collect();
    out.sort_by(|a, b| b.cards.len().cmp(&a.cards.len()).then_with(|| a.word.to_lowercase().cmp(&b.word.to_lowercase())));
    out
}

/// 删除上一次导出的文件：只删带标记的 `.md`，用户自己放进去的笔记不动。
fn clean_previous(vault: &Path) -> Result<(), String> {
    if !vault.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(vault).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            clean_previous(&path)?;
            if std::fs::read_dir(&path).map_err(|e| e.to_string())?.next().is_none() {
                std::fs::remove_dir(&path).map_err(|e| e.to_string())?;
            }
        } else if path.extension().is_some_and(|x| x == "md") && is_ours(&path) {
            std::fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn is_ours(path: &Path) -> bool {
    match std::fs::read_to_string(path) {
        Ok(text) => text.starts_with(&format!("---\n{MARKER}\n")),
        Err(_) => false,
    }
}

fn write(path: &Path, body: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, body).map_err(|e| e.to_string())
}

/// 导出成 Obsidian 文件夹：一句型一文件、一词一文件、一句一文件，外加一份目录。
/// 每个 `[[链接]]` 都指向本次写出的文件。`title_of` 把课程 id 换成论文标题。
pub fn export_obsidian(
    root: &Path,
    cards: &[ReadingCard],
    title_of: &dyn Fn(&str) -> String,
) -> Result<ExportReport, String> {
    let vault = root.join(VAULT_DIR);
    if !root.is_dir() {
        return Err("导出文件夹不存在".into());
    }
    std::fs::create_dir_all(&vault).map_err(|e| e.to_string())?;
    clean_previous(&vault)?;

    let mut refs: Vec<&ReadingCard> = cards.iter().collect();
    refs.sort_by(|a, b| a.course_id.cmp(&b.course_id).then(a.pdf_page.cmp(&b.pdf_page)).then(a.sentence.cmp(&b.sentence)));

    // 句子：一篇论文一个文件夹，文件名 = 页码 + 开头几个词。
    let mut note_paths: BTreeMap<i64, String> = BTreeMap::new();
    let mut paper_names: BTreeMap<String, String> = BTreeMap::new();
    let mut paper_notes: BTreeMap<String, Vec<(i64, String)>> = BTreeMap::new();
    let mut used_per_paper: BTreeMap<String, Names> = BTreeMap::new();
    for card in &refs {
        let folder = paper_names
            .entry(card.course_id.clone())
            .or_insert_with(|| short_safe(&title_of(&card.course_id), MAX_PAPER_CHARS))
            .clone();
        let head: String = card.sentence.split_whitespace().take(6).collect::<Vec<_>>().join(" ");
        let stem = short_safe(&format!("p{} {head}", card.pdf_page), MAX_NAME_CHARS);
        let names = used_per_paper.entry(card.course_id.clone()).or_default();
        let note = format!("句子/{folder}/{}", names.unique(&stem));
        note_paths.insert(card.id, note.clone());
        paper_notes.entry(card.course_id.clone()).or_default().push((card.id, note));
    }

    let patterns = group_patterns(&refs);
    let words = group_words(&refs);
    let pattern_file: BTreeMap<String, String> = {
        let mut names = Names::default();
        patterns
            .iter()
            .map(|g| (pattern_key(&g.pattern), format!("句型/{}", names.unique(&safe_name(&g.pattern)))))
            .collect()
    };
    let word_file: BTreeMap<String, String> = {
        let mut names = Names::default();
        words
            .iter()
            .map(|g| (word_key(&g.word), format!("词汇/{}", names.unique(&safe_name(&g.word)))))
            .collect()
    };

    let mut files = 0usize;

    // 句型
    for group in &patterns {
        let path = pattern_file[&pattern_key(&group.pattern)].clone();
        let mut techniques: Vec<String> = Vec::new();
        let mut tips: Vec<String> = Vec::new();
        let mut rewrites: Vec<String> = Vec::new();
        for card in &group.cards {
            let w = &card.reading.writing;
            for (list, text) in [(&mut techniques, &w.technique), (&mut tips, &w.tip), (&mut rewrites, &w.rewrite)] {
                let text = normalize_space(text);
                if !text.is_empty() && !list.contains(&text) {
                    list.push(text);
                }
            }
        }
        let mut body = format!(
            "---\n{MARKER}\ntype: 句型\npattern: {}\nexamples: {}\n---\n# {}\n\n",
            yaml_str(&group.pattern),
            group.cards.len(),
            link_label(&group.pattern)
        );
        if !techniques.is_empty() {
            body.push_str(&format!("**手法**：{}\n\n", techniques.join("；")));
        }
        if !tips.is_empty() {
            body.push_str(&format!("**何时用**：{}\n\n", tips.join("；")));
        }
        if !rewrites.is_empty() {
            body.push_str("**仿写**：\n");
            for r in &rewrites {
                body.push_str(&format!("- {r}\n"));
            }
            body.push('\n');
        }
        body.push_str("## 例句\n");
        for card in &group.cards {
            body.push_str(&format!(
                "- {} — 《{}》第 {} 页  \n  {}\n",
                link(&note_paths[&card.id], &card.sentence),
                link_label(&title_of(&card.course_id)),
                card.pdf_page,
                normalize_space(&card.reading.translation)
            ));
        }
        write(&vault.join(format!("{path}.md")), &body)?;
        files += 1;
    }

    // 词汇
    for group in &words {
        let path = &word_file[&word_key(&group.word)];
        let phonetic_line = if group.phonetic.is_empty() {
            String::new()
        } else {
            format!("phonetic: {}\n", yaml_str(&group.phonetic))
        };
        let heading = if group.phonetic.is_empty() {
            link_label(&group.word)
        } else {
            format!("{} {}", link_label(&group.word), group.phonetic)
        };
        let mut body = format!(
            "---\n{MARKER}\ntype: 词汇\nword: {}\n{phonetic_line}pos: {}\nexamples: {}\n---\n# {heading}\n\n",
            yaml_str(&group.word),
            yaml_str(&group.pos),
            group.cards.len(),
        );
        if !group.meanings.is_empty() {
            body.push_str("**释义**：\n");
            for m in &group.meanings {
                body.push_str(&format!("- {m}\n"));
            }
            body.push('\n');
        }
        body.push_str("## 例句\n");
        for card in &group.cards {
            body.push_str(&format!(
                "- {} — 《{}》第 {} 页\n",
                link(&note_paths[&card.id], &card.sentence),
                link_label(&title_of(&card.course_id)),
                card.pdf_page
            ));
        }
        write(&vault.join(format!("{path}.md")), &body)?;
        files += 1;
    }

    // 句子
    for card in &refs {
        let r = &card.reading;
        let mut body = format!(
            "---\n{MARKER}\ntype: 句子\npaper: {}\npage: {}\npattern: {}\n---\n# {}\n\n**来源**：《{}》第 {} 页{}\n\n",
            yaml_str(&title_of(&card.course_id)),
            card.pdf_page,
            yaml_str(&r.writing.pattern),
            link_label(&card.sentence),
            link_label(&title_of(&card.course_id)),
            card.pdf_page,
            card.section.as_deref().map(|s| format!(" · {}", link_label(s))).unwrap_or_default()
        );
        if !r.structure.is_empty() {
            body.push_str("## 语法结构\n");
            for (i, step) in r.structure.iter().enumerate() {
                body.push_str(&format!("{}. {}\n", i + 1, normalize_space(step)));
            }
            body.push('\n');
        }
        if !r.words.is_empty() {
            body.push_str("## 术语与难词\n");
            for w in &r.words {
                let meaning = normalize_space(&w.meaning);
                match word_file.get(&word_key(&w.w)) {
                    Some(path) => body.push_str(&format!("- {}（{}）— {}\n", link(path, &w.w), w.pos, meaning)),
                    None => body.push_str(&format!("- **{}**（{}）— {}\n", w.w, w.pos, meaning)),
                }
            }
            body.push('\n');
        }
        if !r.translation.trim().is_empty() {
            body.push_str(&format!("## 译文\n{}\n\n", normalize_space(&r.translation)));
        }
        let w = &r.writing;
        if !w.technique.is_empty() || !w.pattern.is_empty() || !w.tip.is_empty() {
            body.push_str("## 写法学习\n");
            if !w.technique.trim().is_empty() {
                body.push_str(&format!("- 手法：{}\n", normalize_space(&w.technique)));
            }
            if !w.pattern.trim().is_empty() {
                let text = match pattern_file.get(&pattern_key(&w.pattern)) {
                    Some(path) => link(path, &w.pattern),
                    None => w.pattern.clone(),
                };
                body.push_str(&format!("- 句型：{text}\n"));
            }
            if !w.tip.trim().is_empty() {
                body.push_str(&format!("- 何时用：{}\n", normalize_space(&w.tip)));
            }
            body.push('\n');
        }
        if !card.context.trim().is_empty() {
            body.push_str(&format!("## 上下文\n> {}\n", normalize_space(&card.context)));
        }
        write(&vault.join(format!("{}.md", note_paths[&card.id])), &body)?;
        files += 1;
    }

    // 目录
    let mut index = format!(
        "---\n{MARKER}\ntype: 目录\n---\n# 英语句库\n\n{} 句 · {} 个句型 · {} 个词\n\n",
        refs.len(),
        patterns.len(),
        words.len()
    );
    index.push_str("## 句型\n");
    for group in &patterns {
        index.push_str(&format!("- {}（{}）\n", link(&pattern_file[&pattern_key(&group.pattern)], &group.pattern), group.cards.len()));
    }
    index.push_str("\n## 词汇\n");
    for group in &words {
        let phonetic = if group.phonetic.is_empty() {
            String::new()
        } else {
            format!(" {}", group.phonetic)
        };
        index.push_str(&format!(
            "- {}{phonetic}（{}）\n",
            link(&word_file[&word_key(&group.word)], &group.word),
            group.cards.len()
        ));
    }
    index.push_str("\n## 按论文\n");
    for (course_id, notes) in &paper_notes {
        index.push_str(&format!("### 《{}》（{}）\n", link_label(&title_of(course_id)), notes.len()));
        for (id, note) in notes {
            index.push_str(&format!("- {}\n", link(note, &refs.iter().find(|c| c.id == *id).map(|c| c.sentence.as_str()).unwrap_or(""))));
        }
    }
    write(&vault.join("首页.md"), &index)?;
    files += 1;

    Ok(ExportReport {
        dir: vault.to_string_lossy().to_string(),
        files,
        sentences: refs.len(),
        patterns: patterns.len(),
        words: words.len(),
    })
}

/// 测试用：把导出文件里所有 `[[目标…]]` 的目标路径收集起来。
pub fn wikilink_targets(markdown: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = markdown;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("]]") else { break };
        let inner = &after[..end];
        out.push(inner.split('|').next().unwrap_or(inner).trim().to_string());
        rest = &after[end + 2..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotation::{CloseReading, HardWord, WritingNotes};

    fn reading(pattern: &str, translation: &str, words: &[(&str, &str, &str)]) -> CloseReading {
        CloseReading {
            structure: vec!["主干：We propose X".into()],
            words: words
                .iter()
                .map(|(w, pos, meaning)| HardWord { w: w.to_string(), pos: pos.to_string(), meaning: meaning.to_string(), ..Default::default() })
                .collect(),
            translation: translation.into(),
            writing: WritingNotes { technique: "先亮主张".into(), pattern: pattern.into(), rewrite: "We propose Y.".into(), tip: "提出方法时".into() },
        }
    }

    fn card(id: i64, course: &str, page: i64, sentence: &str, r: CloseReading) -> ReadingCard {
        ReadingCard {
            id,
            course_id: course.into(),
            pdf_page: page,
            section: Some("III".into()),
            sentence: sentence.into(),
            context: "Before. After.".into(),
            pattern: r.writing.pattern.clone(),
            reading: r,
            model: "deepseek".into(),
            created_at: 1,
            updated_at: 2,
        }
    }

    fn sample_cards() -> Vec<ReadingCard> {
        vec![
            card(1, "p1", 3, "We propose a hybrid controller, in which X learns Y.",
                reading("We propose X, in which Y", "我们提出一种混合控制器", &[("hybrid", "term", "混合的"), ("controller", "n.", "控制器")])),
            card(2, "p2", 7, "We propose a new metric, in which Z dominates W.",
                reading("we propose  X, in which Y", "我们提出一种新指标", &[("metric", "n.", "指标"), ("hybrid", "term", "混合")])),
            card(3, "p1", 9, "Theorem 1 guarantees that the error decays: a / b ? c.",
                reading("X guarantees that Y", "定理 1 保证误差衰减", &[("decays", "v.", "衰减")])),
        ]
    }

    #[test]
    fn pattern_key_ignores_case_and_whitespace() {
        assert_eq!(pattern_key(" We propose  X,\nin which Y "), "we propose x, in which y");
    }

    #[test]
    fn safe_name_replaces_path_separators_and_trims() {
        let name = safe_name(" a / b : c * d ? e \" f < g > h | i # j [ k ] ");
        assert_eq!(name, "a ／ b ： c ＊ d ？ e ＂ f ＜ g ＞ h ｜ i ＃ j 【 k 】");
        assert_eq!(safe_name("   "), "未命名");
        assert_eq!(safe_name("..."), "未命名");
        assert!(safe_name(&"x".repeat(300)).chars().count() <= MAX_NAME_CHARS);
    }

    #[test]
    fn validate_rejects_broken_cards() {
        let source = ReadingSource { course_id: "p1".into(), pdf_page: 1, section: None, context: "".into() };
        let good = reading("X", "译文", &[]);
        assert!(validate(&source, "A sentence.", &good).is_ok());
        assert_eq!(validate(&source, "A sentence.", &CloseReading::default()), Err("精读内容为空".into()));
        let no_course = ReadingSource { course_id: " ".into(), ..source.clone() };
        assert_eq!(validate(&no_course, "A sentence.", &good), Err("精读卡片缺少论文".into()));
        let page_zero = ReadingSource { pdf_page: 0, ..source.clone() };
        assert_eq!(validate(&page_zero, "A sentence.", &good), Err("页码从 1 开始".into()));
        assert_eq!(validate(&source, " a ", &good), Err("句子太短".into()));
        let long = "x".repeat(crate::annotation::MAX_CHARS + 1);
        assert_eq!(validate(&source, &long, &good), Err("句子太长，请只选一句".into()));
    }

    #[test]
    fn export_writes_one_note_per_pattern_word_and_sentence_with_resolving_links() {
        let dir = tempfile::tempdir().unwrap();
        let cards = sample_cards();
        let titles = |id: &str| if id == "p1" { "Aroua 2026: Hybrid AI".to_string() } else { "Other Paper".to_string() };
        let report = export_obsidian(dir.path(), &cards, &titles).unwrap();

        assert_eq!(report.sentences, 3);
        assert_eq!(report.patterns, 2, "case/whitespace variants are one pattern");
        assert_eq!(report.words, 4);
        // 3 sentences + 2 patterns + 4 words + index
        assert_eq!(report.files, 10);
        let vault = dir.path().join(VAULT_DIR);
        assert!(vault.join("首页.md").exists());
        assert!(vault.join("句型/We propose X, in which Y.md").exists());
        assert!(vault.join("词汇/hybrid.md").exists());
        let paper_dir = vault.join("句子/Aroua 2026： Hybrid AI");
        assert!(paper_dir.is_dir(), "paper folder uses the full title with a sanitized colon");
        assert_eq!(walk(&paper_dir).len(), 2);
        assert!(paper_dir.join("p3 We propose a hybrid controller, in.md").exists());
        assert!(vault.join("句子/Other Paper/p7 We propose a new metric, in.md").exists());

        // Every wikilink target in every exported file is a file this run wrote.
        let mut checked = 0;
        for entry in walk(&vault) {
            let text = std::fs::read_to_string(&entry).unwrap();
            assert!(text.starts_with("---\n") && text.contains(MARKER), "{} lacks the marker", entry.display());
            for target in wikilink_targets(&text) {
                let target_path = vault.join(format!("{target}.md"));
                assert!(target_path.exists(), "{} links to missing {target}", entry.display());
                checked += 1;
            }
        }
        assert!(checked >= 12, "expected patterns, words and sentences to be cross-linked, got {checked}");

        let pattern_note = std::fs::read_to_string(vault.join("句型/We propose X, in which Y.md")).unwrap();
        assert!(pattern_note.contains("examples: 2"));
        assert!(pattern_note.contains("《Aroua 2026: Hybrid AI》第 3 页"));
        assert!(pattern_note.contains("《Other Paper》第 7 页"));
        let sentence_note = std::fs::read_to_string(vault.join("句子/Other Paper/p7 We propose a new metric, in.md")).unwrap();
        assert!(sentence_note.contains("[[词汇/hybrid|hybrid]]"));
        assert!(sentence_note.contains("[[句型/We propose X, in which Y|we propose X, in which Y]]"));
        assert!(sentence_note.contains("## 语法结构\n1. 主干：We propose X"));
        let index = std::fs::read_to_string(vault.join("首页.md")).unwrap();
        assert!(index.contains("3 句 · 2 个句型 · 4 个词"));
        assert!(index.contains("### 《Aroua 2026: Hybrid AI》（2）"));
    }

    #[test]
    fn a_word_keeps_its_phonetic_when_exported_and_the_first_one_wins() {
        let dir = tempfile::tempdir().unwrap();
        let mut first = reading("We propose X", "甲", &[("hybrid", "term", "混合的")]);
        first.words[0].phonetic = "/ˈhaɪbrɪd/".into();
        let second = reading("Y guarantees Z", "乙", &[("hybrid", "n.", "混合")]);
        let cards = vec![card(1, "p1", 3, "A hybrid.", first), card(2, "p1", 4, "A hybrid again.", second)];
        let titles = |id: &str| id.to_string();
        export_obsidian(dir.path(), &cards, &titles).unwrap();
        let vault = dir.path().join(VAULT_DIR);
        let note = std::fs::read_to_string(vault.join("词汇/hybrid.md")).unwrap();
        assert!(note.contains("phonetic: \"/ˈhaɪbrɪd/\"\n"), "{note}");
        assert!(note.contains("# hybrid /ˈhaɪbrɪd/"), "{note}");
        let index = std::fs::read_to_string(vault.join("首页.md")).unwrap();
        assert!(index.contains("/ˈhaɪbrɪd/"), "{index}");
        // A word nobody gave a phonetic stays without one (no empty field).
        let plain = std::fs::read_to_string(vault.join("词汇/decays.md")).ok();
        if let Some(plain) = plain {
            assert!(!plain.contains("phonetic: \n"), "{plain}");
        }
    }

    #[test]
    fn export_replaces_only_its_own_files() {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join(VAULT_DIR);
        let stale = vault.join("句型/old pattern.md");
        write(&stale, &format!("---\n{MARKER}\ntype: 句型\n---\n# old")).unwrap();
        let mine = vault.join("我的笔记.md");
        write(&mine, "# 我自己写的\n[[句型/old pattern]]").unwrap();

        let titles = |id: &str| id.to_string();
        export_obsidian(dir.path(), &sample_cards()[..1], &titles).unwrap();

        assert!(!stale.exists(), "a previous export's pattern note is replaced");
        assert!(mine.exists(), "a note the reader wrote by hand is untouched");
    }

    #[test]
    fn export_needs_an_existing_folder() {
        let dir = tempfile::tempdir().unwrap();
        let titles = |id: &str| id.to_string();
        let err = export_obsidian(&dir.path().join("nope"), &[], &titles).unwrap_err();
        assert_eq!(err, "导出文件夹不存在");
    }

    fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                out.extend(walk(&path));
            } else {
                out.push(path);
            }
        }
        out
    }
}
