//! Course-material retrieval: chunk the lecture transcripts, index them with
//! SQLite FTS5, and quote the best passages back to the model with citations.
//!
//! Why bigrams: FTS5's unicode61 tokenizer treats a run of Chinese characters as
//! a single token (there are no spaces), so a query for 满秩分解 would never
//! match 矩阵的满秩分解. Both the indexed text and the query are pre-split into
//! character bigrams, which gives usable Chinese recall with zero extra crates.

/// One retrievable passage.
#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    pub episode_id: String,
    pub t_start: f64,
    pub t_end: f64,
    /// Section number from index.json when the passage falls inside one.
    pub section: Option<String>,
    pub pdf_page: Option<i64>,
    pub text: String,
}

/// A search result plus the fraction of query bigrams it covers.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub chunk: Chunk,
    pub snippet: String,
    /// 0..=1: how much of the query this passage actually contains.
    pub coverage: f64,
}

/// Target chunk size: small enough to quote several, large enough to stand alone.
pub const CHUNK_MAX_CHARS: usize = 360;
pub const CHUNK_MAX_SECS: f64 = 45.0;

/// Splits one episode's transcript segments into overlapping-free chunks,
/// keeping timestamps so a citation can jump back to the exact second.
pub fn chunk_segments(episode_id: &str, segments: &[(f64, f64, String)]) -> Vec<Chunk> {
    let mut out: Vec<Chunk> = Vec::new();
    let mut buf = String::new();
    let mut chunk_start: Option<f64> = None;
    let mut chunk_end = 0.0f64;

    for (s0, s1, text) in segments {
        let piece = text.trim();
        if piece.is_empty() {
            continue;
        }
        if let Some(start) = chunk_start {
            let over_chars = buf.chars().count() + piece.chars().count() > CHUNK_MAX_CHARS;
            let over_secs = *s1 - start > CHUNK_MAX_SECS;
            if over_chars || over_secs {
                push_chunk(episode_id, &mut out, &mut buf, start, chunk_end);
                chunk_start = None;
            }
        }
        if chunk_start.is_none() {
            chunk_start = Some(*s0);
        }
        if !buf.is_empty() {
            buf.push(' ');
        }
        buf.push_str(piece);
        chunk_end = *s1;
    }
    if let Some(start) = chunk_start {
        push_chunk(episode_id, &mut out, &mut buf, start, chunk_end);
    }
    out
}

fn push_chunk(
    episode_id: &str,
    out: &mut Vec<Chunk>,
    buf: &mut String,
    t_start: f64,
    t_end: f64,
) {
    let text = buf.trim().to_string();
    buf.clear();
    if text.is_empty() {
        return;
    }
    out.push(Chunk {
        episode_id: episode_id.to_string(),
        t_start,
        t_end,
        section: None,
        pdf_page: None,
        text,
    });
}

/// Extracts FTS terms: CJK bigrams plus whitespace-separated ASCII words.
pub fn terms(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;

    let flush = |ascii: &mut String, out: &mut Vec<String>| {
        let word = ascii.trim();
        if !word.is_empty() {
            out.push(word.to_string());
        }
        ascii.clear();
    };

    let mut ascii = String::new();
    while i < chars.len() {
        let c = chars[i];
        if is_cjk(c) {
            flush(&mut ascii, &mut out);
            let mut j = i;
            while j < chars.len() && is_cjk(chars[j]) {
                j += 1;
            }
            let run = &chars[i..j];
            if run.len() == 1 {
                out.push(run[0].to_string());
            } else {
                // overlapping bigrams: 满秩分解 -> 满秩 秩分 分解
                for k in 0..run.len() - 1 {
                    out.push(format!("{}{}", run[k], run[k + 1]));
                }
            }
            i = j;
        } else if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') {
            ascii.push(c);
            i += 1;
        } else {
            flush(&mut ascii, &mut out);
            i += 1;
        }
    }
    flush(&mut ascii, &mut out);
    out
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x3000..=0x303F)
}

/// The bigram text stored in the index (terms joined by spaces).
pub fn index_text(text: &str) -> String {
    terms(text).join(" ")
}

/// Characters that make a bigram a function word rather than content. Cross-word
/// bigrams ("什么场景" -> 么场) also contain one, so this drops them too.
const FUNCTION_CHARS: &[char] = &[
    '的', '了', '是', '在', '有', '和', '与', '我', '你', '他', '这', '那', '什', '么', '怎',
    '为', '吗', '呢', '吧', '个', '就', '都', '也', '还', '很', '太', '一', '些', '把', '被',
    '着', '过', '要', '会', '能', '可', '以', '对', '从', '到', '而', '并', '或', '但', '如',
    '果', '所', '因', '此', '其', '之', '者', '得', '地', '上', '下', '中', '里',
];

/// Query terms used for search: all bigrams minus function-word ones, so a long
/// question does not match noise that merely shares 什么/我们/应用.
pub fn query_terms(text: &str) -> Vec<String> {
    terms(text)
        .into_iter()
        .filter(|t| {
            let chars: Vec<char> = t.chars().collect();
            if chars.len() != 2 {
                return true; // ascii words and single CJK chars are kept
            }
            !chars.iter().any(|c| FUNCTION_CHARS.contains(c))
        })
        .collect()
}

/// FTS5 MATCH expression: every term OR-ed, each quoted so user input can never
/// be interpreted as FTS5 syntax.
pub fn match_expr(query: &str) -> String {
    let terms = query_terms(query);
    if terms.is_empty() {
        return String::new();
    }
    terms
        .iter()
        .map(|t| format!("\"{}\"", t.replace('"', "")))
        .collect::<Vec<_>>()
        .join(" OR ")
}

/// Replaces the whole course index inside one transaction. Returns how many
/// chunks were written.
pub fn replace_index(
    conn: &rusqlite::Connection,
    courses: &[(String, Vec<Chunk>)],
) -> Result<usize, String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM chunks_fts", []).map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM chunks", []).map_err(|e| e.to_string())?;
    let mut written = 0usize;
    {
        let mut insert = tx
            .prepare(
                "INSERT INTO chunks (course_id, episode_id, t_start, t_end, section, pdf_page, text, bigrams)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )
            .map_err(|e| e.to_string())?;
        let mut insert_fts = tx
            .prepare("INSERT INTO chunks_fts (rowid, bigrams) VALUES (?1, ?2)")
            .map_err(|e| e.to_string())?;
        for (course_id, chunks) in courses {
            for chunk in chunks {
                let bigrams = index_text(&chunk.text);
                insert
                    .execute(rusqlite::params![
                        course_id,
                        chunk.episode_id,
                        chunk.t_start,
                        chunk.t_end,
                        chunk.section,
                        chunk.pdf_page,
                        chunk.text,
                        bigrams
                    ])
                    .map_err(|e| e.to_string())?;
                let rowid = tx.last_insert_rowid();
                insert_fts
                    .execute(rusqlite::params![rowid, bigrams])
                    .map_err(|e| e.to_string())?;
                written += 1;
            }
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(written)
}

/// Full-text search over the course index. Returns the best `limit` chunks with
/// a readable snippet and a coverage score (how many query bigrams it contains).
pub fn search(
    conn: &rusqlite::Connection,
    course_id: &str,
    query: &str,
    limit: usize,
) -> Result<Vec<SearchHit>, String> {
    let expr = match_expr(query);
    if expr.is_empty() {
        return Ok(Vec::new());
    }
    let terms = query_terms(query);
    let mut stmt = conn
        .prepare(
            "SELECT c.episode_id, c.t_start, c.t_end, c.section, c.pdf_page, c.text
               FROM chunks_fts f JOIN chunks c ON c.id = f.rowid
              WHERE chunks_fts MATCH ?1 AND c.course_id = ?3
              ORDER BY bm25(chunks_fts)
              LIMIT ?2",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params![expr, limit as i64, course_id], |row| {
            Ok(Chunk {
                episode_id: row.get(0)?,
                t_start: row.get(1)?,
                t_end: row.get(2)?,
                section: row.get(3)?,
                pdf_page: row.get(4)?,
                text: row.get(5)?,
            })
        })
        .map_err(|e| e.to_string())?;

    let mut hits = Vec::new();
    for row in rows {
        let chunk = row.map_err(|e| e.to_string())?;
        let matched = terms.iter().filter(|t| chunk.text.contains(t.as_str())).count();
        let coverage = coverage(&terms, &chunk.text);
        // A single shared bigram (e.g. just "工程") is noise, not a match: long
        // questions are full of those (什么/场景/应用) and bm25 happily returns
        // course intros. Require real overlap.
        let min_terms = if terms.len() <= 2 { 1 } else { 2 };
        if matched < min_terms || coverage < 0.25 {
            continue;
        }
        let snippet = snippet(&chunk.text, &terms, 90);
        hits.push(SearchHit {
            chunk,
            snippet,
            coverage,
        });
    }
    // bm25 already orders, but prefer higher coverage when scores are close.
    hits.sort_by(|a, b| {
        b.coverage
            .partial_cmp(&a.coverage)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Ok(hits)
}

fn coverage(terms: &[String], text: &str) -> f64 {
    if terms.is_empty() {
        return 0.0;
    }
    let hits = terms.iter().filter(|t| text.contains(t.as_str())).count();
    hits as f64 / terms.len() as f64
}

/// A short excerpt around the first matching term (the indexed text is bigrams,
/// so FTS5's own snippet would show bigram soup).
fn snippet(text: &str, terms: &[String], width: usize) -> String {
    let mut best: Option<usize> = None;
    for term in terms {
        if let Some(pos) = text.find(term.as_str()) {
            best = Some(best.map_or(pos, |b| b.min(pos)));
        }
    }
    let chars: Vec<char> = text.chars().collect();
    let Some(byte_pos) = best else {
        return chars.iter().take(width).collect();
    };
    let start_char = text[..byte_pos].chars().count().saturating_sub(width / 3);
    let end_char = (start_char + width).min(chars.len());
    let mut out: String = chars[start_char..end_char].iter().collect();
    if start_char > 0 {
        out.insert(0, '…');
    }
    if end_char < chars.len() {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(start: f64, end: f64, text: &str) -> (f64, f64, String) {
        (start, end, text.to_string())
    }

    #[test]
    fn terms_of_chinese_are_bigrams() {
        assert_eq!(terms("满秩分解"), vec!["满秩", "秩分", "分解"]);
        assert_eq!(terms("矩阵"), vec!["矩阵"]);
        assert_eq!(terms("秩"), vec!["秩"]);
    }

    #[test]
    fn terms_keep_ascii_words_and_mix_scripts() {
        let t = terms("Jordan 标准形");
        assert!(t.contains(&"Jordan".to_string()), "{t:?}");
        assert!(t.contains(&"标准".to_string()), "{t:?}");
        assert!(t.contains(&"准形".to_string()), "{t:?}");
    }

    #[test]
    fn index_text_is_space_joined_terms() {
        assert_eq!(index_text("满秩分解"), "满秩 秩分 分解");
    }

    #[test]
    fn match_expr_quotes_every_term_and_or_joins() {
        let e = match_expr("满秩分解");
        assert_eq!(e, "\"满秩\" OR \"秩分\" OR \"分解\"");
    }

    #[test]
    fn match_expr_treats_fts_syntax_as_data() {
        // never let a user inject operators; they are just characters
        let e = match_expr("A OR B*");
        assert!(!e.contains("OR B"), "raw operator leaked: {e}");
        assert!(e.contains("\"A\""), "{e}");
    }

    #[test]
    fn chunking_respects_the_size_budget() {
        let segs: Vec<_> = (0..10)
            .map(|i| seg(i as f64 * 10.0, i as f64 * 10.0 + 10.0, &"矩".repeat(100)))
            .collect();
        let chunks = chunk_segments("p03", &segs);
        assert!(chunks.len() > 1, "must split over the char budget");
        assert!(chunks.iter().all(|c| c.text.chars().count() <= CHUNK_MAX_CHARS + 120));
        assert_eq!(chunks[0].episode_id, "p03");
        assert_eq!(chunks[0].t_start, 0.0);
    }

    #[test]
    fn chunking_keeps_timestamps_ascending_and_contiguous() {
        let segs: Vec<_> = (0..6)
            .map(|i| seg(i as f64 * 10.0, i as f64 * 10.0 + 10.0, "文字文字"))
            .collect();
        let chunks = chunk_segments("p01", &segs);
        for pair in chunks.windows(2) {
            assert!(pair[0].t_end <= pair[1].t_start + 1e-9);
        }
        assert!(chunks.last().unwrap().t_end >= segs.last().unwrap().1);
    }

    #[test]
    fn chunking_splits_on_the_time_budget_even_for_tiny_segments() {
        let segs: Vec<_> = (0..20)
            .map(|i| seg(i as f64 * 10.0, i as f64 * 10.0 + 10.0, "短"))
            .collect();
        let chunks = chunk_segments("p01", &segs);
        assert!(chunks.len() > 1, "20 x 10s must not become one chunk");
        assert!(chunks.iter().all(|c| c.t_end - c.t_start <= CHUNK_MAX_SECS + 10.0));
    }

    #[test]
    fn indexes_and_retrieves_chinese_chunks() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::store::SessionStore::open(dir.path().join("t.db")).unwrap();
        let chunks = chunk_segments(
            "p03",
            &[
                (0.0, 30.0, "矩阵的满秩分解".to_string()),
                (30.0, 60.0, "若当标准形的定义".to_string()),
            ],
        );
        assert_eq!(replace_index(store.conn(), &[("c1".to_string(), chunks.clone())]).unwrap(), chunks.len());
        let hits = search(store.conn(), "c1", "满秩分解", 5).unwrap();
        assert!(!hits.is_empty(), "query should hit");
        assert!(hits[0].chunk.text.contains("满秩分解"), "{:?}", hits[0]);
        assert!(hits[0].coverage > 0.5);
        assert!(hits[0].snippet.contains("满秩"), "{}", hits[0].snippet);
    }

    #[test]
    fn query_terms_drop_function_word_bigrams() {
        assert_eq!(
            query_terms("工程应用有什么场景"),
            vec!["工程", "程应", "应用", "场景"]
        );
        assert_eq!(query_terms("什么是范数"), vec!["范数"]);
        assert_eq!(query_terms("范数"), vec!["范数"]);
        assert_eq!(query_terms("Jordan 标准形"), vec!["Jordan", "标准", "准形"]);
    }

    #[test]
    fn filters_chunks_that_share_only_one_query_bigram() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::store::SessionStore::open(dir.path().join("t.db")).unwrap();
        let chunks = chunk_segments(
            "p01",
            &[
                (0.0, 30.0, "上课首先要介绍一下我们这门课程".to_string()),
                (30.0, 60.0, "工程应用场景举例：信号处理与数值分析".to_string()),
            ],
        );
        replace_index(store.conn(), &[("c1".to_string(), chunks.clone())]).unwrap();
        // "工程应用有什么场景" carries noise bigrams; only the real passage may survive.
        let hits = search(store.conn(), "c1", "工程应用有什么场景", 5).unwrap();
        assert!(!hits.is_empty());
        assert!(
            hits.iter().all(|h| h.chunk.text.contains("工程应用")),
            "junk passages leaked: {hits:?}"
        );
    }

    #[test]
    fn returns_nothing_when_every_hit_is_noise() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::store::SessionStore::open(dir.path().join("t.db")).unwrap();
        // Only shares the generic "工程" bigram with the question; must not be quoted.
        replace_index(
            store.conn(),
            &[(
                "c1".to_string(),
                chunk_segments("p01", &[(0.0, 30.0, "工程矩阵理论的课程安排".to_string())]),
            )],
        )
        .unwrap();
        let hits = search(store.conn(), "c1", "工程应用有什么场景", 5).unwrap();
        assert!(hits.is_empty(), "noise must not be quoted: {hits:?}");
    }

    #[test]
    fn a_short_query_still_matches_one_term() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::store::SessionStore::open(dir.path().join("t.db")).unwrap();
        replace_index(
            store.conn(),
            &[(
                "c1".to_string(),
                chunk_segments("p13", &[(0.0, 30.0, "矩阵范数的相容性".to_string())]),
            )],
        )
        .unwrap();
        assert_eq!(search(store.conn(), "c1", "范数", 5).unwrap().len(), 1);
    }

    #[test]
    fn search_only_returns_chunks_of_the_requested_course() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::store::SessionStore::open(dir.path().join("t.db")).unwrap();
        replace_index(
            store.conn(),
            &[
                (
                    "matrix".to_string(),
                    chunk_segments("p01", &[(0.0, 20.0, "矩阵的满秩分解".to_string())]),
                ),
                (
                    "physics".to_string(),
                    chunk_segments("p01", &[(0.0, 20.0, "矩阵力学里的满秩分解".to_string())]),
                ),
            ],
        )
        .unwrap();
        let matrix = search(store.conn(), "matrix", "满秩分解", 5).unwrap();
        assert_eq!(matrix.len(), 1);
        assert!(matrix[0].chunk.text.contains("矩阵的满秩分解"));
        let physics = search(store.conn(), "physics", "满秩分解", 5).unwrap();
        assert_eq!(physics.len(), 1);
        assert!(physics[0].chunk.text.contains("矩阵力学"));
    }

    #[test]
    fn search_with_empty_or_symbol_only_query_returns_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::store::SessionStore::open(dir.path().join("t.db")).unwrap();
        replace_index(store.conn(), &[("c1".to_string(), chunk_segments("p03", &[(0.0, 10.0, "内容".into())]))]).unwrap();
        assert!(search(store.conn(), "c1", "", 5).unwrap().is_empty());
        assert!(search(store.conn(), "c1", "？！", 5).unwrap().is_empty());
    }

    #[test]
    fn replace_index_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::store::SessionStore::open(dir.path().join("t.db")).unwrap();
        let chunks = chunk_segments("p03", &[(0.0, 10.0, "满秩分解".into())]);
        replace_index(store.conn(), &[("c1".to_string(), chunks.clone())]).unwrap();
        replace_index(store.conn(), &[("c1".to_string(), chunks.clone())]).unwrap();
        let hits = search(store.conn(), "c1", "满秩分解", 10).unwrap();
        assert_eq!(hits.len(), 1, "no duplicate rows after rebuild");
    }

    #[test]
    fn empty_input_yields_no_chunks() {
        assert!(chunk_segments("p01", &[]).is_empty());
    }
}
