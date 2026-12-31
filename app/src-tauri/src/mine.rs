//! 通过论文学英语：整篇识别经典难句（mine），批量精读（复用
//! `annotation::CloseReading`）与状态管理。只做协议层（prompt / JSON 解析 /
//! 收敛规则 / 存储读写），LLM 网络调用留在 `service`。

use serde::{Deserialize, Serialize};

fn e(err: impl std::fmt::Display) -> String {
    err.to_string()
}

/// One mined candidate sentence, stored in `mined_sentences`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MinedSentence {
    pub id: String,
    pub course_id: String,
    pub page: i64,
    pub sentence: String,
    #[serde(default)]
    pub context: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub stars: i64,
    /// `mined | reading | done | dismissed`.
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub card_id: Option<String>,
    pub created_at: i64,
}

/// What the model returns per candidate (no id / status yet).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MinedDraft {
    #[serde(default)]
    pub(crate) page: i64,
    #[serde(default)]
    pub(crate) sentence: String,
    #[serde(default)]
    pub(crate) reason: String,
    #[serde(default)]
    pub(crate) stars: i64,
}

pub const MINE_SYSTEM: &str = "你是学术英语教练。用户会给出论文正文的一段文本（附起始页码）。\
请从中挑选「经典难句」：值得整句精读、能帮助读者既读懂论文又学会论文写法的句子。\
挑选标准：1) 结构典型——含两层以上从句嵌套、分词短语链、插入语等论文常见结构；\
2) 句型可复用——能提炼出 X/Y/Z 骨架，换领域还能写；3) 专业术语 1-4 个；\
4) 长度 25-70 词。不要挑公式行、引用堆砌、列表句。\
只输出一个 JSON 对象，不要加代码块或任何其他文字：\
{\"sentences\":[{\"page\":3,\"sentence\":\"原句英文\",\"reason\":\"一句话说明为什么经典\",\"stars\":2}]}。\
stars 是难度：3=三层以上嵌套或多重非谓语，2=两层结构，1=单层修饰。\
每段文本最多挑 4 句；没有合格句子就返回空数组。";

pub fn mine_prompt(text: &str, page_hint: i64) -> String {
    format!("这段文本从第 {page_hint} 页开始：\n\n{}", text.trim())
}

/// Lenient parse: take the outermost JSON object, keep candidates whose
/// sentence is non-empty; clamp stars to 1..=3; drop page < 1.
pub fn parse_mine_output(raw: &str, page_hint: i64) -> Result<Vec<MinedDraft>, String> {
    let start = raw.find('{').ok_or("回答里没有 JSON 对象")?;
    let end = raw.rfind('}').ok_or("回答里的 JSON 不完整")?;
    if end <= start {
        return Err("回答里的 JSON 不完整".to_string());
    }
    #[derive(Deserialize)]
    struct Wrapper {
        #[serde(default)]
        sentences: Vec<MinedDraft>,
    }
    let parsed: Wrapper = serde_json::from_str(&raw[start..=end])
        .map_err(|err| format!("难句识别 JSON 解析失败：{err}"))?;
    Ok(parsed
        .sentences
        .into_iter()
        .map(|mut d| {
            d.sentence = d.sentence.trim().to_string();
            d.reason = d.reason.trim().to_string();
            d.stars = d.stars.clamp(1, 3);
            if d.page < 1 {
                d.page = page_hint;
            }
            d
        })
        .filter(|d| !d.sentence.is_empty())
        .collect())
}

/// Normalizes a sentence for dedupe comparison: lowercase, collapse
/// whitespace, keep the first 60 chars.
pub fn sentence_key(sentence: &str) -> String {
    let lowered = sentence.trim().to_lowercase();
    let collapsed = lowered.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut end = 0;
    for (i, _) in collapsed.char_indices().take(60) {
        end = i;
    }
    if let Some((i, c)) = collapsed.char_indices().nth(60) {
        let _ = (i, c);
    }
    collapsed.chars().take(60).collect()
}

/// Dedupe across chunks (by `sentence_key`) and cap to `max`, preferring
/// higher stars then earlier entries (chunks are fed in document order, so
/// earlier ≈ sections earlier in the paper).
pub fn dedupe_and_cap(mut drafts: Vec<MinedDraft>, max: usize) -> Vec<MinedDraft> {
    let mut seen = std::collections::HashSet::new();
    drafts.retain(|d| seen.insert(sentence_key(&d.sentence)));
    if drafts.len() > max {
        // Stable sort by stars desc keeps document order inside equal stars.
        drafts.sort_by(|a, b| b.stars.cmp(&a.stars));
        drafts.truncate(max);
        // Restore document order for display.
        drafts.sort_by(|a, b| a.page.cmp(&b.page).then(b.stars.cmp(&a.stars)));
    }
    drafts
}

// ---------------------------------------------------------------------------
// Store reads/writes
// ---------------------------------------------------------------------------

impl crate::store::SessionStore {
    /// Inserts mined sentences (id `mine-{ts}-{n}`), skipping sentences whose
    /// normalized key already exists for this course.
    pub fn insert_mined_sentences(
        &mut self,
        course_id: &str,
        drafts: &[MinedDraft],
        now: i64,
    ) -> Result<Vec<MinedSentence>, String> {
        let existing: Vec<String> = {
            let mut stmt = self
                .conn()
                .prepare("SELECT sentence FROM mined_sentences WHERE course_id = ?1")
                .map_err(e)?;
            let rows = stmt
                .query_map([course_id], |r| r.get::<_, String>(0))
                .map_err(e)?;
            rows.filter_map(|r| r.ok()).collect()
        };
        let mut keys = std::collections::HashSet::new();
        for s in &existing {
            keys.insert(sentence_key(s));
        }
        let mut inserted = Vec::new();
        for (n, d) in drafts.iter().enumerate() {
            let key = sentence_key(&d.sentence);
            if !keys.insert(key) {
                continue;
            }
            let id = format!("mine-{now}-{n}");
            self.conn_mut()
                .execute(
                    "INSERT INTO mined_sentences (id, course_id, page, sentence, context, reason, stars, status, card_id, created_at)
                     VALUES (?1, ?2, ?3, ?4, '', ?5, ?6, 'mined', NULL, ?7)",
                    rusqlite::params![id, course_id, d.page, d.sentence, d.reason, d.stars, now],
                )
                .map_err(e)?;
            inserted.push(MinedSentence {
                id,
                course_id: course_id.to_string(),
                page: d.page,
                sentence: d.sentence.clone(),
                context: String::new(),
                reason: d.reason.clone(),
                stars: d.stars,
                status: "mined".into(),
                card_id: None,
                created_at: now,
            });
        }
        Ok(inserted)
    }

    pub fn list_mined_sentences(&self, course_id: &str) -> Result<Vec<MinedSentence>, String> {
        let conn = self.conn();
        let mut stmt = conn
            .prepare(
                "SELECT id, course_id, page, sentence, context, reason, stars, status, card_id, created_at
                 FROM mined_sentences WHERE course_id = ?1
                 ORDER BY stars DESC, page ASC, created_at ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([course_id], |r| {
                Ok(MinedSentence {
                    id: r.get(0)?,
                    course_id: r.get(1)?,
                    page: r.get(2)?,
                    sentence: r.get(3)?,
                    context: r.get(4)?,
                    reason: r.get(5)?,
                    stars: r.get(6)?,
                    status: r.get(7)?,
                    card_id: r.get(8)?,
                    created_at: r.get(9)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn mined_sentence(&self, id: &str) -> Result<MinedSentence, String> {
        self.conn()
            .query_row(
            "SELECT id, course_id, page, sentence, context, reason, stars, status, card_id, created_at
             FROM mined_sentences WHERE id = ?1",
            [id],
            |r| {
                Ok(MinedSentence {
                    id: r.get(0)?,
                    course_id: r.get(1)?,
                    page: r.get(2)?,
                    sentence: r.get(3)?,
                    context: r.get(4)?,
                    reason: r.get(5)?,
                    stars: r.get(6)?,
                    status: r.get(7)?,
                    card_id: r.get(8)?,
                    created_at: r.get(9)?,
                })
            },
        )
        .map_err(|e| e.to_string())
    }

    pub fn set_mined_status(&mut self, id: &str, status: &str) -> Result<(), String> {
        self.conn_mut()
            .execute(
                "UPDATE mined_sentences SET status = ?2 WHERE id = ?1",
            rusqlite::params![id, status],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn set_mined_card(&mut self, id: &str, card_id: &str) -> Result<(), String> {
        self.conn_mut()
            .execute(
                "UPDATE mined_sentences SET card_id = ?2, status = 'done' WHERE id = ?1",
            rusqlite::params![id, card_id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Sentences in this course already mined (any status) — used by the
    /// service layer to skip re-mining and by idempotence tests.
    pub fn mined_sentences_exist(&self, course_id: &str) -> Result<bool, String> {
        let n: i64 = self
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM mined_sentences WHERE course_id = ?1",
                [course_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        Ok(n > 0)
    }
}

// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, crate::store::SessionStore) {
        let dir = tempfile::tempdir().expect("tempdir");
        let s = crate::store::SessionStore::open(dir.path().join("study.db")).expect("open");
        (dir, s)
    }

    fn draft(sentence: &str, stars: i64, page: i64) -> MinedDraft {
        MinedDraft {
            page,
            sentence: sentence.into(),
            reason: "典型结构".into(),
            stars,
        }
    }

    #[test]
    fn parse_keeps_sentences_and_clamps_stars() {
        let raw = "前置说明\n{\"sentences\":[{\"page\":3,\"sentence\":\" We propose X, which works. \",\"reason\":\"主从句\",\"stars\":9},{\"page\":0,\"sentence\":\"Short frame.\",\"stars\":0},{\"sentence\":\"\"}]}";
        let out = parse_mine_output(raw, 7).expect("parse");
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].sentence, "We propose X, which works.");
        assert_eq!(out[0].stars, 3);
        // Page 0 (missing/invalid) falls back to the chunk's page hint.
        assert_eq!(out[1].page, 7);
        assert_eq!(out[1].stars, 1);
    }

    #[test]
    fn parse_rejects_non_json() {
        assert!(parse_mine_output("抱歉，我没有找到。", 1).is_err());
        assert!(parse_mine_output("{\"sentences\":", 1).is_err());
    }

    #[test]
    fn dedupe_removes_same_prefix_and_caps_by_stars() {
        let drafts = vec![
            draft("A".repeat(80).as_str(), 1, 2),
            draft("B".repeat(80).as_str(), 3, 5),
            draft("C".repeat(80).as_str(), 2, 9),
            draft(format!("{} extra", "A".repeat(80)).as_str(), 3, 11),
            draft("D".repeat(80).as_str(), 2, 13),
        ];
        let out = dedupe_and_cap(drafts, 3);
        assert_eq!(out.len(), 3);
        // A-dup removed; capped to B(3), then two stars-2 in page order (C, D).
        assert_eq!(out[0].sentence.chars().next(), Some('B'));
        assert_eq!(out[1].page, 9);
        assert_eq!(out[2].page, 13);
    }

    #[test]
    fn sentence_key_is_case_and_whitespace_insensitive() {
        assert_eq!(sentence_key("We  PROPOSE x"), sentence_key("we propose X"));
        let long = "word ".repeat(30);
        assert_eq!(sentence_key(&long).chars().count(), 60);
    }

    #[test]
    fn insert_skips_duplicates_and_lists_sorted() {
        let (_dir, mut s) = store();
        let first = s
            .insert_mined_sentences("c1", &[draft("Alpha beta gamma delta", 2, 3)], 1000)
            .expect("insert");
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].status, "mined");
        assert_eq!(first[0].id, "mine-1000-0");
        // Same sentence again → skipped.
        let second = s
            .insert_mined_sentences("c1", &[draft("alpha BETA gamma delta", 3, 4)], 2000)
            .expect("insert");
        assert!(second.is_empty());
        // Different course → inserted.
        let third = s
            .insert_mined_sentences("c2", &[draft("Alpha beta gamma delta", 1, 1)], 3000)
            .expect("insert");
        assert_eq!(third.len(), 1);
        let list = s.list_mined_sentences("c1").expect("list");
        assert_eq!(list.len(), 1);
        assert!(s.mined_sentences_exist("c1").unwrap());
        assert!(!s.mined_sentences_exist("c9").unwrap());
    }

    #[test]
    fn status_and_card_updates() {
        let (_dir, mut s) = store();
        let inserted = s
            .insert_mined_sentences("c1", &[draft("One two three four", 2, 1)], 1000)
            .expect("insert");
        let id = &inserted[0].id;
        s.set_mined_status(id, "dismissed").unwrap();
        assert_eq!(s.mined_sentence(id).unwrap().status, "dismissed");
        s.set_mined_card(id, "hl-1").unwrap();
        let row = s.mined_sentence(id).unwrap();
        assert_eq!(row.status, "done");
        assert_eq!(row.card_id.as_deref(), Some("hl-1"));
    }

    #[test]
    fn mine_prompt_carries_page_hint() {
        let p = mine_prompt("Some text.", 12);
        assert!(p.contains("第 12 页"));
        assert!(p.contains("Some text."));
    }
}
