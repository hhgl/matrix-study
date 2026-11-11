//! SQLite-backed conversation store — P1 of the minimal harness.
//!
//! Design (see docs/superpowers/specs/2026-11-11-minimal-harness-design.md):
//! - the message log is authoritative: the retriever/index never rewrites it
//! - one file (`study.db`), WAL, `PRAGMA user_version` for migrations
//! - messages are append-only; compaction later adds rows, never deletes

use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SCHEMA_VERSION: i64 = 2;

/// A conversation row (the message list lives in `messages`).
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub episode_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// One persisted message. `seq` is per-session and gap-free from 0.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredMessage {
    pub seq: i64,
    pub role: String,
    pub content: String,
    pub images_json: Option<String>,
    pub citations_json: Option<String>,
    pub created_at: i64,
}

#[derive(Debug)]
pub struct SessionStore {
    conn: Connection,
}

fn e(err: impl std::fmt::Display) -> String {
    err.to_string()
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

static ID_COUNTER: AtomicU64 = AtomicU64::new(0);

fn new_id(prefix: &str) -> String {
    let n = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{}-{n}", now_millis())
}

impl SessionStore {
    /// Opens (and on first use creates) the store. Rejects a database written
    /// by a different schema version instead of silently corrupting it.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(e)?;
        }
        let conn = Connection::open(&path).map_err(e)?;
        conn.pragma_update(None, "journal_mode", "WAL").map_err(e)?;
        conn.pragma_update(None, "foreign_keys", "ON").map_err(e)?;

        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(e)?;
        if version == 0 {
            migrate(&conn)?;
        } else if version == 1 {
            migrate_v2(&conn)?;
        } else if version != SCHEMA_VERSION {
            return Err(format!(
                "unsupported schema version {version} (expected {SCHEMA_VERSION})"
            ));
        }
        Ok(Self { conn })
    }

    /// Read-only connection access for the retrieval/index module.
    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn meta_get(&self, key: &str) -> Result<Option<String>, String> {
        self.conn
            .query_row("SELECT value FROM meta WHERE key = ?1", params![key], |row| {
                row.get(0)
            })
            .optional()
            .map_err(e)
    }

    pub fn meta_set(&self, key: &str, value: &str) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map_err(e)?;
        Ok(())
    }

    /// Exposed for the (upcoming) session-list/status UI and for tests.
    #[allow(dead_code)]
    pub fn schema_version(&self) -> Result<i64, String> {
        self.conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(e)
    }

    pub fn create_session(&mut self, title: &str) -> Result<String, String> {
        let id = new_id("s");
        let ts = next_stamp(&self.conn)?;
        self.conn
            .execute(
                "INSERT INTO sessions (id, title, episode_id, created_at, updated_at)
                 VALUES (?1, ?2, NULL, ?3, ?3)",
                params![id, title, ts],
            )
            .map_err(e)?;
        Ok(id)
    }

    /// Appends one message; `seq` is derived inside a transaction so concurrent
    /// appends cannot interleave.
    pub fn append_message(
        &mut self,
        session_id: &str,
        role: &str,
        content: &str,
        images_json: Option<&str>,
        citations_json: Option<&str>,
    ) -> Result<i64, String> {
        let ts = now_millis();
        let tx = self.conn.transaction().map_err(e)?;
        let seq: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(seq) + 1, 0) FROM messages WHERE session_id = ?1",
                params![session_id],
                |row| row.get(0),
            )
            .map_err(e)?;
        tx.execute(
            "INSERT INTO messages
               (id, session_id, seq, role, content, images_json, citations_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                new_id("m"),
                session_id,
                seq,
                role,
                content,
                images_json,
                citations_json,
                ts
            ],
        )
        .map_err(e)?;
        let stamp = next_stamp(&tx)?;
        tx.execute(
            "UPDATE sessions SET updated_at = ?2 WHERE id = ?1",
            params![session_id, stamp],
        )
        .map_err(e)?;
        tx.commit().map_err(e)?;
        Ok(seq)
    }

    pub fn load_messages(&self, session_id: &str) -> Result<Vec<StoredMessage>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT seq, role, content, images_json, citations_json, created_at
                   FROM messages WHERE session_id = ?1 ORDER BY seq ASC",
            )
            .map_err(e)?;
        let rows = stmt
            .query_map(params![session_id], |row| {
                Ok(StoredMessage {
                    seq: row.get(0)?,
                    role: row.get(1)?,
                    content: row.get(2)?,
                    images_json: row.get(3)?,
                    citations_json: row.get(4)?,
                    created_at: row.get(5)?,
                })
            })
            .map_err(e)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(e)
    }

    pub fn latest_session(&self) -> Result<Option<Session>, String> {
        self.conn
            .query_row(
                "SELECT id, title, episode_id, created_at, updated_at
                   FROM sessions ORDER BY updated_at DESC, created_at DESC LIMIT 1",
                [],
                |row| {
                    Ok(Session {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        episode_id: row.get(2)?,
                        created_at: row.get(3)?,
                        updated_at: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(e)
    }

    pub fn session(&self, session_id: &str) -> Result<Option<Session>, String> {
        self.conn
            .query_row(
                "SELECT id, title, episode_id, created_at, updated_at
                   FROM sessions WHERE id = ?1",
                params![session_id],
                |row| {
                    Ok(Session {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        episode_id: row.get(2)?,
                        created_at: row.get(3)?,
                        updated_at: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(e)
    }

    pub fn chunk_count(&self) -> Result<i64, String> {
        self.conn
            .query_row("SELECT COUNT(*) FROM chunks", [], |row| row.get(0))
            .map_err(e)
    }

    /// Exposed for the session list/status UI and for tests.
    #[allow(dead_code)]
    pub fn message_count(&self, session_id: &str) -> Result<i64, String> {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE session_id = ?1",
                params![session_id],
                |row| row.get(0),
            )
            .map_err(e)
    }
}

/// Strictly monotonic wall-clock stamp: `max(now, last used + 1)`. Two writes in
/// the same millisecond (the norm in tests and fast successive appends) must still
/// order by "most recently touched".
fn next_stamp(conn: &Connection) -> Result<i64, String> {
    let last: i64 = conn
        .query_row("SELECT COALESCE(MAX(updated_at), 0) FROM sessions", [], |row| row.get(0))
        .map_err(e)?;
    Ok(now_millis().max(last + 1))
}

/// v2: course-material search index (chunks + FTS5 over bigrams) and a tiny
/// key/value table for the index source signature.
fn migrate_v2(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        BEGIN;
        CREATE TABLE IF NOT EXISTS chunks (
          id INTEGER PRIMARY KEY,
          episode_id TEXT NOT NULL,
          t_start REAL NOT NULL,
          t_end REAL NOT NULL,
          section TEXT,
          pdf_page INTEGER,
          text TEXT NOT NULL,
          bigrams TEXT NOT NULL
        );
        CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts USING fts5(
          bigrams, content='chunks', content_rowid='id', tokenize='unicode61'
        );
        CREATE TABLE IF NOT EXISTS meta (
          key TEXT PRIMARY KEY,
          value TEXT NOT NULL
        );
        PRAGMA user_version = 2;
        COMMIT;
        "#,
    )
    .map_err(e)
}

fn migrate(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        BEGIN;
        CREATE TABLE IF NOT EXISTS sessions (
          id TEXT PRIMARY KEY,
          title TEXT NOT NULL,
          episode_id TEXT,
          created_at INTEGER NOT NULL,
          updated_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS messages (
          id TEXT PRIMARY KEY,
          session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
          seq INTEGER NOT NULL,
          role TEXT NOT NULL,
          content TEXT NOT NULL,
          images_json TEXT,
          citations_json TEXT,
          created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_messages_session ON messages(session_id, seq);
        CREATE TABLE IF NOT EXISTS compactions (
          id TEXT PRIMARY KEY,
          session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
          from_seq INTEGER NOT NULL,
          to_seq INTEGER NOT NULL,
          summary TEXT NOT NULL,
          created_at INTEGER NOT NULL,
          generation INTEGER NOT NULL
        );
        COMMIT;
        "#,
    )
    .map_err(e)?;
    migrate_v2(conn)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, SessionStore) {
        let dir = tempfile::tempdir().unwrap();
        let s = SessionStore::open(dir.path().join("study.db")).unwrap();
        (dir, s)
    }

    #[test]
    fn open_creates_schema_and_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("study.db");
        {
            let s = SessionStore::open(path.clone()).unwrap();
            assert_eq!(s.schema_version().unwrap(), SCHEMA_VERSION);
        }
        // reopening an existing database must not clobber it
        let s2 = SessionStore::open(path).unwrap();
        assert_eq!(s2.schema_version().unwrap(), SCHEMA_VERSION);
        assert_eq!(s2.message_count("nope").unwrap(), 0);
    }

    #[test]
    fn create_session_returns_id_and_is_retrievable() {
        let (_d, mut s) = store();
        let id = s.create_session("讲讲若当标准形").unwrap();
        assert!(!id.is_empty());
        let latest = s.latest_session().unwrap().expect("latest session");
        assert_eq!(latest.id, id);
        assert_eq!(latest.title, "讲讲若当标准形");
    }

    #[test]
    fn appends_messages_in_order_and_reads_back() {
        let (_d, mut s) = store();
        let id = s.create_session("s").unwrap();
        s.append_message(&id, "user", "什么是分块矩阵？", None, None).unwrap();
        s.append_message(&id, "assistant", "把矩阵分成若干小块。", None, None).unwrap();
        s.append_message(&id, "user", "再举个例子。", None, None).unwrap();

        let msgs = s.load_messages(&id).unwrap();
        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs[0].role, "user");
        assert_eq!(msgs[2].content, "再举个例子。");
        assert_eq!(msgs[0].seq, 0);
        assert_eq!(msgs[2].seq, 2);
    }

    #[test]
    fn latest_session_prefers_most_recently_touched() {
        let (_d, mut s) = store();
        let first = s.create_session("first").unwrap();
        let second = s.create_session("second").unwrap();
        assert_eq!(s.latest_session().unwrap().unwrap().id, second);
        // touching the older session makes it the latest again
        s.append_message(&first, "user", "hi", None, None).unwrap();
        assert_eq!(s.latest_session().unwrap().unwrap().id, first);
    }

    #[test]
    fn images_and_citations_roundtrip_as_json() {
        let (_d, mut s) = store();
        let id = s.create_session("s").unwrap();
        s.append_message(&id, "user", "看图", Some(r#"["img/a.png"]"#), None).unwrap();
        s.append_message(&id, "assistant", "好", None, Some(r#"[{"episodeId":"p03","videoStart":20}]"#)).unwrap();
        let msgs = s.load_messages(&id).unwrap();
        assert_eq!(msgs[0].images_json.as_deref(), Some(r#"["img/a.png"]"#));
        assert!(msgs[1].citations_json.is_some());
    }

    #[test]
    fn load_messages_for_unknown_session_is_empty_not_error() {
        let (_d, s) = store();
        assert!(s.load_messages("missing").unwrap().is_empty());
    }

    #[test]
    fn message_count_reports_what_was_written() {
        let (_d, mut s) = store();
        let id = s.create_session("s").unwrap();
        s.append_message(&id, "user", "a", None, None).unwrap();
        s.append_message(&id, "user", "b", None, None).unwrap();
        assert_eq!(s.message_count(&id).unwrap(), 2);
    }

    #[test]
    fn existing_db_with_other_schema_version_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("study.db");
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA user_version = 999;").unwrap();
        }
        let err = SessionStore::open(path).unwrap_err();
        assert!(err.contains("schema version"), "got: {err}");
    }
}
