use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::{commands, paper, research::ResearchSource, service::AppState};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Evidence {
    pub(crate) id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) source_id: Option<String>,
    pub(crate) title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) page: Option<u32>,
    pub(crate) text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) turn_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    citations: Vec<ResearchSource>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PaperNotebook {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) question: String,
    pub(crate) sources: Vec<String>,
    pub(crate) notes: Vec<Evidence>,
    #[serde(default)]
    pub(crate) pending_papers: Vec<PendingPaper>,
    /// Card icon on the notebook landing page; auto-assigned on creation and
    /// stable afterwards. Optional so legacy payloads keep loading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) emoji: Option<String>,
    /// Last-modified wall clock (ms since epoch), maintained by the frontend
    /// on every save; drives the card date on the landing page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) updated_at: Option<i64>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PendingPaper {
    arxiv_id: String,
    title: String,
    #[serde(default)]
    error: Option<String>,
}

fn queue(
    conn: &mut Connection,
    notebook_id: String,
    title: Option<String>,
    papers: Vec<PendingPaper>,
) -> Result<PaperNotebook, String> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|err| err.to_string())?;
    let mut notebook = match read(&tx, &notebook_id)? {
        Some(notebook) => notebook,
        None => {
            let title = title
                .as_deref()
                .map(str::trim)
                .filter(|title| !title.is_empty())
                .ok_or("专题不存在，或没有填写新专题名称。")?;
            PaperNotebook {
                id: notebook_id,
                title: title.into(),
                question: String::new(),
                sources: Vec::new(),
                notes: Vec::new(),
                pending_papers: Vec::new(),
                emoji: None,
                updated_at: None,
            }
        }
    };
    for mut paper in papers {
        paper.arxiv_id = paper::arxiv_id(&paper.arxiv_id).ok_or("无效的 arXiv 编号。")?;
        if !notebook
            .pending_papers
            .iter()
            .any(|item| item.arxiv_id.eq_ignore_ascii_case(&paper.arxiv_id))
        {
            paper.error = None;
            notebook.pending_papers.push(paper);
        }
    }
    save(&tx, &notebook)?;
    tx.commit().map_err(|err| err.to_string())?;
    Ok(notebook)
}

fn finish(
    conn: &mut Connection,
    notebook_id: &str,
    arxiv_id: &str,
    result: Result<String, String>,
) -> Result<PaperNotebook, String> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|err| err.to_string())?;
    let mut notebook = read(&tx, notebook_id)?.ok_or("找不到专题文献库。")?;
    if let Some(index) = notebook
        .pending_papers
        .iter()
        .position(|item| item.arxiv_id.eq_ignore_ascii_case(arxiv_id))
    {
        match result {
            Ok(source_id) => {
                if !notebook.sources.contains(&source_id) {
                    notebook.sources.push(source_id);
                }
                notebook.pending_papers.remove(index);
            }
            Err(error) => notebook.pending_papers[index].error = Some(error),
        }
        save(&tx, &notebook)?;
    }
    tx.commit().map_err(|err| err.to_string())?;
    Ok(notebook)
}

#[tauri::command]
pub(crate) fn queue_notebook_papers(
    state: State<'_, AppState>,
    notebook_id: String,
    title: Option<String>,
    papers: Vec<PendingPaper>,
) -> Result<PaperNotebook, String> {
    queue(state.open_store()?.conn_mut(), notebook_id, title, papers)
}

#[tauri::command]
pub(crate) async fn import_notebook_paper(
    app: AppHandle,
    state: State<'_, AppState>,
    notebook_id: String,
    arxiv_id: String,
) -> Result<PaperNotebook, String> {
    let arxiv_id = paper::arxiv_id(&arxiv_id).ok_or("无效的 arXiv 编号。")?;
    let notebook = read(state.open_store()?.conn(), &notebook_id)?.ok_or("找不到专题文献库。")?;
    if !notebook
        .pending_papers
        .iter()
        .any(|item| item.arxiv_id.eq_ignore_ascii_case(&arxiv_id))
    {
        return Ok(notebook);
    }
    let result = commands::import_arxiv_paper(&app, &state, &arxiv_id, None)
        .await
        .map(|course| course.id);
    finish(
        state.open_store()?.conn_mut(),
        &notebook_id,
        &arxiv_id,
        result,
    )
}

fn load(conn: &Connection, legacy: &[PaperNotebook]) -> Result<Vec<PaperNotebook>, String> {
    let transaction = conn
        .unchecked_transaction()
        .map_err(|err| err.to_string())?;
    for notebook in legacy {
        let payload = serde_json::to_string(notebook).map_err(|err| err.to_string())?;
        transaction
            .execute(
                "INSERT INTO paper_notebooks (id, payload) VALUES (?1, ?2)
             ON CONFLICT(id) DO NOTHING",
                params![notebook.id, payload],
            )
            .map_err(|err| err.to_string())?;
    }
    let notebooks = {
        let mut statement = transaction
            .prepare("SELECT payload FROM paper_notebooks ORDER BY rowid")
            .map_err(|err| err.to_string())?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|err| err.to_string())?;
        rows.map(|row| {
            let payload = row.map_err(|err| err.to_string())?;
            serde_json::from_str(&payload).map_err(|err| err.to_string())
        })
        .collect::<Result<_, _>>()?
    };
    transaction.commit().map_err(|err| err.to_string())?;
    Ok(notebooks)
}

fn save(conn: &Connection, notebook: &PaperNotebook) -> Result<(), String> {
    let payload = serde_json::to_string(notebook).map_err(|err| err.to_string())?;
    conn.execute(
        "INSERT INTO paper_notebooks (id, payload) VALUES (?1, ?2)
         ON CONFLICT(id) DO UPDATE SET payload = excluded.payload",
        params![notebook.id, payload],
    )
    .map_err(|err| err.to_string())?;
    Ok(())
}

fn read(conn: &Connection, id: &str) -> Result<Option<PaperNotebook>, String> {
    let payload: Option<String> = conn
        .query_row(
            "SELECT payload FROM paper_notebooks WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| err.to_string())?;
    payload
        .map(|json| serde_json::from_str(&json).map_err(|err| err.to_string()))
        .transpose()
}

pub(crate) fn relevant_notes(
    conn: &Connection,
    notebook_id: &str,
    question: &str,
    source_ids: &[String],
) -> Result<Vec<serde_json::Value>, String> {
    let Some(notebook) = read(conn, notebook_id)? else {
        return Ok(Vec::new());
    };
    let terms: std::collections::HashSet<_> =
        crate::retrieval::query_terms(&question.to_ascii_lowercase())
            .into_iter()
            .collect();
    let mut ranked = Vec::new();
    for note in notebook.notes {
        let allowed = note.source_id.iter().all(|id| source_ids.contains(id))
            && note
                .citations
                .iter()
                .all(|citation| source_ids.contains(&citation.source_id))
            && (note.source_id.is_some() || !note.citations.is_empty());
        if !allowed {
            continue;
        }
        let text = format!("{} {}", note.title, note.text).to_ascii_lowercase();
        let indexed: std::collections::HashSet<_> =
            crate::retrieval::terms(&text).into_iter().collect();
        let score = terms.intersection(&indexed).count();
        if score > 0 {
            ranked.push((
                score,
                serde_json::json!({
                    "id": note.id, "title": note.title.chars().take(100).collect::<String>(),
                    "text": note.text.chars().take(450).collect::<String>()
                }),
            ));
        }
    }
    ranked.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    Ok(ranked.into_iter().take(3).map(|(_, note)| note).collect())
}

pub(crate) fn add_research_note(
    conn: &mut Connection,
    notebook_id: &str,
    turn_id: &str,
    title: String,
    text: String,
    citations: Vec<ResearchSource>,
) -> Result<(), String> {
    let title = title.trim();
    let text = text.trim();
    if title.is_empty() || text.is_empty() {
        return Err("请填写笔记标题和正文。".into());
    }
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|err| err.to_string())?;
    let mut notebook = read(&tx, notebook_id)?.ok_or("找不到专题文献库。")?;
    if !notebook
        .notes
        .iter()
        .any(|note| note.turn_id.as_deref() == Some(turn_id))
    {
        notebook.notes.push(Evidence {
            id: format!("research-{turn_id}"),
            source_id: None,
            title: title.into(),
            page: None,
            text: text.into(),
            turn_id: Some(turn_id.into()),
            citations,
        });
        save(&tx, &notebook)?;
    }
    tx.commit().map_err(|err| err.to_string())
}

/// Saves a reader-chat answer into a per-course notebook, creating it on first use.
pub(crate) fn add_chat_note(
    conn: &mut Connection,
    notebook_id: String,
    notebook_title: String,
    message_id: String,
    title: String,
    text: String,
) -> Result<(), String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("缺少笔记标题。".into());
    }
    if read(conn, &notebook_id)?.is_none() {
        save(
            conn,
            &PaperNotebook {
                id: notebook_id.clone(),
                title: notebook_title,
                question: String::new(),
                sources: Vec::new(),
                notes: Vec::new(),
                pending_papers: Vec::new(),
                emoji: None,
                updated_at: None,
            },
        )?;
    }
    add_research_note(
        conn,
        &notebook_id,
        &message_id,
        title.into(),
        text,
        Vec::new(),
    )
}

#[tauri::command]
pub(crate) fn save_chat_note(
    state: State<'_, AppState>,
    notebook_id: String,
    notebook_title: String,
    message_id: String,
    title: String,
    text: String,
) -> Result<(), String> {
    let mut store = state.open_store()?;
    add_chat_note(
        store.conn_mut(),
        notebook_id,
        notebook_title,
        message_id,
        title,
        text,
    )
}

#[tauri::command]
pub(crate) fn load_paper_notebooks(
    state: State<'_, AppState>,
    legacy: Vec<PaperNotebook>,
) -> Result<Vec<PaperNotebook>, String> {
    load(state.open_store()?.conn(), &legacy)
}

/// Test/store helper: reads every notebook from a raw connection.
pub(crate) fn load_notebooks(
    conn: &Connection,
    legacy: &[PaperNotebook],
) -> Result<Vec<PaperNotebook>, String> {
    load(conn, legacy)
}

#[tauri::command]
pub(crate) fn save_paper_notebook(
    state: State<'_, AppState>,
    mut notebook: PaperNotebook,
) -> Result<(), String> {
    let mut store = state.open_store()?;
    let tx = store
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|err| err.to_string())?;
    if let Some(current) = read(&tx, &notebook.id)? {
        // Only the queue commands edit import state. Keep newly attached sources
        // if a form was submitted with an older view of the queue.
        if notebook.pending_papers.iter().any(|old| {
            !current
                .pending_papers
                .iter()
                .any(|item| item.arxiv_id == old.arxiv_id)
        }) {
            for id in current.sources {
                if !notebook.sources.contains(&id) {
                    notebook.sources.push(id);
                }
            }
        }
        notebook.pending_papers = current.pending_papers;
        for note in current
            .notes
            .into_iter()
            .filter(|note| note.turn_id.is_some())
        {
            if !notebook.notes.iter().any(|other| other.id == note.id) {
                notebook.notes.push(note);
            }
        }
    }
    save(&tx, &notebook)?;
    tx.commit().map_err(|err| err.to_string())
}

/// Removes a notebook and its payload. Evidence notes contributed by the
/// research agent keep living in their conversation sessions; only the
/// notebook card and its stored copy go away. Notebook-scoped memories are
/// marked invalidated (with reason) so the memory panel keeps the history.
#[tauri::command]
pub(crate) fn delete_paper_notebook(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let mut store = state.open_store()?;
    let title: String = store
        .conn()
        .query_row(
            "SELECT title FROM paper_notebooks WHERE id = ?1",
            [&id],
            |row| row.get(0),
        )
        .unwrap_or_else(|_| id.clone());
    store
        .conn_mut()
        .execute("DELETE FROM paper_notebooks WHERE id = ?1", [&id])
        .map_err(|err| err.to_string())?;
    crate::memory::invalidate_for_notebook(&store, &id, &title)?;
    Ok(())
}

/// Card icons are shared by the notebook library and the papers-page 分组 —
/// a group IS a topic notebook, so both views draw from one pool.
pub(crate) const EMOJI_POOL: [&str; 10] = ["📡", "🛰️", "📊", "📈", "📄", "🧠", "🧮", "🛠️", "🗂️", "🔬"];

fn unique_notebook_id(conn: &Connection) -> String {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default();
    let mut candidate = format!("nb-{stamp}");
    let mut salt = 0u32;
    while read(conn, &candidate).unwrap_or(None).is_some() {
        salt += 1;
        candidate = format!("nb-{stamp}-{salt}");
    }
    candidate
}

fn assign_emoji(conn: &Connection) -> String {
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM paper_notebooks", [], |row| row.get(0))
        .unwrap_or(0);
    EMOJI_POOL[(count.max(0) as usize) % EMOJI_POOL.len()].to_string()
}

fn checked_group_title(name: &str) -> Result<String, String> {
    let title = name.trim();
    if title.is_empty() {
        return Err("分组名称不能为空".into());
    }
    if title.chars().count() > 40 {
        return Err("分组名称过长（最多 40 字）".into());
    }
    Ok(title.to_string())
}

/// Group–notebook interop: the papers-page 分组 IS a topic notebook, sharing
/// its id, so the notebook library, the papers page and the research
/// assistant all reference one entity. Creates the notebook with an emoji
/// and an empty source list; duplicate titles are rejected case-insensitively.
pub(crate) fn create_group_notebook(
    conn: &mut Connection,
    name: &str,
) -> Result<PaperNotebook, String> {
    let title = checked_group_title(name)?;
    if load(conn, &[])?
        .iter()
        .any(|notebook| notebook.title.to_lowercase() == title.to_lowercase())
    {
        return Err(format!("分组「{title}」已存在"));
    }
    let notebook = PaperNotebook {
        id: unique_notebook_id(conn),
        title,
        question: String::new(),
        sources: Vec::new(),
        notes: Vec::new(),
        pending_papers: Vec::new(),
        emoji: Some(assign_emoji(conn)),
        updated_at: None,
    };
    save(conn, &notebook)?;
    Ok(notebook)
}

pub(crate) fn rename_group_notebook(conn: &mut Connection, id: &str, name: &str) -> Result<(), String> {
    let title = checked_group_title(name)?;
    let mut notebook = read(conn, id)?.ok_or("分组不存在")?;
    if load(conn, &[])?
        .iter()
        .any(|other| other.id != notebook.id && other.title.to_lowercase() == title.to_lowercase())
    {
        return Err(format!("分组「{title}」已存在"));
    }
    notebook.title = title;
    notebook.updated_at = Some(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0));
    save(conn, &notebook)
}

pub(crate) fn delete_group_notebook(conn: &mut Connection, id: &str) -> Result<(), String> {
    if read(conn, id)?.is_none() {
        return Err("分组不存在".into());
    }
    conn.execute("DELETE FROM paper_notebooks WHERE id = ?1", [id])
        .map_err(|err| err.to_string())?;
    Ok(())
}

/// Adds or removes a paper from a group notebook's source list.
pub(crate) fn set_group_source(
    conn: &mut Connection,
    id: &str,
    paper_id: &str,
    member: bool,
) -> Result<(), String> {
    let mut notebook = read(conn, id)?.ok_or("分组不存在")?;
    let mut sources: Vec<String> = notebook.sources.iter().filter(|s| *s != paper_id).cloned().collect();
    if member {
        sources.push(paper_id.to_string());
    }
    notebook.sources = sources;
    notebook.updated_at = Some(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0));
    save(conn, &notebook)
}

/// The papers-page group list, derived from the notebooks — never persisted.
pub(crate) fn derive_paper_groups(conn: &Connection) -> Result<Vec<crate::courses::PaperGroup>, String> {
    Ok(load(conn, &[])?
        .into_iter()
        .map(|notebook| crate::courses::PaperGroup {
            id: notebook.id,
            name: notebook.title,
            paper_ids: notebook.sources,
            emoji: notebook.emoji,
        })
        .collect())
}

/// One-shot migration of pre-unification groups stored in `library.json`.
/// A legacy group whose title matches an existing notebook (case-insensitive)
/// is skipped, so reruns are no-ops. Returns the number of notebooks created.
pub(crate) fn migrate_library_groups(
    conn: &mut Connection,
    legacy: &[crate::courses::PaperGroup],
) -> Result<usize, String> {
    let mut created = 0;
    for group in legacy {
        let title = checked_group_title(&group.name)?;
        if load(conn, &[])?
            .iter()
            .any(|notebook| notebook.title.to_lowercase() == title.to_lowercase())
        {
            continue;
        }
        let notebook = PaperNotebook {
            id: if read(conn, &group.id)?.is_none() {
                group.id.clone()
            } else {
                unique_notebook_id(conn)
            },
            title,
            question: String::new(),
            sources: group.paper_ids.clone(),
            notes: Vec::new(),
            pending_papers: Vec::new(),
            emoji: Some(assign_emoji(conn)),
            updated_at: None,
        };
        save(conn, &notebook)?;
        created += 1;
    }
    Ok(created)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::SessionStore;

    #[test]
    fn legacy_payloads_load_and_new_fields_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(dir.path().join("study.db")).unwrap();
        // A payload written before emoji/updatedAt existed must still load.
        let legacy = r#"{"id":"old","title":"旧专题","question":"","sources":[],"notes":[],"pendingPapers":[]}"#;
        store
            .conn_mut()
            .execute("INSERT INTO paper_notebooks (id, payload) VALUES ('old', ?1)", [legacy])
            .unwrap();
        let loaded = load(store.conn(), &[]).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].emoji, None);
        assert_eq!(loaded[0].updated_at, None);

        // New fields survive a save/read roundtrip.
        let mut fresh = PaperNotebook {
            id: "new".into(),
            title: "新专题".into(),
            question: String::new(),
            sources: Vec::new(),
            notes: Vec::new(),
            pending_papers: Vec::new(),
            emoji: Some("📡".into()),
            updated_at: Some(1_700_000_000_000),
        };
        save(store.conn_mut(), &fresh).unwrap();
        fresh.updated_at = Some(1_700_000_100_000);
        save(store.conn_mut(), &fresh).unwrap();
        let read_back = read(store.conn(), "new").unwrap().unwrap();
        assert_eq!(read_back.emoji.as_deref(), Some("📡"));
        assert_eq!(read_back.updated_at, Some(1_700_000_100_000));
    }

    #[test]
    fn delete_paper_notebook_removes_the_payload_row() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(dir.path().join("study.db")).unwrap();
        let fresh = PaperNotebook {
            id: "gone".into(),
            title: "待删".into(),
            question: String::new(),
            sources: Vec::new(),
            notes: Vec::new(),
            pending_papers: Vec::new(),
            emoji: None,
            updated_at: None,
        };
        save(store.conn_mut(), &fresh).unwrap();
        store
            .conn_mut()
            .execute("DELETE FROM paper_notebooks WHERE id = 'gone'", [])
            .unwrap();
        assert!(read(store.conn(), "gone").unwrap().is_none());
    }

    #[test]
    fn add_chat_note_creates_notebook_dedupes_and_appends() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(dir.path().join("study.db")).unwrap();
        add_chat_note(
            store.conn_mut(),
            "chat-c1".into(),
            "论文导读 · 论文X".into(),
            "s1-0".into(),
            "这篇论文讲了什么？".into(),
            "回答正文".into(),
        )
        .unwrap();
        // Re-saving the same message must not duplicate the note.
        add_chat_note(
            store.conn_mut(),
            "chat-c1".into(),
            "论文导读 · 论文X".into(),
            "s1-0".into(),
            "重复保存".into(),
            "回答正文".into(),
        )
        .unwrap();
        add_chat_note(
            store.conn_mut(),
            "chat-c1".into(),
            "论文导读 · 论文X".into(),
            "s1-2".into(),
            "第二个问题".into(),
            "回答二".into(),
        )
        .unwrap();
        let notebooks = load(store.conn(), &[]).unwrap();
        assert_eq!(notebooks.len(), 1);
        let notebook = &notebooks[0];
        assert_eq!(notebook.title, "论文导读 · 论文X");
        assert_eq!(notebook.notes.len(), 2);
        assert_eq!(notebook.notes[0].id, "research-s1-0");
        assert_eq!(notebook.notes[0].text, "回答正文");
    }

    #[test]
    fn note_lookup_requires_relevance_and_selected_sources() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::open(dir.path().join("study.db")).unwrap();
        let notebook = serde_json::from_str(
            r#"{"id":"n","title":"topic","question":"","sources":["a","b"],"notes":[
            {"id":"match","title":"MIMO","text":"MIMO baseline","sourceId":"a"},
            {"id":"outside","title":"MIMO","text":"MIMO result","sourceId":"b"},
            {"id":"other","title":"coding","text":"polar decoding","sourceId":"a"}
        ]}"#,
        )
        .unwrap();
        save(store.conn(), &notebook).unwrap();
        let hits = relevant_notes(store.conn(), "n", "mimo", &["a".into()]).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0]["id"], "match");
    }

    #[test]
    fn queues_versions_idempotently_and_resumes_a_failed_import_after_reopening() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("study.db");
        let mut store = SessionStore::open(&path).unwrap();
        let papers = || {
            vec![PendingPaper {
                arxiv_id: "https://arxiv.org/abs/2202.03269v2".into(),
                title: "Radio Map Estimation".into(),
                error: None,
            }]
        };
        queue(
            store.conn_mut(),
            "n".into(),
            Some("无线电地图".into()),
            papers(),
        )
        .unwrap();
        let topic = queue(store.conn_mut(), "n".into(), None, papers()).unwrap();
        assert_eq!(topic.pending_papers.len(), 1);
        finish(
            store.conn_mut(),
            "n",
            "2202.03269v2",
            Err("网络失败".into()),
        )
        .unwrap();
        drop(store);
        let mut store = SessionStore::open(&path).unwrap();
        let topic = read(store.conn(), "n").unwrap().unwrap();
        assert_eq!(topic.pending_papers[0].error.as_deref(), Some("网络失败"));
        finish(
            store.conn_mut(),
            "n",
            "2202.03269v2",
            Ok("local-paper".into()),
        )
        .unwrap();
        queue(store.conn_mut(), "n".into(), None, papers()).unwrap();
        let topic = finish(
            store.conn_mut(),
            "n",
            "2202.03269v2",
            Ok("local-paper".into()),
        )
        .unwrap();
        assert_eq!(topic.sources, ["local-paper"]);
        assert!(topic.pending_papers.is_empty());
    }

    #[test]
    fn research_notes_keep_their_pdf_and_spec_citations_on_duplicate_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("study.db");
        let mut store = SessionStore::open(&path).unwrap();
        let notebook = serde_json::from_str(
            r#"{"id":"n","title":"专题","question":"","sources":[],"notes":[]}"#,
        )
        .unwrap();
        save(store.conn(), &notebook).unwrap();
        let citations = vec![
            ResearchSource {
                label: "S1".into(),
                source_id: "paper".into(),
                title: "论文".into(),
                page: Some(3),
                section: None,
                excerpt: "原文".into(),
            },
            ResearchSource {
                label: "S2".into(),
                source_id: "spec".into(),
                title: "协议".into(),
                page: None,
                section: Some("5.2".into()),
                excerpt: "条款".into(),
            },
        ];
        add_research_note(
            store.conn_mut(),
            "n",
            "turn",
            "标题".into(),
            "正文".into(),
            citations,
        )
        .unwrap();
        add_research_note(
            store.conn_mut(),
            "n",
            "turn",
            "重复标题".into(),
            "重复正文".into(),
            vec![],
        )
        .unwrap();
        drop(store);
        let store = SessionStore::open(&path).unwrap();
        let notebook = read(store.conn(), "n").unwrap().unwrap();
        assert_eq!(notebook.notes.len(), 1);
        assert_eq!(notebook.notes[0].text, "正文");
        assert_eq!(notebook.notes[0].citations[0].page, Some(3));
        assert_eq!(
            notebook.notes[0].citations[1].section.as_deref(),
            Some("5.2")
        );
    }

    #[test]
    fn imports_legacy_once_and_preserves_updated_notes_on_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("study.db");
        let store = SessionStore::open(&path).unwrap();
        let old = r#"{"id":"n","title":"专题","question":"","sources":["p"],"notes":[{"id":"e","sourceId":"p","title":"论文","page":4,"text":"原文"}]}"#;
        let mut notebook = load(store.conn(), &[serde_json::from_str(old).unwrap()])
            .unwrap()
            .pop()
            .unwrap();
        notebook.notes[0].text = "更新后的证据".into();
        save(store.conn(), &notebook).unwrap();
        drop(store);
        let store = SessionStore::open(&path).unwrap();
        let notebooks = load(store.conn(), &[serde_json::from_str(old).unwrap()]).unwrap();
        assert_eq!(notebooks.len(), 1);
        assert_eq!(notebooks[0].notes[0].page, Some(4));
        assert_eq!(notebooks[0].notes[0].text, "更新后的证据");
    }
}

#[cfg(test)]
mod group_interop_tests {
    use super::*;
    use crate::courses::PaperGroup;
    use crate::store::SessionStore;

    #[test]
    fn create_group_notebook_rejects_duplicate_and_assigns_emoji() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(dir.path().join("study.db")).unwrap();
        let first = create_group_notebook(store.conn_mut(), "AI-RAN").unwrap();
        assert_eq!(first.title, "AI-RAN");
        assert!(EMOJI_POOL.contains(&first.emoji.as_deref().unwrap()));
        assert!(first.sources.is_empty());
        // Duplicate (case-insensitive) names are rejected.
        assert!(create_group_notebook(store.conn_mut(), "ai-ran").is_err());
        assert!(create_group_notebook(store.conn_mut(), "  ").is_err());
    }

    #[test]
    fn group_notebook_rename_delete_and_source_toggle_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(dir.path().join("study.db")).unwrap();
        let notebook = create_group_notebook(store.conn_mut(), "波束").unwrap();
        set_group_source(store.conn_mut(), &notebook.id, "p1", true).unwrap();
        set_group_source(store.conn_mut(), &notebook.id, "p2", true).unwrap();
        set_group_source(store.conn_mut(), &notebook.id, "p1", true).unwrap();
        let mut read_back = read(store.conn(), &notebook.id).unwrap().unwrap();
        read_back.sources.sort();
        assert_eq!(read_back.sources, vec!["p1".to_string(), "p2".to_string()]);
        set_group_source(store.conn_mut(), &notebook.id, "p1", false).unwrap();
        let read_back = read(store.conn(), &notebook.id).unwrap().unwrap();
        assert_eq!(read_back.sources, vec!["p2".to_string()]);
        rename_group_notebook(store.conn_mut(), &notebook.id, "波束空间").unwrap();
        assert_eq!(read(store.conn(), &notebook.id).unwrap().unwrap().title, "波束空间");
        delete_group_notebook(store.conn_mut(), &notebook.id).unwrap();
        assert!(read(store.conn(), &notebook.id).unwrap().is_none());
    }

    #[test]
    fn derived_paper_groups_mirror_notebooks() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(dir.path().join("study.db")).unwrap();
        let notebook = create_group_notebook(store.conn_mut(), "无线电地图").unwrap();
        set_group_source(store.conn_mut(), &notebook.id, "p1", true).unwrap();
        let groups = derive_paper_groups(store.conn()).unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].id, notebook.id);
        assert_eq!(groups[0].name, "无线电地图");
        assert_eq!(groups[0].paper_ids, vec!["p1".to_string()]);
        assert_eq!(groups[0].emoji, notebook.emoji);
    }

    #[test]
    fn legacy_library_groups_migrate_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(dir.path().join("study.db")).unwrap();
        let legacy = vec![PaperGroup {
            id: "g1".into(),
            name: "波束空间论文".into(),
            paper_ids: vec!["p1".into(), "p2".into()],
            emoji: None,
        }];
        let migrated = migrate_library_groups(store.conn_mut(), &legacy).unwrap();
        assert_eq!(migrated, 1);
        let notebooks = load(store.conn(), &[]).unwrap();
        assert_eq!(notebooks.len(), 1);
        assert_eq!(notebooks[0].title, "波束空间论文");
        assert_eq!(notebooks[0].sources, vec!["p1".to_string(), "p2".to_string()]);
        assert!(notebooks[0].emoji.is_some());
        // A notebook with the same title suppresses re-migration; rerun is a no-op.
        let again = migrate_library_groups(store.conn_mut(), &legacy).unwrap();
        assert_eq!(again, 0);
        assert_eq!(load(store.conn(), &[]).unwrap().len(), 1);
    }
}
