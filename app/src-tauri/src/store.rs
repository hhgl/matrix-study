//! SQLite-backed conversation store — P1 of the minimal harness.
//!
//! Design (see docs/superpowers/specs/2026-11-11-minimal-harness-design.md):
//! - the message log is authoritative: the retriever/index never rewrites it
//! - one file (`study.db`), WAL, `PRAGMA user_version` for migrations
//! - messages are append-only; compaction later adds rows, never deletes

use crate::derivation::{Derivation, DerivationStep, DerivationSymbol};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SCHEMA_VERSION: i64 = 35;

/// A conversation row (the message list lives in `messages`).
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub episode_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A past exchange that matched the current question (cross-session recall).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecallHit {
    pub session_id: String,
    pub session_title: String,
    pub role: String,
    pub content: String,
    pub created_at: i64,
    /// How many query terms this message contains.
    pub matched: usize,
}

/// One persisted compaction (a folded range of the conversation).
#[derive(Debug, Clone, PartialEq)]
pub struct Compaction {
    pub from_seq: i64,
    pub to_seq: i64,
    pub summary: String,
    pub generation: i64,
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

/// What happened since a cutoff — feeds the diary's today-recap draft.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TodayActivity {
    pub user_messages: i64,
    pub new_sessions: i64,
    pub session_titles: Vec<String>,
    pub highlights: i64,
    pub annotations: i64,
}

/// PR6 队列任务行（观测 / worker 认领）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryJobRow {
    pub id: String,
    pub source_type: String,
    pub source_id: String,
    pub turn_id: String,
    pub status: String,
    pub attempts: i64,
    pub next_attempt_at: i64,
    pub error_code: String,
    pub created_at: i64,
    pub updated_at: i64,
}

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

/// What the `annotations` cache holds for one passage: the translation and
/// explanation, plus the close reading when one was made for it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CachedAnnotation {
    pub translation: String,
    pub explanation: String,
    pub close_reading: Option<crate::annotation::CloseReading>,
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
            migrate_v3(&conn)?;
            migrate_v4(&conn)?;
            migrate_v5(&conn)?;
            migrate_v6(&conn)?;
            migrate_v7(&conn)?;
            migrate_v8(&conn)?;
            migrate_v9(&conn)?;
            migrate_v10(&conn)?;
            migrate_v11(&conn)?;
            migrate_v12(&conn)?;
        } else if version == 1 {
            migrate_v2(&conn)?;
            migrate_v3(&conn)?;
            migrate_v4(&conn)?;
            migrate_v5(&conn)?;
            migrate_v6(&conn)?;
            migrate_v7(&conn)?;
            migrate_v8(&conn)?;
            migrate_v9(&conn)?;
            migrate_v10(&conn)?;
            migrate_v11(&conn)?;
            migrate_v12(&conn)?;
        } else if version == 2 {
            migrate_v3(&conn)?;
            migrate_v4(&conn)?;
            migrate_v5(&conn)?;
            migrate_v6(&conn)?;
            migrate_v7(&conn)?;
            migrate_v8(&conn)?;
            migrate_v9(&conn)?;
            migrate_v10(&conn)?;
            migrate_v11(&conn)?;
            migrate_v12(&conn)?;
        } else if version == 3 {
            migrate_v4(&conn)?;
            migrate_v5(&conn)?;
            migrate_v6(&conn)?;
            migrate_v7(&conn)?;
            migrate_v8(&conn)?;
            migrate_v9(&conn)?;
            migrate_v10(&conn)?;
            migrate_v11(&conn)?;
            migrate_v12(&conn)?;
        } else if version == 4 {
            migrate_v5(&conn)?;
            migrate_v6(&conn)?;
            migrate_v7(&conn)?;
            migrate_v8(&conn)?;
            migrate_v9(&conn)?;
            migrate_v10(&conn)?;
            migrate_v11(&conn)?;
            migrate_v12(&conn)?;
        } else if version == 5 {
            migrate_v6(&conn)?;
            migrate_v7(&conn)?;
            migrate_v8(&conn)?;
            migrate_v9(&conn)?;
            migrate_v10(&conn)?;
            migrate_v11(&conn)?;
            migrate_v12(&conn)?;
        } else if version == 6 {
            migrate_v7(&conn)?;
            migrate_v8(&conn)?;
            migrate_v9(&conn)?;
            migrate_v10(&conn)?;
            migrate_v11(&conn)?;
            migrate_v12(&conn)?;
        } else if version == 7 {
            migrate_v8(&conn)?;
            migrate_v9(&conn)?;
            migrate_v10(&conn)?;
            migrate_v11(&conn)?;
            migrate_v12(&conn)?;
        } else if version == 8 {
            migrate_v9(&conn)?;
            migrate_v10(&conn)?;
            migrate_v11(&conn)?;
            migrate_v12(&conn)?;
        } else if version == 9 {
            migrate_v10(&conn)?;
            migrate_v11(&conn)?;
            migrate_v12(&conn)?;
        } else if version == 10 {
            migrate_v11(&conn)?;
            migrate_v12(&conn)?;
        } else if version == 11 {
            migrate_v12(&conn)?;
        } else if !(12..=SCHEMA_VERSION).contains(&version) {
            return Err(format!(
                "unsupported schema version {version} (expected {SCHEMA_VERSION})"
            ));
        }
        if version < 13 {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS paper_notebooks (
                    id TEXT PRIMARY KEY,
                    payload TEXT NOT NULL
                 );
                 PRAGMA user_version = 13;
                 COMMIT;",
            )
            .map_err(e)?;
        }
        if version < 14 {
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS research_conversations (
                    id TEXT PRIMARY KEY,
                    payload TEXT NOT NULL,
                    updated_at INTEGER NOT NULL
                 );
                 PRAGMA user_version = 14;
                 COMMIT;",
            )
            .map_err(e)?;
        }
        if version < 15 {
            // 精读：难句拆解 + 写法学习，缓存在译文旁边（旧行为 NULL）。
            // A database that already carries the column (an interrupted or
            // hand-rolled upgrade) must not keep the app from opening.
            let has_column = conn
                .query_row(
                    "SELECT COUNT(*) FROM pragma_table_info('annotations') WHERE name = 'close_reading'",
                    [],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(e)?
                > 0;
            let alter = if has_column { "" } else { "ALTER TABLE annotations ADD COLUMN close_reading TEXT;" };
            conn.execute_batch(&format!(
                "BEGIN IMMEDIATE;
                 {alter}
                 PRAGMA user_version = 15;
                 COMMIT;"
            ))
            .map_err(e)?;
        }
        if version < 16 {
            // 精读随高亮保存（旧行为 NULL）
            let has_column = conn
                .query_row(
                    "SELECT COUNT(*) FROM pragma_table_info('highlights') WHERE name = 'close_reading'",
                    [],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(e)?
                > 0;
            let alter = if has_column { "" } else { "ALTER TABLE highlights ADD COLUMN close_reading TEXT;" };
            conn.execute_batch(&format!(
                "BEGIN IMMEDIATE;
                 {alter}
                 PRAGMA user_version = 16;
                 COMMIT;"
            ))
            .map_err(e)?;
        }
        if version < 17 {
            // 英语学习知识库：精读卡片正式入库（一篇论文一句话一张卡），
            // 全文检索走 FTS5，正文是检索项的 bigram 串（和 chunks_fts 一致）。
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS readings (
                    id INTEGER PRIMARY KEY,
                    course_id TEXT NOT NULL,
                    pdf_page INTEGER NOT NULL,
                    section TEXT,
                    sentence TEXT NOT NULL,
                    context TEXT NOT NULL DEFAULT '',
                    pattern TEXT NOT NULL DEFAULT '',
                    reading TEXT NOT NULL,
                    model TEXT NOT NULL DEFAULT '',
                    created_at INTEGER NOT NULL,
                    updated_at INTEGER NOT NULL,
                    UNIQUE(course_id, sentence)
                 );
                 CREATE INDEX IF NOT EXISTS idx_readings_course ON readings(course_id);
                 CREATE VIRTUAL TABLE IF NOT EXISTS readings_fts USING fts5(
                    body, tokenize='unicode61'
                 );
                 PRAGMA user_version = 17;
                 COMMIT;",
            )
            .map_err(e)?;
        }
        if version < 18 {
            // 向 AI 提问：回答随高亮保存，批注卡不打开对话也能看到（旧行为空串）。
            let has_column = conn
                .query_row(
                    "SELECT COUNT(*) FROM pragma_table_info('highlights') WHERE name = 'answer'",
                    [],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(e)?
                > 0;
            let alter = if has_column {
                ""
            } else {
                "ALTER TABLE highlights ADD COLUMN answer TEXT NOT NULL DEFAULT '';"
            };
            conn.execute_batch(&format!(
                "BEGIN IMMEDIATE;
                 {alter}
                 PRAGMA user_version = 18;
                 COMMIT;"
            ))
            .map_err(e)?;
        }
        if version < 19 {
            // 论文研读卡片：每篇论文一份 16 节 Markdown 卡片（缓存）。
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS paper_cards (
                    course_id TEXT PRIMARY KEY,
                    card_json TEXT NOT NULL,
                    model TEXT NOT NULL DEFAULT '',
                    created_at INTEGER NOT NULL
                 );
                 PRAGMA user_version = 19;
                 COMMIT;",
            )
            .map_err(e)?;
        }
        if version < 20 {
            // 研究助手的长期记忆（作用域 conversation:/notebook:/paper:）。
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS agent_memories (
                    id TEXT PRIMARY KEY,
                    scope TEXT NOT NULL,
                    title TEXT NOT NULL DEFAULT '',
                    content TEXT NOT NULL,
                    source_ids TEXT NOT NULL DEFAULT '[]',
                    created_at INTEGER NOT NULL,
                    updated_at INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS idx_agent_memories_scope ON agent_memories(scope);
                 PRAGMA user_version = 20;
                 COMMIT;",
            )
            .map_err(e)?;
        }
        if version < 21 {
            // 总览类问题的元数据卡缓存（agent 现读摘要时顺手回写）。
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS paper_meta (
                    source_id TEXT PRIMARY KEY,
                    title TEXT NOT NULL DEFAULT '',
                    authors TEXT NOT NULL DEFAULT '',
                    year TEXT NOT NULL DEFAULT '',
                    abstract TEXT NOT NULL DEFAULT '',
                    updated_at INTEGER NOT NULL
                 );
                 PRAGMA user_version = 21;
                 COMMIT;",
            )
            .map_err(e)?;
        }
        if version < 22 {
            // Studio 产出物：专题研究右侧面板生成并点开查看的文档
            // （report / mindmap / flashcards / quiz / html）。
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS studio_artifacts (
                    id TEXT PRIMARY KEY,
                    notebook_id TEXT NOT NULL DEFAULT '',
                    kind TEXT NOT NULL,
                    title TEXT NOT NULL,
                    content TEXT NOT NULL,
                    source_ids TEXT NOT NULL DEFAULT '[]',
                    created_at INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS idx_studio_artifacts_notebook
                    ON studio_artifacts(notebook_id);
                 PRAGMA user_version = 22;
                 COMMIT;",
            )
            .map_err(e)?;
        }
        if version < 23 {
            // 产出物生成时使用的那条提示词（演示文稿：用于「查看提示和来源」）。
            let has_prompt = {
                let mut stmt = conn
                    .prepare("PRAGMA table_info(studio_artifacts)")
                    .map_err(e)?;
                let rows = stmt
                    .query_map([], |row| row.get::<_, String>(1))
                    .map_err(e)?;
                let mut found = false;
                for column in rows {
                    if column.map_err(e)? == "prompt" {
                        found = true;
                    }
                }
                found
            };
            conn.execute_batch("BEGIN IMMEDIATE;")
                .map_err(e)?;
            if !has_prompt {
                conn.execute_batch(
                    "ALTER TABLE studio_artifacts ADD COLUMN prompt TEXT NOT NULL DEFAULT '';",
                )
                .map_err(e)?;
            }
            conn.execute_batch("PRAGMA user_version = 23; COMMIT;")
                .map_err(e)?;
        }
        if version < 24 {
            // 记忆生命周期：类型（preference/learning/hypothesis/verified）、
            // 状态（active/paused/invalidated）+ 原因、置顶。
            let mut alters = String::new();
            {
                let mut stmt = conn.prepare("PRAGMA table_info(agent_memories)").map_err(e)?;
                let rows = stmt
                    .query_map([], |row| row.get::<_, String>(1))
                    .map_err(e)?;
                let have: Vec<String> = rows.filter_map(|r| r.ok()).collect();
                for (column, ddl) in [
                    ("kind", "ALTER TABLE agent_memories ADD COLUMN kind TEXT NOT NULL DEFAULT 'learning';"),
                    ("state", "ALTER TABLE agent_memories ADD COLUMN state TEXT NOT NULL DEFAULT 'active';"),
                    ("state_reason", "ALTER TABLE agent_memories ADD COLUMN state_reason TEXT NOT NULL DEFAULT '';"),
                    ("pinned", "ALTER TABLE agent_memories ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;"),
                ] {
                    if !have.iter().any(|name| name == column) {
                        alters.push_str(ddl);
                        alters.push('\n');
                    }
                }
            }
            conn.execute_batch("BEGIN IMMEDIATE;").map_err(e)?;
            if !alters.is_empty() {
                conn.execute_batch(&alters).map_err(e)?;
            }
            conn.execute_batch("PRAGMA user_version = 24; COMMIT;").map_err(e)?;
        }
        if version < 25 {
            // 记忆召回升级为 FTS5（bigram 分词，独立表手动同步 rowid）。
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE VIRTUAL TABLE IF NOT EXISTS agent_memories_fts USING fts5(
                   bigrams, tokenize='unicode61'
                 );
                 PRAGMA user_version = 25;
                 COMMIT;",
            )
            .map_err(e)?;
            // 重建存量行的索引（大字串分词在 Rust 侧完成）
            let mut stmt = conn
                .prepare("SELECT id, title, content FROM agent_memories")
                .map_err(e)?;
            let rows: Vec<(String, String, String)> = stmt
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .map_err(e)?
                .filter_map(|r| r.ok())
                .collect();
            drop(stmt);
            for (id, title, content) in rows {
                let bigrams =
                    crate::retrieval::index_text(&format!("{title} {content}"));
                conn.execute(
                    "INSERT OR REPLACE INTO agent_memories_fts (rowid, bigrams)
                     VALUES ((SELECT rowid FROM agent_memories WHERE id = ?1), ?2)",
                    params![id, bigrams],
                )
                .map_err(e)?;
            }
        }
        if version < 26 {
            // Studio 生成任务检查点：稳定任务 ID（=requestId）保存发起时的
            // 重建字段，退出重开后可展示中断任务并手动重试（不自动重放）。
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS studio_tasks (
                    id TEXT PRIMARY KEY,
                    kind TEXT NOT NULL DEFAULT '',
                    mode TEXT NOT NULL DEFAULT '',
                    question TEXT NOT NULL DEFAULT '',
                    source_ids TEXT NOT NULL DEFAULT '[]',
                    notebook_id TEXT NOT NULL DEFAULT '',
                    status TEXT NOT NULL DEFAULT 'running',
                    error TEXT NOT NULL DEFAULT '',
                    created_at INTEGER NOT NULL,
                    updated_at INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS idx_studio_tasks_status
                    ON studio_tasks(status, updated_at DESC);
                 PRAGMA user_version = 26;
                 COMMIT;",
            )
            .map_err(e)?;
        }
        if version < 27 {
            // 记忆来源（§7.4）：user_explicit / user_correction / quiz_result /
            // model_candidate；旧数据视为 user_explicit（历史上只有手动/工具写入）。
            let mut stmt = conn.prepare("PRAGMA table_info(agent_memories)").map_err(e)?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(1)).map_err(e)?;
            let have_origin = rows.filter_map(|r| r.ok()).any(|name| name == "origin");
            drop(stmt);
            if !have_origin {
                conn.execute_batch(
                    "BEGIN IMMEDIATE;
                     ALTER TABLE agent_memories ADD COLUMN origin TEXT NOT NULL DEFAULT 'user_explicit';
                     COMMIT;",
                )
                .map_err(e)?;
            }
            conn.execute_batch("PRAGMA user_version = 27;").map_err(e)?;
        }
        if version < 28 {
            // PR6 候选审核队列（§7.2）：memory_jobs 只存本地 id（不复制问答
            // 明文，worker 按需回读）；agent_memories 增加「证据摘录」列，
            // 支撑候选审核 UI 的「为什么记得」展示。两处都幂等。
            let mut stmt = conn.prepare("PRAGMA table_info(agent_memories)").map_err(e)?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(1)).map_err(e)?;
            let have_evidence = rows.filter_map(|r| r.ok()).any(|name| name == "evidence_quote");
            drop(stmt);
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS memory_jobs (
                    id TEXT PRIMARY KEY,
                    idempotency_key TEXT NOT NULL UNIQUE,
                    source_type TEXT NOT NULL,
                    source_id TEXT NOT NULL,
                    turn_id TEXT NOT NULL,
                    dedupe_hash TEXT NOT NULL DEFAULT '',
                    status TEXT NOT NULL DEFAULT 'queued',
                    attempts INTEGER NOT NULL DEFAULT 0,
                    next_attempt_at INTEGER NOT NULL DEFAULT 0,
                    extractor_version TEXT NOT NULL DEFAULT '',
                    error_code TEXT NOT NULL DEFAULT '',
                    created_at INTEGER NOT NULL,
                    updated_at INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS idx_memory_jobs_status
                    ON memory_jobs(status, next_attempt_at);",
            )
            .map_err(e)?;
            if have_evidence {
                conn.execute_batch("COMMIT;").map_err(e)?;
            } else {
                conn.execute_batch(
                    "ALTER TABLE agent_memories ADD COLUMN evidence_quote TEXT NOT NULL DEFAULT '';
                     COMMIT;",
                )
                .map_err(e)?;
            }
            conn.execute_batch("PRAGMA user_version = 28;").map_err(e)?;
        }
        if version < 29 {
            // 多智能体协同研读（team.rs）：独立运行与任务表，不污染研究对话历史。
            // 所有新字段读写都带默认值，旧库无需迁移数据。
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS team_runs (
                    id TEXT PRIMARY KEY,
                    notebook_id TEXT NOT NULL,
                    question TEXT NOT NULL,
                    source_ids TEXT NOT NULL DEFAULT '[]',
                    options TEXT NOT NULL DEFAULT '{}',
                    status TEXT NOT NULL,
                    plan TEXT,
                    synthesis TEXT,
                    report_artifact_id TEXT,
                    error TEXT,
                    created_at INTEGER NOT NULL,
                    updated_at INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS idx_team_runs_notebook
                    ON team_runs(notebook_id, updated_at DESC);
                 CREATE TABLE IF NOT EXISTS team_tasks (
                    id TEXT PRIMARY KEY,
                    run_id TEXT NOT NULL,
                    paper_id TEXT NOT NULL,
                    title TEXT,
                    spec TEXT NOT NULL,
                    status TEXT NOT NULL,
                    digest TEXT,
                    steps TEXT NOT NULL DEFAULT '[]',
                    error TEXT,
                    attempts INTEGER NOT NULL DEFAULT 0,
                    started_at INTEGER,
                    finished_at INTEGER,
                    updated_at INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS idx_team_tasks_run ON team_tasks(run_id);
                 PRAGMA user_version = 29;
                 COMMIT;",
            )
            .map_err(e)?;
        }
        if version < 30 {
            // 通过论文学英语（mine.rs）：整篇识别的经典难句，精读后回填 card_id。
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS mined_sentences (
                    id TEXT PRIMARY KEY,
                    course_id TEXT NOT NULL,
                    page INTEGER NOT NULL,
                    sentence TEXT NOT NULL,
                    context TEXT NOT NULL DEFAULT '',
                    reason TEXT NOT NULL DEFAULT '',
                    stars INTEGER NOT NULL DEFAULT 2,
                    status TEXT NOT NULL DEFAULT 'mined',
                    card_id TEXT,
                    created_at INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS idx_mined_course
                    ON mined_sentences(course_id, status, stars);
                 PRAGMA user_version = 30;
                 COMMIT;",
            )
            .map_err(e)?;
        }
        if version < 31 {
            // Idea 库（idea.rs）：原子化灵感卡片 + 业务痛点清单，多对多靠标签。
            // tech_tags 存 JSON 字符串数组；problem 存业务问题代号（P1/P2/…）。
            conn.execute_batch(
                "BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS idea_cards (
                    id TEXT PRIMARY KEY,
                    title TEXT NOT NULL,
                    trick TEXT NOT NULL,
                    transfer TEXT NOT NULL DEFAULT '',
                    problem TEXT NOT NULL DEFAULT '',
                    tech_tags TEXT NOT NULL DEFAULT '[]',
                    maturity TEXT NOT NULL DEFAULT 'yellow',
                    source_title TEXT NOT NULL DEFAULT '',
                    source_url TEXT NOT NULL DEFAULT '',
                    created_at INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS idx_idea_problem
                    ON idea_cards(problem, created_at);
                 CREATE TABLE IF NOT EXISTS business_problems (
                    code TEXT PRIMARY KEY,
                    name TEXT NOT NULL
                 );
                 PRAGMA user_version = 31;
                 COMMIT;",
            )
            .map_err(e)?;
            let _ = conn.execute_batch(
                "INSERT OR IGNORE INTO business_problems(code, name) VALUES
                 ('P1','多故障类型（100+ 根因）下的长尾质差识别准确率瓶颈'),
                 ('P2','AI-Native RAN 场景下端边侧跑大模型的显存与时延约束'),
                 ('P3','多智能体协同时的状态漂移与幻觉控制'),
                 ('P4','通信世界模型低成本接入现网 MR/话单数据做反事实推演');",
            );
        }
        if version < 32 {
            // Idea 卡片补「局限与前提」列（用户蒸馏模板第 3 项：什么场景会失效）。
            // 与 v28 相同的幂等写法：列已存在时跳过 ALTER（backdate 测试会重跑）。
            let mut stmt = conn.prepare("PRAGMA table_info(idea_cards)").map_err(e)?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(1)).map_err(e)?;
            let have_limits = rows.filter_map(|r| r.ok()).any(|name| name == "limits");
            drop(stmt);
            if have_limits {
                conn.execute_batch("PRAGMA user_version = 32;").map_err(e)?;
            } else {
                conn.execute_batch(
                    "BEGIN IMMEDIATE;
                     ALTER TABLE idea_cards ADD COLUMN limits TEXT NOT NULL DEFAULT '';
                     PRAGMA user_version = 32;
                     COMMIT;",
                )
                .map_err(e)?;
            }
        }
        if version < 33 {
            // Idea 卡片补溯源五元组（用户 m54423）：作者单位、行业影响力、热度
            // 等级、验证状态、开源代码链接。全部幂等：逐列 PRAGMA 检查后条件 ALTER，
            // 已有列跳过（backdate 重跑安全）。影响/热度存模型判断的一句话/等级，
            // open_source 存仓库链接或空串。
            let mut stmt = conn.prepare("PRAGMA table_info(idea_cards)").map_err(e)?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(1)).map_err(e)?;
            let have: Vec<String> = rows.filter_map(|r| r.ok()).collect();
            drop(stmt);
            let wanted = [
                ("affiliation", "affiliation TEXT NOT NULL DEFAULT ''"),
                ("influence", "influence TEXT NOT NULL DEFAULT ''"),
                ("heat", "heat TEXT NOT NULL DEFAULT ''"),
                ("verified", "verified TEXT NOT NULL DEFAULT ''"),
                ("open_source", "open_source TEXT NOT NULL DEFAULT ''"),
            ];
            let missing: Vec<&str> = wanted
                .iter()
                .filter(|(name, _)| !have.iter().any(|c| c == name))
                .map(|(_, decl)| *decl)
                .collect();
            if missing.is_empty() {
                conn.execute_batch("PRAGMA user_version = 33;").map_err(e)?;
            } else {
                let sql = format!(
                    "BEGIN IMMEDIATE;\n {}\n PRAGMA user_version = 33;\n COMMIT;",
                    missing
                        .iter()
                        .map(|d| format!("ALTER TABLE idea_cards ADD COLUMN {d};"))
                        .collect::<Vec<_>>()
                        .join("\n ")
                );
                conn.execute_batch(&sql).map_err(e)?;
            }
        }
        if version < 34 {
            // Idea 卡片补论文结构两字段（用户 m54913）：模型结构信息、
            // 数学工具及其解决的难题。同样幂等：逐列检查后条件 ALTER。
            let mut stmt = conn.prepare("PRAGMA table_info(idea_cards)").map_err(e)?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(1)).map_err(e)?;
            let have: Vec<String> = rows.filter_map(|r| r.ok()).collect();
            drop(stmt);
            let wanted = [
                ("model_structure", "model_structure TEXT NOT NULL DEFAULT ''"),
                ("math_tools", "math_tools TEXT NOT NULL DEFAULT ''"),
            ];
            let missing: Vec<&str> = wanted
                .iter()
                .filter(|(name, _)| !have.iter().any(|c| c == name))
                .map(|(_, decl)| *decl)
                .collect();
            if missing.is_empty() {
                conn.execute_batch("PRAGMA user_version = 34;").map_err(e)?;
            } else {
                let sql = format!(
                    "BEGIN IMMEDIATE;\n {}\n PRAGMA user_version = 34;\n COMMIT;",
                    missing
                        .iter()
                        .map(|d| format!("ALTER TABLE idea_cards ADD COLUMN {d};"))
                        .collect::<Vec<_>>()
                        .join("\n ")
                );
                conn.execute_batch(&sql).map_err(e)?;
            }
        }
        if version < 35 {
            // Idea 卡片补 topic（用户 m55044）：蒸馏时记录来源频道（无线电地图 /
            // 通信世界模型…），灵感库按此二次分类。幂等 ALTER。
            let mut stmt = conn.prepare("PRAGMA table_info(idea_cards)").map_err(e)?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(1)).map_err(e)?;
            let have: Vec<String> = rows.filter_map(|r| r.ok()).collect();
            drop(stmt);
            let missing_topic = !have.iter().any(|c| c == "topic");
            if missing_topic {
                conn.execute_batch(
                    "BEGIN IMMEDIATE;\n ALTER TABLE idea_cards ADD COLUMN topic TEXT NOT NULL DEFAULT '';\n PRAGMA user_version = 35;\n COMMIT;",
                )
                .map_err(e)?;
            } else {
                conn.execute_batch("PRAGMA user_version = 35;").map_err(e)?;
            }
        }
        Ok(Self { conn })
    }

    /// Read-only connection access for the retrieval/index module.
    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    pub(crate) fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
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

    pub fn create_session(&mut self, course_id: &str, title: &str) -> Result<String, String> {
        let id = new_id("s");
        let ts = next_stamp(&self.conn)?;
        self.conn
            .execute(
                "INSERT INTO sessions (id, title, episode_id, course_id, created_at, updated_at)
                 VALUES (?1, ?2, NULL, ?3, ?4, ?4)",
                params![id, title, course_id, ts],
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

    pub fn latest_session(&self, course_id: &str) -> Result<Option<Session>, String> {
        self.conn
            .query_row(
                "SELECT id, title, episode_id, created_at, updated_at
                   FROM sessions WHERE course_id = ?1
                  ORDER BY updated_at DESC, created_at DESC LIMIT 1",
                params![course_id],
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

    pub fn session(&self, session_id: &str, course_id: &str) -> Result<Option<Session>, String> {
        self.conn
            .query_row(
                "SELECT id, title, episode_id, created_at, updated_at
                   FROM sessions WHERE id = ?1 AND course_id = ?2",
                params![session_id, course_id],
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
    /// Records a compaction: `[from_seq, to_seq]` was folded into `summary`.
    pub fn append_compaction(
        &mut self,
        session_id: &str,
        from_seq: i64,
        to_seq: i64,
        summary: &str,
        generation: i64,
    ) -> Result<String, String> {
        let id = new_id("c");
        // Compare and append in one statement even across SQLite connections.
        let inserted = self.conn
            .execute(
                "INSERT INTO compactions
                   (id, session_id, from_seq, to_seq, summary, created_at, generation)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7
                 WHERE ?7 = (SELECT COALESCE(MAX(generation), 0) + 1
                               FROM compactions WHERE session_id = ?2)",
                params![id, session_id, from_seq, to_seq, summary, now_millis(), generation],
            )
            .map_err(e)?;
        if inserted == 0 {
            return Err("压缩代次已失效".into());
        }
        Ok(id)
    }

    /// The most recent compaction of a session, if any.
    pub fn latest_compaction(&self, session_id: &str) -> Result<Option<Compaction>, String> {
        self.conn
            .query_row(
                "SELECT from_seq, to_seq, summary, generation
                   FROM compactions WHERE session_id = ?1
                  ORDER BY generation DESC, created_at DESC LIMIT 1",
                params![session_id],
                |row| {
                    Ok(Compaction {
                        from_seq: row.get(0)?,
                        to_seq: row.get(1)?,
                        summary: row.get(2)?,
                        generation: row.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(e)
    }

    /// Stores one analysed frame.
    pub fn insert_derivation(&mut self, d: &Derivation) -> Result<(), String> {
        let steps = serde_json::to_string(&d.steps).map_err(|e| e.to_string())?;
        let symbols = serde_json::to_string(&d.symbols).map_err(|e| e.to_string())?;
        self.conn
            .execute(
                "INSERT INTO derivations
                   (id, course_id, episode_id, video_time, section, pdf_page,
                    image_path, image_fingerprint, title, summary, steps_json,
                    symbols_json, result, confidence, model, created_at, kind)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
                params![
                    d.id,
                    d.course_id,
                    d.episode_id,
                    d.video_time,
                    d.section,
                    d.pdf_page,
                    d.image_path,
                    d.image_fingerprint,
                    d.title,
                    d.summary,
                    steps,
                    symbols,
                    d.result,
                    d.confidence,
                    d.model,
                    d.created_at,
                    d.kind
                ],
            )
            .map_err(e)?;
        Ok(())
    }

    /// Most recent derivations of a course, newest first.
    pub fn list_derivations(
        &self,
        course_id: &str,
        limit: usize,
    ) -> Result<Vec<Derivation>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, course_id, episode_id, video_time, section, pdf_page,
                        image_path, image_fingerprint, title, summary, steps_json,
                        symbols_json, result, confidence, model, created_at, kind
                   FROM derivations WHERE course_id = ?1
                  ORDER BY created_at DESC, rowid DESC LIMIT ?2",
            )
            .map_err(e)?;
        let rows = stmt
            .query_map(params![course_id, limit as i64], |row| {
                Ok(Derivation {
                    id: row.get(0)?,
                    course_id: row.get(1)?,
                    episode_id: row.get(2)?,
                    video_time: row.get(3)?,
                    section: row.get(4)?,
                    pdf_page: row.get(5)?,
                    image_path: row.get(6)?,
                    image_fingerprint: row.get(7)?,
                    title: row.get(8)?,
                    summary: row.get(9)?,
                    steps: decode_steps(row.get::<_, String>(10)?),
                    symbols: decode_symbols(row.get::<_, String>(11)?),
                    result: row.get(12)?,
                    confidence: row.get(13)?,
                    model: row.get(14)?,
                    created_at: row.get(15)?,
                    kind: row.get(16)?,
                })
            })
            .map_err(e)?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(e)
    }

    /// Reuses the previous analysis when the very same frame is captured again.
    pub fn find_derivation_by_fingerprint(
        &self,
        course_id: &str,
        fingerprint: &str,
    ) -> Result<Option<Derivation>, String> {
        Ok(self
            .list_derivations(course_id, 500)?
            .into_iter()
            .find(|d| d.image_fingerprint == fingerprint))
    }

    /// Returns whether a row was removed.
    pub fn delete_derivation(&mut self, id: &str) -> Result<bool, String> {
        let removed = self
            .conn
            .execute("DELETE FROM derivations WHERE id = ?1", params![id])
            .map_err(e)?;
        Ok(removed > 0)
    }

    pub fn insert_formula(&mut self, f: &crate::formula::FormulaExplanation) -> Result<(), String> {
        let payload = crate::formula::FormulaDraft {
            title: f.title.clone(),
            latex: f.latex.clone(),
            intuition: f.intuition.clone(),
            symbols: f.symbols.clone(),
            steps: f.steps.clone(),
            prerequisites: f.prerequisites.clone(),
            pitfalls: f.pitfalls.clone(),
            check: f.check.clone(),
            confidence: f.confidence.clone(),
        };
        let payload = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
        self.conn
            .execute(
                "INSERT OR REPLACE INTO formula_explanations
                   (id, course_id, pdf_page, fingerprint, level, image_path,
                    title, latex, payload_json, confidence, model, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    f.id,
                    f.course_id,
                    f.pdf_page,
                    f.fingerprint,
                    f.level,
                    f.image_path,
                    f.title,
                    f.latex,
                    payload,
                    f.confidence,
                    f.model,
                    f.created_at
                ],
            )
            .map_err(e)?;
        Ok(())
    }

    fn formula_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<crate::formula::FormulaExplanation> {
        let payload: String = row.get(8)?;
        let draft: crate::formula::FormulaDraft = serde_json::from_str(&payload)
            .unwrap_or_default();
        Ok(crate::formula::FormulaExplanation {
            id: row.get(0)?,
            course_id: row.get(1)?,
            pdf_page: row.get(2)?,
            fingerprint: row.get(3)?,
            level: row.get(4)?,
            image_path: row.get(5)?,
            title: row.get(6)?,
            latex: row.get(7)?,
            intuition: draft.intuition,
            symbols: draft.symbols,
            steps: draft.steps,
            prerequisites: draft.prerequisites,
            pitfalls: draft.pitfalls,
            check: draft.check,
            confidence: row.get(9)?,
            model: row.get(10)?,
            created_at: row.get(11)?,
        })
    }

    const FORMULA_COLUMNS: &str =
        "id, course_id, pdf_page, fingerprint, level, image_path, title, latex,
                payload_json, confidence, model, created_at";

    pub fn list_formulas(
        &self,
        course_id: &str,
        limit: usize,
    ) -> Result<Vec<crate::formula::FormulaExplanation>, String> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {} FROM formula_explanations
                 WHERE course_id = ?1 ORDER BY created_at DESC LIMIT ?2",
                Self::FORMULA_COLUMNS
            ))
            .map_err(e)?;
        let rows = stmt
            .query_map(params![course_id, limit as i64], Self::formula_from_row)
            .map_err(e)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(e)
    }

    pub fn find_formula_by_fingerprint(
        &self,
        course_id: &str,
        fingerprint: &str,
    ) -> Result<Option<crate::formula::FormulaExplanation>, String> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT {} FROM formula_explanations
                     WHERE course_id = ?1 AND fingerprint = ?2
                     ORDER BY created_at DESC LIMIT 1",
                    Self::FORMULA_COLUMNS
                ),
                params![course_id, fingerprint],
                Self::formula_from_row,
            )
            .optional()
            .map_err(e)?)
    }

    pub fn delete_formula(&mut self, id: &str) -> Result<bool, String> {
        let removed = self
            .conn
            .execute("DELETE FROM formula_explanations WHERE id = ?1", params![id])
            .map_err(e)?;
        Ok(removed > 0)
    }

    /// Cached AI overview of a paper (one row per paper course).
    pub fn paper_insights(&self, course_id: &str) -> Result<Option<(String, String, i64)>, String> {
        self.conn
            .query_row(
                "SELECT summary_json, model, created_at FROM paper_insights WHERE course_id = ?1",
                params![course_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(e)
    }

    pub fn save_paper_insights(
        &mut self,
        course_id: &str,
        summary_json: &str,
        model: &str,
        created_at: i64,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO paper_insights (course_id, summary_json, model, created_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(course_id) DO UPDATE SET
                   summary_json = excluded.summary_json,
                   model = excluded.model,
                   created_at = excluded.created_at",
                params![course_id, summary_json, model, created_at],
            )
            .map_err(e)?;
        Ok(())
    }

    /// Cached reading card of a paper (one row per paper course).
    pub fn paper_card(&self, course_id: &str) -> Result<Option<(String, String, i64)>, String> {
        self.conn
            .query_row(
                "SELECT card_json, model, created_at FROM paper_cards WHERE course_id = ?1",
                params![course_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(e)
    }

    pub fn save_paper_card(
        &mut self,
        course_id: &str,
        card_json: &str,
        model: &str,
        created_at: i64,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO paper_cards (course_id, card_json, model, created_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(course_id) DO UPDATE SET
                   card_json = excluded.card_json,
                   model = excluded.model,
                   created_at = excluded.created_at",
                params![course_id, card_json, model, created_at],
            )
            .map_err(e)?;
        Ok(())
    }

    /// Every memory (optionally filtered to one scope), newest first.
    pub fn agent_memories(
        &self,
        scope: Option<&str>,
    ) -> Result<Vec<crate::memory::AgentMemory>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, scope, title, content, source_ids, created_at, updated_at,
                        kind, state, state_reason, pinned, origin, evidence_quote
                   FROM agent_memories
                  WHERE (?1 IS NULL OR scope = ?1)
                  ORDER BY pinned DESC, updated_at DESC, id DESC",
            )
            .map_err(e)?;
        let rows = stmt
            .query_map(params![scope], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, i64>(10)? != 0,
                    row.get::<_, String>(11)?,
                    row.get::<_, String>(12)?,
                ))
            })
            .map_err(e)?;
        let mut out = Vec::new();
        for row in rows {
            let (id, scope, title, content, source_ids, created_at, updated_at, kind, state, state_reason, pinned, origin, evidence_quote) =
                row.map_err(e)?;
            out.push(crate::memory::AgentMemory {
                id,
                scope,
                title,
                content,
                source_ids: serde_json::from_str(&source_ids).unwrap_or_default(),
                created_at,
                updated_at,
                kind,
                state,
                state_reason,
                pinned,
                origin,
                evidence_quote,
            });
        }
        Ok(out)
    }

    /// PR6 候选抽取队列（§7.2）。幂等键 = source_type + source_id +
    /// turn_id + extractor_version；重复入队静默忽略。返回是否新插入。
    pub fn enqueue_memory_job(
        &mut self,
        source_type: &str,
        source_id: &str,
        turn_id: &str,
        question_hash: &str,
    ) -> Result<bool, String> {
        let stamp = now_millis();
        let key = format!("{source_type}:{source_id}:{turn_id}:{}", crate::memory::EXTRACTOR_VERSION);
        let n = self
            .conn
            .execute(
                "INSERT OR IGNORE INTO memory_jobs
                   (id, idempotency_key, source_type, source_id, turn_id, dedupe_hash,
                    status, attempts, next_attempt_at, extractor_version, error_code,
                    created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'queued', 0, 0, ?7, '', ?8, ?8)",
                params![
                    // 同毫秒入队多条任务时主键不能撞：id 直接带来源三元组。
                    format!("job-{source_type}-{source_id}-{turn_id}"),
                    key,
                    source_type,
                    source_id,
                    turn_id,
                    question_hash,
                    crate::memory::EXTRACTOR_VERSION,
                    stamp,
                ],
            )
            .map_err(e)?;
        Ok(n > 0)
    }

    /// 全部队列任务（调试 / 观测用）。
    pub fn memory_jobs(&self) -> Result<Vec<MemoryJobRow>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, source_type, source_id, turn_id, status, attempts,
                        next_attempt_at, error_code, created_at, updated_at
                   FROM memory_jobs
                  ORDER BY updated_at DESC, id DESC",
            )
            .map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok(MemoryJobRow {
                    id: row.get(0)?,
                    source_type: row.get(1)?,
                    source_id: row.get(2)?,
                    turn_id: row.get(3)?,
                    status: row.get(4)?,
                    attempts: row.get(5)?,
                    next_attempt_at: row.get(6)?,
                    error_code: row.get(7)?,
                    created_at: row.get(8)?,
                    updated_at: row.get(9)?,
                })
            })
            .map_err(e)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(e)?);
        }
        Ok(out)
    }

    /// 队首到期任务：queued/retry 且到达重试时间，按入队顺序。
    pub fn next_due_memory_job(&self, now: i64) -> Result<Option<MemoryJobRow>, String> {
        self.conn
            .query_row(
                "SELECT id, source_type, source_id, turn_id, status, attempts,
                        next_attempt_at, error_code, created_at, updated_at
                   FROM memory_jobs
                  WHERE status IN ('queued', 'retry') AND next_attempt_at <= ?1
                  ORDER BY created_at ASC, id ASC LIMIT 1",
                params![now],
                |row| {
                    Ok(MemoryJobRow {
                        id: row.get(0)?,
                        source_type: row.get(1)?,
                        source_id: row.get(2)?,
                        turn_id: row.get(3)?,
                        status: row.get(4)?,
                        attempts: row.get(5)?,
                        next_attempt_at: row.get(6)?,
                        error_code: row.get(7)?,
                        created_at: row.get(8)?,
                        updated_at: row.get(9)?,
                    })
                },
            )
            .optional()
            .map_err(e)
    }

    /// CAS 认领：只有仍是 queued/retry 才置 running 并计数，防并发重复处理。
    pub fn claim_memory_job(&mut self, id: &str, now: i64) -> Result<bool, String> {
        let n = self
            .conn
            .execute(
                "UPDATE memory_jobs
                    SET status = 'running', attempts = attempts + 1, updated_at = ?2
                  WHERE id = ?1 AND status IN ('queued', 'retry')",
                params![id, now],
            )
            .map_err(e)?;
        Ok(n > 0)
    }

    pub fn finish_memory_job(
        &mut self,
        id: &str,
        status: &str,
        error_code: &str,
        next_attempt_at: i64,
    ) -> Result<(), String> {
        let now = now_millis();
        self.conn
            .execute(
                "UPDATE memory_jobs
                    SET status = ?2, error_code = ?3, next_attempt_at = ?4, updated_at = ?5
                  WHERE id = ?1",
                params![id, status, error_code, next_attempt_at, now],
            )
            .map_err(e)?;
        Ok(())
    }

    /// UI 重试：failed/retry → queued（重置计数），返回是否命中。
    pub fn requeue_memory_job(&mut self, id: &str) -> Result<bool, String> {
        let n = self
            .conn
            .execute(
                "UPDATE memory_jobs
                    SET status = 'queued', attempts = 0, next_attempt_at = 0,
                        error_code = '', updated_at = ?2
                  WHERE id = ?1 AND status IN ('failed', 'retry')",
                params![id, now_millis()],
            )
            .map_err(e)?;
        Ok(n > 0)
    }

    /// 关闭自动提取时取消排队/重试中的任务（§9：关闭写入取消 queued jobs）。
    pub fn cancel_queued_memory_jobs(&mut self) -> Result<usize, String> {
        self.conn
            .execute(
                "UPDATE memory_jobs
                    SET status = 'cancelled', updated_at = ?1
                  WHERE status IN ('queued', 'retry')",
                params![now_millis()],
            )
            .map_err(e)
    }

    /// 启动回收：超过 timeout 仍 running 的任务（崩溃残留）转回 retry。
    pub fn reclaim_stale_memory_jobs(&mut self, timeout_secs: i64) -> Result<usize, String> {
        let cutoff = now_millis() - timeout_secs * 1000;
        self.conn
            .execute(
                "UPDATE memory_jobs
                    SET status = 'retry', next_attempt_at = 0, updated_at = ?2
                  WHERE status = 'running' AND updated_at < ?1",
                params![cutoff, now_millis()],
            )
            .map_err(e)
    }

    /// 仅测试：模拟旧版本库（回拨 user_version）。
    #[cfg(test)]
    pub(crate) fn backdate_schema_version(&mut self, v: i64) {
        self.conn
            .execute_batch(&format!("PRAGMA user_version = {v};"))
            .unwrap();
    }

    /// 仅测试：把任务 updated_at 拨回过去（构造过期 running）。
    #[cfg(test)]
    pub(crate) fn backdate_memory_job_updated_at(&mut self, id: &str, stamp: i64) {
        self.conn
            .execute(
                "UPDATE memory_jobs SET updated_at = ?2 WHERE id = ?1",
                params![id, stamp],
            )
            .unwrap();
    }

    /// 读取研究对话原始 payload（worker 按 id 回读轮次文本）。
    pub fn research_conversation_payload(&self, id: &str) -> Result<Option<String>, String> {
        self.conn
            .query_row(
                "SELECT payload FROM research_conversations WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()
            .map_err(e)
    }

    pub fn save_agent_memory(
        &self,
        memory: &crate::memory::AgentMemory,
    ) -> Result<(), String> {
        let source_ids = serde_json::to_string(&memory.source_ids).map_err(e)?;
        self.conn
            .execute(
                "INSERT INTO agent_memories (id, scope, title, content, source_ids, created_at, updated_at, kind, state, state_reason, pinned, origin, evidence_quote)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                 ON CONFLICT(id) DO UPDATE SET
                   scope = excluded.scope,
                   title = excluded.title,
                   content = excluded.content,
                   source_ids = excluded.source_ids,
                   updated_at = excluded.updated_at,
                   kind = excluded.kind,
                   state = excluded.state,
                   state_reason = excluded.state_reason,
                   pinned = excluded.pinned,
                   origin = excluded.origin,
                   evidence_quote = excluded.evidence_quote",
                params![
                    memory.id,
                    memory.scope,
                    memory.title,
                    memory.content,
                    source_ids,
                    memory.created_at,
                    memory.updated_at,
                    memory.kind,
                    memory.state,
                    memory.state_reason,
                    memory.pinned,
                    memory.origin,
                    memory.evidence_quote
                ],
            )
            .map_err(e)?;
        self.sync_memory_fts(&memory.id, &memory.title, &memory.content)?;
        Ok(())
    }

    /// 让 agent_memories_fts 与一条记忆保持同步（独立 fts5 表，手动 rowid）。
    fn sync_memory_fts(&self, id: &str, title: &str, content: &str) -> Result<(), String> {
        let bigrams = crate::retrieval::index_text(&format!("{title} {content}"));
        self.conn
            .execute(
                "INSERT OR REPLACE INTO agent_memories_fts (rowid, bigrams)
                 VALUES ((SELECT rowid FROM agent_memories WHERE id = ?1), ?2)",
                params![id, bigrams],
            )
            .map_err(e)?;
        Ok(())
    }

    /// FTS5 命中的记忆 id，按 bm25 相关度升序（越小越相关）。
    /// scope 过滤在 SQL 内完成；查询式由调用方用 retrieval::match_expr 生成。
    pub fn search_agent_memory_ids(
        &self,
        scopes: &[String],
        match_expr: &str,
    ) -> Result<Vec<String>, String> {
        if scopes.is_empty() || match_expr.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = scopes
            .iter()
            .enumerate()
            .map(|(i, _)| format!("?{}", i + 2))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT m.id FROM agent_memories_fts f
              JOIN agent_memories m ON m.rowid = f.rowid
             WHERE agent_memories_fts MATCH ?1 AND m.scope IN ({placeholders})
             ORDER BY bm25(agent_memories_fts)"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(e)?;
        let mut params_vec: Vec<Box<dyn rusqlite::ToSql>> =
            vec![Box::new(match_expr.to_string())];
        for scope in scopes {
            params_vec.push(Box::new(scope.clone()));
        }
        let refs: Vec<&dyn rusqlite::ToSql> = params_vec.iter().map(|p| p.as_ref()).collect();
        let rows = stmt
            .query_map(refs.as_slice(), |row| row.get::<_, String>(0))
            .map_err(e)?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row.map_err(e)?);
        }
        Ok(ids)
    }

    pub fn delete_agent_memory(&self, id: &str) -> Result<bool, String> {
        // 先取 rowid 清理 fts（删除后 rowid 无从查起）
        self.conn
            .execute(
                "DELETE FROM agent_memories_fts
                  WHERE rowid IN (SELECT rowid FROM agent_memories WHERE id = ?1)",
                params![id],
            )
            .map_err(e)?;
        self.conn
            .execute("DELETE FROM agent_memories WHERE id = ?1", params![id])
            .map_err(e)
            .map(|rows| rows > 0)
    }

    /// 一篇论文被移除：scope=paper:{id} 或 source_ids 精确包含 {id} 的记忆标记失效。
    /// source_ids 是 JSON 数组，用 json_each 精确比较，避免 "p1" 误伤 "p10"。
    /// 已失效记录不覆盖（保留原纠正原因）；返回新失效条数。
    pub fn invalidate_agent_memories_for_course(
        &self,
        course_id: &str,
        reason: &str,
    ) -> Result<usize, String> {
        self.conn
            .execute(
                "UPDATE agent_memories
                    SET state = 'invalidated',
                        state_reason = ?2,
                        updated_at = ?3
                  WHERE state != 'invalidated'
                    AND (scope = 'paper:' || ?1
                         OR EXISTS (SELECT 1 FROM json_each(agent_memories.source_ids)
                                     WHERE json_each.value = ?1))",
                params![course_id, reason, now_millis()],
            )
            .map_err(e)
    }

    /// 一个专题笔记本被删除：只失效 scope=notebook:{id} 的记忆。
    pub fn invalidate_agent_memories_for_notebook(
        &self,
        notebook_id: &str,
        reason: &str,
    ) -> Result<usize, String> {
        self.conn
            .execute(
                "UPDATE agent_memories
                    SET state = 'invalidated',
                        state_reason = ?2,
                        updated_at = ?3
                  WHERE state != 'invalidated'
                    AND scope = 'notebook:' || ?1",
                params![notebook_id, reason, now_millis()],
            )
            .map_err(e)
    }

    /// 所有其它会话的记忆 scope（跨会话回忆开关用），不含 `exclude` 本身。
    pub fn distinct_conversation_scopes(&self, exclude: &str) -> Result<Vec<String>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT DISTINCT scope FROM agent_memories
                  WHERE scope LIKE 'conversation:%' AND scope != ?1
                  ORDER BY scope",
            )
            .map_err(e)?;
        let rows = stmt.query_map(params![exclude], |row| row.get::<_, String>(0)).map_err(e)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(e)?);
        }
        Ok(out)
    }

    /// Studio 生成任务检查点：发起时落 running，完成/失败/中断后更新状态。
    /// 行内保留重建请求所需字段（kind/mode/question/source_ids/notebook），
    /// 重启后由用户手动重试——绝不自动重放。
    pub fn upsert_studio_task(&self, task: &crate::studio::StudioTask) -> Result<(), String> {
        let source_ids = serde_json::to_string(&task.source_ids).map_err(e)?;
        self.conn
            .execute(
                "INSERT INTO studio_tasks (id, kind, mode, question, source_ids, notebook_id, status, error, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(id) DO UPDATE SET
                   kind = excluded.kind,
                   mode = excluded.mode,
                   question = excluded.question,
                   source_ids = excluded.source_ids,
                   notebook_id = excluded.notebook_id,
                   status = excluded.status,
                   error = excluded.error,
                   updated_at = excluded.updated_at",
                params![
                    task.id,
                    task.kind,
                    task.mode,
                    task.question,
                    source_ids,
                    task.notebook_id,
                    task.status,
                    task.error,
                    task.created_at,
                    task.updated_at,
                ],
            )
            .map_err(e)?;
        Ok(())
    }

    pub fn set_studio_task_status(&self, id: &str, status: &str, error: &str) -> Result<bool, String> {
        self.conn
            .execute(
                "UPDATE studio_tasks SET status = ?2, error = ?3, updated_at = ?4 WHERE id = ?1",
                params![id, status, error, now_millis()],
            )
            .map_err(e)
            .map(|rows| rows > 0)
    }

    /// 按 status 过滤（None = 全部），最新在前。
    pub fn studio_tasks(&self, statuses: Option<&[&str]>) -> Result<Vec<crate::studio::StudioTask>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, kind, mode, question, source_ids, notebook_id, status, error, created_at, updated_at
                   FROM studio_tasks
                  ORDER BY updated_at DESC, id DESC",
            )
            .map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, i64>(8)?,
                    row.get::<_, i64>(9)?,
                ))
            })
            .map_err(e)?;
        let mut out = Vec::new();
        for row in rows {
            let (id, kind, mode, question, source_ids, notebook_id, status, error, created_at, updated_at) =
                row.map_err(e)?;
            if let Some(wanted) = statuses {
                if !wanted.contains(&status.as_str()) {
                    continue;
                }
            }
            let source_ids: Vec<String> =
                serde_json::from_str(&source_ids).unwrap_or_default();
            out.push(crate::studio::StudioTask {
                id,
                kind,
                mode,
                question,
                source_ids,
                notebook_id,
                status,
                error,
                created_at,
                updated_at,
            });
        }
        Ok(out)
    }

    pub fn delete_studio_task(&self, id: &str) -> Result<bool, String> {
        self.conn
            .execute("DELETE FROM studio_tasks WHERE id = ?1", params![id])
            .map_err(e)
            .map(|rows| rows > 0)
    }

    /// Studio artifacts, newest first. `notebook_id = None` lists every
    /// notebook (the research view has no open notebook in standalone mode).
    pub fn studio_artifacts(
        &self,
        notebook_id: Option<&str>,
    ) -> Result<Vec<crate::studio::StudioArtifact>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, notebook_id, kind, title, content, source_ids, created_at, prompt
                   FROM studio_artifacts
                  WHERE (?1 IS NULL OR notebook_id = ?1)
                  ORDER BY created_at DESC, id DESC",
            )
            .map_err(e)?;
        let rows = stmt
            .query_map(params![notebook_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, String>(7)?,
                ))
            })
            .map_err(e)?;
        let mut out = Vec::new();
        for row in rows {
            let (id, notebook_id, kind, title, content, source_ids, created_at, prompt) =
                row.map_err(e)?;
            out.push(crate::studio::StudioArtifact {
                id,
                notebook_id,
                kind,
                title,
                content,
                source_ids: serde_json::from_str(&source_ids).unwrap_or_default(),
                created_at,
                prompt,
            });
        }
        Ok(out)
    }

    pub fn save_studio_artifact(
        &self,
        artifact: &crate::studio::StudioArtifact,
    ) -> Result<(), String> {
        let source_ids = serde_json::to_string(&artifact.source_ids).map_err(e)?;
        self.conn
            .execute(
                "INSERT INTO studio_artifacts (id, notebook_id, kind, title, content, source_ids, created_at, prompt)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(id) DO UPDATE SET
                   notebook_id = excluded.notebook_id,
                   kind = excluded.kind,
                   title = excluded.title,
                   content = excluded.content,
                   source_ids = excluded.source_ids,
                   prompt = excluded.prompt",
                params![
                    artifact.id,
                    artifact.notebook_id,
                    artifact.kind,
                    artifact.title,
                    artifact.content,
                    source_ids,
                    artifact.created_at,
                    artifact.prompt
                ],
            )
            .map_err(e)?;
        Ok(())
    }

    /// Rename an artifact; returns false when the id does not exist.
    pub fn rename_studio_artifact(&self, id: &str, title: &str) -> Result<bool, String> {
        self.conn
            .execute(
                "UPDATE studio_artifacts SET title = ?2 WHERE id = ?1",
                params![id, title],
            )
            .map_err(e)
            .map(|rows| rows > 0)
    }

    pub fn delete_studio_artifact(&self, id: &str) -> Result<bool, String> {
        self.conn
            .execute("DELETE FROM studio_artifacts WHERE id = ?1", params![id])
            .map_err(e)
            .map(|rows| rows > 0)
    }

    pub fn paper_meta(&self, source_id: &str) -> Result<Option<crate::paper_meta::PaperMeta>, String> {
        self.conn
            .query_row(
                "SELECT source_id, title, authors, year, abstract, updated_at
                 FROM paper_meta WHERE source_id = ?1",
                params![source_id],
                |row| {
                    Ok(crate::paper_meta::PaperMeta {
                        source_id: row.get(0)?,
                        title: row.get(1)?,
                        authors: row.get(2)?,
                        year: row.get(3)?,
                        abstract_text: row.get(4)?,
                        updated_at: row.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(e)
    }

    /// Cached metas for the given source ids, in caller order, missing ids skipped.
    pub fn paper_meta_list(
        &self,
        source_ids: &[&str],
    ) -> Result<Vec<crate::paper_meta::PaperMeta>, String> {
        let mut out = Vec::with_capacity(source_ids.len());
        for id in source_ids {
            if let Some(meta) = self.paper_meta(id)? {
                out.push(meta);
            }
        }
        Ok(out)
    }

    pub fn save_paper_meta(&self, meta: &crate::paper_meta::PaperMeta) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO paper_meta (source_id, title, authors, year, abstract, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(source_id) DO UPDATE SET
                   title = excluded.title,
                   authors = excluded.authors,
                   year = excluded.year,
                   abstract = excluded.abstract,
                   updated_at = excluded.updated_at",
                params![
                    meta.source_id,
                    meta.title,
                    meta.authors,
                    meta.year,
                    meta.abstract_text,
                    meta.updated_at
                ],
            )
            .map_err(e)?;
        Ok(())
    }

    /// Messages with `seq > after_seq` — what stays verbatim after a compaction.
    pub fn messages_after(
        &self,
        session_id: &str,
        after_seq: i64,
    ) -> Result<Vec<StoredMessage>, String> {
        let all = self.load_messages(session_id)?;
        Ok(all.into_iter().filter(|m| m.seq > after_seq).collect())
    }

    /// Activity since `since_ms` (a local-midnight epoch-ms cutoff computed by
    /// the frontend) — the raw material for the diary's "today recap" draft.
    pub fn today_activity(&self, since_ms: i64) -> Result<TodayActivity, String> {
        let one = |sql: &str| -> Result<i64, String> {
            self.conn
                .query_row(sql, params![since_ms], |row| row.get(0))
                .map_err(e)
        };
        let mut session_titles = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT title FROM sessions WHERE created_at >= ?1
                      ORDER BY created_at ASC LIMIT 5",
                )
                .map_err(e)?;
            let rows = stmt
                .query_map(params![since_ms], |row| row.get::<_, String>(0))
                .map_err(e)?;
            for title in rows {
                session_titles.push(title.map_err(e)?);
            }
        }
        Ok(TodayActivity {
            user_messages: one(
                "SELECT COUNT(*) FROM messages WHERE role = 'user' AND created_at >= ?1",
            )?,
            new_sessions: one("SELECT COUNT(*) FROM sessions WHERE created_at >= ?1")?,
            session_titles,
            highlights: one("SELECT COUNT(*) FROM highlights WHERE created_at >= ?1")?,
            annotations: one("SELECT COUNT(*) FROM annotations WHERE created_at >= ?1")?,
        })
    }

    /// Cross-session recall: past messages that share query terms with the new
    /// question. Deliberately a LIKE scan — at a few thousand messages this is
    /// far cheaper than a second FTS index, and recall is best-effort anyway.
    pub fn search_message_history(
        &self,
        course_id: &str,
        terms: &[String],
        exclude_session: Option<&str>,
        limit: usize,
    ) -> Result<Vec<RecallHit>, String> {
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let terms: Vec<String> = terms.iter().take(12).cloned().collect();
        let mut stmt = self
            .conn
            .prepare(
                "SELECT m.session_id, COALESCE(s.title, ''), m.role, m.content, m.created_at, m.seq
                   FROM messages m LEFT JOIN sessions s ON s.id = m.session_id
                  WHERE COALESCE(s.course_id, '') = ?1
                  ORDER BY m.created_at DESC
                  LIMIT 2000",
            )
            .map_err(e)?;
        let rows = stmt
            .query_map(params![course_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, i64>(5)?,
                ))
            })
            .map_err(e)?;

        let min_terms = if terms.len() <= 2 { 1 } else { 2 };
        let mut hits: Vec<RecallHit> = Vec::new();
        let mut pairs: Vec<(String, String, i64, usize)> = Vec::new(); // session, title, seq, matched
        for row in rows {
            let (session_id, session_title, role, content, created_at, seq) = row.map_err(e)?;
            if Some(session_id.as_str()) == exclude_session {
                continue;
            }
            let matched = terms.iter().filter(|t| content.contains(t.as_str())).count();
            if matched < min_terms {
                continue;
            }
            hits.push(RecallHit {
                session_id: session_id.clone(),
                session_title: session_title.clone(),
                role,
                content,
                created_at,
                matched,
            });
            pairs.push((session_id, session_title, seq, matched));
        }
        // A matched question is only useful with its answer: attach the assistant
        // reply that follows it in the same session.
        for (session_id, session_title, seq, matched) in pairs {
            let answer: Option<(String, i64)> = self
                .conn
                .query_row(
                    "SELECT content, created_at FROM messages
                      WHERE session_id = ?1 AND seq = ?2 AND role = 'assistant'",
                    params![session_id, seq + 1],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(e)?;
            if let Some((content, created_at)) = answer {
                if !hits.iter().any(|h| {
                    h.session_id == session_id && h.content == content && h.role == "assistant"
                }) {
                    hits.push(RecallHit {
                        session_id,
                        session_title,
                        role: "assistant".to_string(),
                        content,
                        created_at,
                        matched,
                    });
                }
            }
        }
        hits.sort_by(|a, b| b.matched.cmp(&a.matched).then(b.created_at.cmp(&a.created_at)));
        hits.truncate(limit);
        Ok(hits)
    }

    /// Used by tests and the upcoming session-list UI.
    #[allow(dead_code)]
    // ── Annotations (划词：译文 + 解释 一起缓存) ─────────────────────────
    pub fn cached_annotation(&self, id: &str) -> Result<Option<CachedAnnotation>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT translation, explanation, close_reading FROM annotations WHERE id = ?1")
            .map_err(e)?;
        let mut rows = stmt.query(rusqlite::params![id]).map_err(e)?;
        match rows.next().map_err(e)? {
            Some(row) => {
                let close_reading: Option<String> = row.get(2).map_err(e)?;
                Ok(Some(CachedAnnotation {
                    translation: row.get(0).map_err(e)?,
                    explanation: row.get(1).map_err(e)?,
                    close_reading: close_reading
                        .map(|raw| serde_json::from_str(&raw))
                        .transpose()
                        .map_err(|err| format!("精读缓存解析失败：{err}"))?,
                }))
            }
            None => Ok(None),
        }
    }

    pub fn store_annotation(
        &self,
        id: &str,
        source: &str,
        translation: &str,
        explanation: &str,
        model: &str,
        close_reading: Option<&crate::annotation::CloseReading>,
    ) -> Result<(), String> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let close_reading = close_reading.map(serde_json::to_string).transpose().map_err(e)?;
        self.conn
            .execute(
                "INSERT OR REPLACE INTO annotations
                   (id, source, translation, explanation, model, created_at, close_reading)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![id, source, translation, explanation, model, now, close_reading],
            )
            .map_err(e)?;
        Ok(())
    }

    // ── Translations (cache for 划词翻译) ────────────────────────────────
    pub fn cached_translation(&self, id: &str) -> Result<Option<String>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT target FROM translations WHERE id = ?1")
            .map_err(e)?;
        let mut rows = stmt.query(rusqlite::params![id]).map_err(e)?;
        match rows.next().map_err(e)? {
            Some(row) => Ok(Some(row.get(0).map_err(e)?)),
            None => Ok(None),
        }
    }

    pub fn store_translation(
        &self,
        id: &str,
        source: &str,
        target: &str,
        model: &str,
    ) -> Result<(), String> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        self.conn
            .execute(
                "INSERT OR REPLACE INTO translations (id, source, target, model, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![id, source, target, model, now],
            )
            .map_err(e)?;
        Ok(())
    }

    // ── Highlights ───────────────────────────────────────────────────────
    pub fn insert_highlight(&self, highlight: &crate::highlight::Highlight) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT OR REPLACE INTO highlights
                 (id, course_id, pdf_page, section, text, note, question, translation,
                  explanation, color, rect_x, rect_y, rect_width, rect_height, created_at, close_reading, answer)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
                rusqlite::params![
                    highlight.id,
                    highlight.course_id,
                    highlight.pdf_page,
                    highlight.section,
                    highlight.text,
                    highlight.note,
                    highlight.question,
                    highlight.translation,
                    highlight.explanation,
                    highlight.color,
                    highlight.rect.x,
                    highlight.rect.y,
                    highlight.rect.width,
                    highlight.rect.height,
                    highlight.created_at,
                    highlight.close_reading.as_ref().map(serde_json::to_string).transpose().map_err(e)?,
                    highlight.answer,
                ],
            )
            .map_err(e)?;
        Ok(())
    }

    pub fn list_highlights(
        &self,
        course_id: &str,
        page: Option<i64>,
    ) -> Result<Vec<crate::highlight::Highlight>, String> {
        let sql = match page {
            Some(_) => {
                "SELECT id, course_id, pdf_page, section, text, note, question, translation,
                        explanation, color, rect_x, rect_y, rect_width, rect_height, created_at, close_reading, answer
                 FROM highlights WHERE course_id = ?1 AND pdf_page = ?2
                 ORDER BY created_at ASC"
            }
            None => {
                "SELECT id, course_id, pdf_page, section, text, note, question, translation,
                        explanation, color, rect_x, rect_y, rect_width, rect_height, created_at, close_reading, answer
                 FROM highlights WHERE course_id = ?1
                 ORDER BY pdf_page ASC, created_at ASC"
            }
        };
        let mut stmt = self.conn.prepare(sql).map_err(e)?;
        let map_row = |row: &rusqlite::Row<'_>| {
            Ok(crate::highlight::Highlight {
                id: row.get(0)?,
                course_id: row.get(1)?,
                pdf_page: row.get(2)?,
                section: row.get(3)?,
                text: row.get(4)?,
                note: row.get(5)?,
                question: row.get(6)?,
                translation: row.get(7)?,
                explanation: row.get(8)?,
                color: row.get(9)?,
                rect: crate::highlight::HighlightRect {
                    x: row.get(10)?,
                    y: row.get(11)?,
                    width: row.get(12)?,
                    height: row.get(13)?,
                },
                created_at: row.get(14)?,
                close_reading: row
                    .get::<_, Option<String>>(15)?
                    .map(|raw| {
                        serde_json::from_str(&raw)
                            .map_err(|err| rusqlite::Error::FromSqlConversionFailure(15, rusqlite::types::Type::Text, Box::new(err)))
                    })
                    .transpose()?,
                answer: row.get(16)?,
            })
        };
        let rows = match page {
            Some(p) => stmt.query_map(rusqlite::params![course_id, p], map_row),
            None => stmt.query_map(rusqlite::params![course_id], map_row),
        }
        .map_err(e)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(e)
    }

    pub fn update_highlight_note(&self, id: &str, note: &str) -> Result<bool, String> {
        let changed = self
            .conn
            .execute("UPDATE highlights SET note = ?2 WHERE id = ?1", rusqlite::params![id, note])
            .map_err(e)?;
        Ok(changed > 0)
    }

    /// Files the AI's answer (and the question it answers) on the highlight.
    pub fn update_highlight_answer(&self, id: &str, question: &str, answer: &str) -> Result<bool, String> {
        let changed = self
            .conn
            .execute(
                // An empty question means "the one already filed", never "none".
                "UPDATE highlights SET question = COALESCE(NULLIF(?2, ''), question), answer = ?3 WHERE id = ?1",
                rusqlite::params![id, question.trim(), answer.trim()],
            )
            .map_err(e)?;
        Ok(changed > 0)
    }

    /// Recolours a highlight; the page redraws it in the new colour.
    pub fn update_highlight_color(&self, id: &str, color: &str) -> Result<bool, String> {
        let color = crate::highlight::normalize_color(color);
        let changed = self
            .conn
            .execute("UPDATE highlights SET color = ?2 WHERE id = ?1", rusqlite::params![id, color])
            .map_err(e)?;
        Ok(changed > 0)
    }

    /// Saves the close reading on an existing highlight, leaving the rest alone.
    pub fn update_highlight_close_reading(
        &self,
        id: &str,
        reading: &crate::annotation::CloseReading,
    ) -> Result<bool, String> {
        let json = serde_json::to_string(reading).map_err(e)?;
        let changed = self
            .conn
            .execute(
                "UPDATE highlights SET close_reading = ?2 WHERE id = ?1",
                rusqlite::params![id, json],
            )
            .map_err(e)?;
        Ok(changed > 0)
    }

    pub fn update_highlight_annotation(
        &self,
        id: &str,
        translation: &str,
        explanation: &str,
        question: &str,
    ) -> Result<bool, String> {
        let changed = self
            .conn
            .execute(
                // An empty question means "the one already filed", never "none":
                // saving a note next to a question must not wipe the question.
                "UPDATE highlights
                 SET translation = ?2, explanation = ?3,
                     question = COALESCE(NULLIF(?4, ''), question)
                 WHERE id = ?1",
                rusqlite::params![id, translation, explanation, question],
            )
            .map_err(e)?;
        Ok(changed > 0)
    }

    pub fn delete_highlight(&self, id: &str) -> Result<bool, String> {
        let changed = self
            .conn
            .execute("DELETE FROM highlights WHERE id = ?1", rusqlite::params![id])
            .map_err(e)?;
        Ok(changed > 0)
    }

    // ── 英语学习知识库 (readings) ─────────────────────────────────────────
    /// Files one close reading. The same sentence of the same paper is filed
    /// once: a later reading replaces the card in place (same id, new
    /// `updated_at`), so re-reading never makes duplicates.
    pub fn upsert_reading(&self, input: &crate::reading::NewReading) -> Result<crate::reading::ReadingCard, String> {
        crate::reading::validate(&input.source, &input.sentence, &input.reading)?;
        let sentence = crate::reading::normalize_space(&input.sentence);
        let context = crate::reading::normalize_space(&input.source.context);
        let json = serde_json::to_string(&input.reading).map_err(e)?;
        let pattern = crate::reading::normalize_space(&input.reading.writing.pattern);
        let body = crate::reading::search_body(&sentence, &input.reading);
        let now = now_millis();

        let tx = self.conn.unchecked_transaction().map_err(e)?;
        let existing = tx
            .query_row(
                "SELECT id FROM readings WHERE course_id = ?1 AND sentence = ?2",
                params![input.source.course_id, sentence],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(e)?;
        let id = match existing {
            Some(id) => {
                tx.execute(
                    "UPDATE readings
                        SET pdf_page = ?2, section = ?3, context = ?4, pattern = ?5,
                            reading = ?6, model = ?7, updated_at = ?8
                      WHERE id = ?1",
                    params![
                        id,
                        input.source.pdf_page,
                        input.source.section,
                        context,
                        pattern,
                        json,
                        input.model,
                        now
                    ],
                )
                .map_err(e)?;
                tx.execute("DELETE FROM readings_fts WHERE rowid = ?1", params![id]).map_err(e)?;
                id
            }
            None => {
                tx.execute(
                    "INSERT INTO readings
                        (course_id, pdf_page, section, sentence, context, pattern, reading, model, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
                    params![
                        input.source.course_id,
                        input.source.pdf_page,
                        input.source.section,
                        sentence,
                        context,
                        pattern,
                        json,
                        input.model,
                        now
                    ],
                )
                .map_err(e)?;
                tx.last_insert_rowid()
            }
        };
        tx.execute("INSERT INTO readings_fts (rowid, body) VALUES (?1, ?2)", params![id, body]).map_err(e)?;
        tx.commit().map_err(e)?;

        self.conn
            .query_row(
                "SELECT id, course_id, pdf_page, section, sentence, context, pattern, reading, model, created_at, updated_at
                   FROM readings WHERE id = ?1",
                params![id],
                map_reading,
            )
            .map_err(e)
    }

    /// The reading on a card was completed (its words got phonetics): the
    /// sentence, its source and its place in the list stay; only the reading
    /// and what search indexes of it are rewritten.
    pub fn update_reading(&self, id: i64, reading: &crate::annotation::CloseReading) -> Result<(), String> {
        let sentence: String = self
            .conn
            .query_row("SELECT sentence FROM readings WHERE id = ?1", params![id], |row| row.get(0))
            .map_err(e)?;
        let json = serde_json::to_string(reading).map_err(e)?;
        let pattern = crate::reading::normalize_space(&reading.writing.pattern);
        let body = crate::reading::search_body(&sentence, reading);
        let tx = self.conn.unchecked_transaction().map_err(e)?;
        tx.execute(
            "UPDATE readings SET reading = ?2, pattern = ?3 WHERE id = ?1",
            params![id, json, pattern],
        )
        .map_err(e)?;
        tx.execute("DELETE FROM readings_fts WHERE rowid = ?1", params![id]).map_err(e)?;
        tx.execute("INSERT INTO readings_fts (rowid, body) VALUES (?1, ?2)", params![id, body]).map_err(e)?;
        tx.commit().map_err(e)?;
        Ok(())
    }

    /// The knowledge base, newest first. `course_id` narrows it to one paper;
    /// `query` keeps only the cards whose sentence, translation, words, pattern
    /// or technique match (ranked by relevance).
    pub fn list_readings(
        &self,
        course_id: Option<&str>,
        query: Option<&str>,
    ) -> Result<Vec<crate::reading::ReadingCard>, String> {
        let course = course_id.map(str::trim).filter(|c| !c.is_empty());
        let expr = query.map(crate::retrieval::match_expr).unwrap_or_default();
        let cols = "id, course_id, pdf_page, section, sentence, context, pattern, reading, model, created_at, updated_at";
        let sql = if expr.is_empty() {
            match course {
                Some(_) => format!("SELECT {cols} FROM readings WHERE course_id = ?1 ORDER BY updated_at DESC, id DESC"),
                None => format!("SELECT {cols} FROM readings ORDER BY updated_at DESC, id DESC"),
            }
        } else {
            let scope = course.map(|_| " AND r.course_id = ?2").unwrap_or_default();
            format!(
                "SELECT r.id, r.course_id, r.pdf_page, r.section, r.sentence, r.context, r.pattern, r.reading, r.model, r.created_at, r.updated_at
                   FROM readings_fts f JOIN readings r ON r.id = f.rowid
                  WHERE readings_fts MATCH ?1{scope}
                  ORDER BY bm25(readings_fts)"
            )
        };
        let mut stmt = self.conn.prepare(&sql).map_err(e)?;
        let rows = match (expr.is_empty(), course) {
            (false, Some(c)) => stmt.query_map(params![expr, c], map_reading),
            (false, None) => stmt.query_map(params![expr], map_reading),
            (true, Some(c)) => stmt.query_map(params![c], map_reading),
            (true, None) => stmt.query_map([], map_reading),
        }
        .map_err(e)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(e)
    }

    pub fn delete_reading(&self, id: i64) -> Result<bool, String> {
        let tx = self.conn.unchecked_transaction().map_err(e)?;
        tx.execute("DELETE FROM readings_fts WHERE rowid = ?1", params![id]).map_err(e)?;
        let changed = tx.execute("DELETE FROM readings WHERE id = ?1", params![id]).map_err(e)?;
        tx.commit().map_err(e)?;
        Ok(changed > 0)
    }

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
/// v4: conversations belong to a course package, so switching courses does not
/// resurface the previous course's Q&A. Pre-existing sessions are attributed to
/// the migrated default course (their content is exactly that course's).
/// v5: captured video frames, analysed into structured derivations. Kept per
/// course so switching packages does not mix them, and keyed by a content
/// fingerprint so re-capturing the same frame reuses the previous answer.
fn migrate_v12(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        BEGIN;
        CREATE TABLE IF NOT EXISTS formula_explanations (
          id TEXT PRIMARY KEY,
          course_id TEXT NOT NULL,
          pdf_page INTEGER NOT NULL,
          fingerprint TEXT NOT NULL,
          level TEXT NOT NULL,
          image_path TEXT NOT NULL,
          title TEXT NOT NULL,
          latex TEXT NOT NULL,
          payload_json TEXT NOT NULL,
          confidence TEXT NOT NULL,
          model TEXT NOT NULL,
          created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_formula_course
          ON formula_explanations(course_id, created_at DESC);
        CREATE INDEX IF NOT EXISTS idx_formula_fingerprint
          ON formula_explanations(course_id, fingerprint);
        PRAGMA user_version = 12;
        COMMIT;
        "#,
    )
    .map_err(e)?;
    Ok(())
}

fn migrate_v11(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        BEGIN;
        ALTER TABLE highlights ADD COLUMN question TEXT NOT NULL DEFAULT '';
        PRAGMA user_version = 11;
        COMMIT;
        "#,
    )
    .map_err(e)?;
    Ok(())
}

fn migrate_v10(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        BEGIN;
        ALTER TABLE highlights ADD COLUMN translation TEXT NOT NULL DEFAULT '';
        ALTER TABLE highlights ADD COLUMN explanation TEXT NOT NULL DEFAULT '';
        PRAGMA user_version = 10;
        COMMIT;
        "#,
    )
    .map_err(e)?;
    Ok(())
}

fn migrate_v9(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        BEGIN;
        CREATE TABLE IF NOT EXISTS annotations (
          id TEXT PRIMARY KEY,
          source TEXT NOT NULL,
          translation TEXT NOT NULL,
          explanation TEXT NOT NULL,
          model TEXT NOT NULL,
          created_at INTEGER NOT NULL
        );
        PRAGMA user_version = 9;
        COMMIT;
        "#,
    )
    .map_err(e)
}

fn migrate_v8(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        BEGIN;
        CREATE TABLE IF NOT EXISTS translations (
          id TEXT PRIMARY KEY,
          source TEXT NOT NULL,
          target TEXT NOT NULL,
          model TEXT NOT NULL,
          created_at INTEGER NOT NULL
        );
        PRAGMA user_version = 8;
        COMMIT;
        "#,
    )
    .map_err(e)
}

fn migrate_v7(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        BEGIN;
        CREATE TABLE IF NOT EXISTS highlights (
          id TEXT PRIMARY KEY,
          course_id TEXT NOT NULL,
          pdf_page INTEGER NOT NULL,
          section TEXT,
          text TEXT NOT NULL,
          note TEXT NOT NULL DEFAULT '',
          color TEXT NOT NULL DEFAULT 'yellow',
          rect_x REAL NOT NULL,
          rect_y REAL NOT NULL,
          rect_width REAL NOT NULL,
          rect_height REAL NOT NULL,
          created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_highlights_course ON highlights(course_id, pdf_page);
        PRAGMA user_version = 7;
        COMMIT;
        "#,
    )
    .map_err(e)
}

fn migrate_v6(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        BEGIN;
        CREATE TABLE IF NOT EXISTS paper_insights (
          course_id TEXT PRIMARY KEY,
          summary_json TEXT NOT NULL,
          model TEXT NOT NULL,
          created_at INTEGER NOT NULL
        );
        ALTER TABLE derivations ADD COLUMN kind TEXT NOT NULL DEFAULT 'derivation';
        PRAGMA user_version = 6;
        COMMIT;
        "#,
    )
    .map_err(e)
}

fn migrate_v5(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        BEGIN;
        CREATE TABLE IF NOT EXISTS derivations (
          id TEXT PRIMARY KEY,
          course_id TEXT NOT NULL,
          episode_id TEXT NOT NULL,
          video_time REAL NOT NULL,
          section TEXT,
          pdf_page INTEGER,
          image_path TEXT NOT NULL,
          image_fingerprint TEXT NOT NULL,
          title TEXT NOT NULL,
          summary TEXT NOT NULL,
          steps_json TEXT NOT NULL,
          symbols_json TEXT NOT NULL,
          result TEXT NOT NULL,
          confidence TEXT NOT NULL,
          model TEXT NOT NULL,
          created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_derivations_course
          ON derivations(course_id, created_at DESC);
        CREATE INDEX IF NOT EXISTS idx_derivations_fingerprint
          ON derivations(course_id, image_fingerprint);
        PRAGMA user_version = 5;
        COMMIT;
        "#,
    )
    .map_err(e)
}

fn migrate_v4(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        BEGIN;
        ALTER TABLE sessions ADD COLUMN course_id TEXT NOT NULL DEFAULT 'matrix-theory';
        CREATE INDEX IF NOT EXISTS idx_sessions_course ON sessions(course_id, updated_at);
        PRAGMA user_version = 4;
        COMMIT;
        "#,
    )
    .map_err(e)
}

/// v3: chunks belong to a course package, so switching courses can still
/// search the right material.
fn migrate_v3(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        r#"
        BEGIN;
        ALTER TABLE chunks ADD COLUMN course_id TEXT NOT NULL DEFAULT '';
        CREATE INDEX IF NOT EXISTS chunks_course ON chunks(course_id);
        PRAGMA user_version = 3;
        COMMIT;
        "#,
    )
    .map_err(e)
}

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

fn map_reading(row: &rusqlite::Row<'_>) -> rusqlite::Result<crate::reading::ReadingCard> {
    let raw: String = row.get(7)?;
    let reading = serde_json::from_str(&raw).map_err(|err| {
        rusqlite::Error::FromSqlConversionFailure(7, rusqlite::types::Type::Text, Box::new(err))
    })?;
    Ok(crate::reading::ReadingCard {
        id: row.get(0)?,
        course_id: row.get(1)?,
        pdf_page: row.get(2)?,
        section: row.get(3)?,
        sentence: row.get(4)?,
        context: row.get(5)?,
        pattern: row.get(6)?,
        reading,
        model: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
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
        let id = s.create_session("matrix-theory", "讲讲若当标准形").unwrap();
        assert!(!id.is_empty());
        let latest = s.latest_session("matrix-theory").unwrap().expect("latest session");
        assert_eq!(latest.id, id);
        assert_eq!(latest.title, "讲讲若当标准形");
    }

    #[test]
    fn appends_messages_in_order_and_reads_back() {
        let (_d, mut s) = store();
        let id = s.create_session("matrix-theory", "s").unwrap();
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
        let first = s.create_session("matrix-theory", "first").unwrap();
        let second = s.create_session("matrix-theory", "second").unwrap();
        assert_eq!(s.latest_session("matrix-theory").unwrap().unwrap().id, second);
        // touching the older session makes it the latest again
        s.append_message(&first, "user", "hi", None, None).unwrap();
        assert_eq!(s.latest_session("matrix-theory").unwrap().unwrap().id, first);
    }

    #[test]
    fn images_and_citations_roundtrip_as_json() {
        let (_d, mut s) = store();
        let id = s.create_session("matrix-theory", "s").unwrap();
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
        let id = s.create_session("matrix-theory", "s").unwrap();
        s.append_message(&id, "user", "a", None, None).unwrap();
        s.append_message(&id, "user", "b", None, None).unwrap();
        assert_eq!(s.message_count(&id).unwrap(), 2);
    }

    #[test]
    fn recalls_past_messages_across_sessions() {
        let (_d, mut s) = store();
        let old = s.create_session("matrix-theory", "若当标准形").unwrap();
        s.append_message(&old, "user", "若当标准形怎么求？", None, None).unwrap();
        s.append_message(&old, "assistant", "先求特征值再看特征向量个数", None, None).unwrap();
        let other = s.create_session("matrix-theory", "范数").unwrap();
        s.append_message(&other, "user", "矩阵范数怎么算", None, None).unwrap();

        let hits = s
            .search_message_history("matrix-theory", &["若当".into(), "标准".into(), "准形".into()], None, 5)
            .unwrap();
        assert!(!hits.is_empty(), "should recall the older session");
        assert_eq!(hits[0].session_id, old);
        assert_eq!(hits[0].session_title, "若当标准形");
        assert!(hits[0].matched >= 2);

        // the current session is excluded
        let hits = s
            .search_message_history("matrix-theory", &["若当".into(), "标准".into()], Some(&old), 5)
            .unwrap();
        assert!(hits.iter().all(|h| h.session_id != old));
    }

    #[test]
    fn recall_is_scoped_to_the_current_course() {
        let (_d, mut s) = store();
        let math = s.create_session("matrix-theory", "矩阵").unwrap();
        s.append_message(&math, "user", "矩阵的秩怎么算", None, None).unwrap();
        let signals = s.create_session("signals", "信号").unwrap();
        s.append_message(&signals, "user", "矩阵的秩在信号里有什么用", None, None).unwrap();

        let hits = s
            .search_message_history("signals", &["矩阵".into(), "的秩".into()], None, 5)
            .unwrap();
        assert!(!hits.is_empty());
        assert!(hits.iter().all(|h| h.session_id == signals));

        let hits = s
            .search_message_history("matrix-theory", &["矩阵".into(), "的秩".into()], None, 5)
            .unwrap();
        assert!(hits.iter().all(|h| h.session_id == math));
    }

    #[test]
    fn recall_of_unrelated_terms_returns_nothing() {
        let (_d, mut s) = store();
        let id = s.create_session("matrix-theory", "s").unwrap();
        s.append_message(&id, "user", "矩阵的分块", None, None).unwrap();
        assert!(s
            .search_message_history("matrix-theory", &["范数".into(), "相容".into()], None, 5)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn today_activity_counts_only_since_the_cutoff() {
        let (_d, mut s) = store();
        let now = now_millis();
        let two_days_ago = now - 2 * 24 * 3600 * 1000;
        let old_id = s.create_session("matrix-theory", "旧会话").unwrap();
        let today_id = s.create_session("matrix-theory", "今日会话").unwrap();
        s.conn_mut()
            .execute(
                "UPDATE sessions SET created_at = ?1 WHERE id = ?2",
                params![two_days_ago, old_id],
            )
            .unwrap();
        s.append_message(&old_id, "user", "old q", None, None).unwrap();
        s.append_message(&today_id, "user", "today q", None, None).unwrap();
        s.append_message(&today_id, "assistant", "today a", None, None)
            .unwrap();
        s.conn_mut()
            .execute(
                "UPDATE messages SET created_at = ?1 WHERE content = 'old q'",
                params![two_days_ago],
            )
            .unwrap();
        s.conn_mut()
            .execute(
                "INSERT INTO highlights (id, course_id, pdf_page, text, note, color, rect_x,
                     rect_y, rect_width, rect_height, created_at)
                 VALUES ('h1', 'matrix-theory', 1, 't', '', 'yellow', 0, 0, 1, 1, ?1)",
                params![now],
            )
            .unwrap();
        s.conn_mut()
            .execute(
                "INSERT INTO annotations (id, source, translation, explanation, model, created_at)
                 VALUES ('a1', 'src', 'tr', 'ex', 'm', ?1)",
                params![now],
            )
            .unwrap();

        let act = s.today_activity(now - 3_600_000).unwrap();
        assert_eq!(act.new_sessions, 1);
        assert_eq!(act.session_titles, vec!["今日会话"]);
        assert_eq!(act.user_messages, 1);
        assert_eq!(act.highlights, 1);
        assert_eq!(act.annotations, 1);
        // A cutoff before everything counts it all.
        let all = s.today_activity(0).unwrap();
        assert_eq!(all.new_sessions, 2);
        assert_eq!(all.user_messages, 2);
    }

    #[test]
    fn stores_and_reads_back_compactions() {
        let (_d, mut s) = store();
        let id = s.create_session("matrix-theory", "s").unwrap();
        s.append_message(&id, "user", "q1", None, None).unwrap();
        s.append_message(&id, "assistant", "a1", None, None).unwrap();
        assert!(s.latest_compaction(&id).unwrap().is_none());
        s.append_compaction(&id, 0, 1, "分块矩阵的复习", 1).unwrap();
        let c = s.latest_compaction(&id).unwrap().unwrap();
        assert_eq!(c.from_seq, 0);
        assert_eq!(c.to_seq, 1);
        assert_eq!(c.summary, "分块矩阵的复习");
        assert_eq!(c.generation, 1);
        // A second writer that observed the same generation must not commit.
        assert!(s.append_compaction(&id, 0, 1, "过时结果", 1).is_err());
        // newer generation wins
        s.append_compaction(&id, 2, 3, "更近的摘要", 2).unwrap();
        assert_eq!(s.latest_compaction(&id).unwrap().unwrap().summary, "更近的摘要");
    }

    #[test]
    fn messages_after_returns_only_the_tail() {
        let (_d, mut s) = store();
        let id = s.create_session("matrix-theory", "s").unwrap();
        for i in 0..4 {
            s.append_message(&id, "user", &format!("m{i}"), None, None).unwrap();
        }
        let tail = s.messages_after(&id, 1).unwrap();
        assert_eq!(tail.len(), 2);
        assert_eq!(tail[0].seq, 2);
    }

    #[test]
    fn existing_db_with_other_schema_version_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("study.db");
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA user_version = 999;").unwrap();
        }
        let err = match SessionStore::open(path) {
            Err(err) => err,
            Ok(_) => panic!("expected schema version rejection"),
        };
        assert!(err.contains("schema version"), "got: {err}");
    }

    #[test]
    fn caches_a_close_reading_beside_the_translation() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::open(dir.path().join("study.db")).unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);

        let reading = crate::annotation::CloseReading {
            structure: vec!["主干：Y is Z".into()],
            words: Vec::new(),
            translation: "Y 是 Z。".into(),
            writing: crate::annotation::WritingNotes {
                pattern: "Y is Z".into(),
                ..Default::default()
            },
        };
        let key = "abc123";
        store
            .store_annotation(key, "Y is Z.", "Y 是 Z。", "", "m", Some(&reading))
            .unwrap();

        let cached = store.cached_annotation(key).unwrap().expect("cached");
        assert_eq!(cached.translation, "Y 是 Z。");
        assert_eq!(cached.close_reading.as_ref().unwrap().writing.pattern, "Y is Z");

        // a translation-only entry (the pre-v15 rows) reads back with no close reading
        store.store_annotation("old", "old", "旧", "释", "m", None).unwrap();
        let old = store.cached_annotation("old").unwrap().unwrap();
        assert!(old.close_reading.is_none());
    }

    #[test]
    fn a_highlights_answer_and_colour_are_changed_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::open(dir.path().join("study.db")).unwrap();
        let h = crate::highlight::new_highlight(
            "paper-a",
            1,
            None,
            "We propose X.",
            crate::highlight::HighlightRect { x: 0.0, y: 0.0, width: 0.5, height: 0.02 },
            "yellow",
            10,
        )
        .unwrap();
        store.insert_highlight(&h).unwrap();
        assert!(store.update_highlight_answer(&h.id, "为什么", " 因为 X。 ").unwrap());
        assert!(store.update_highlight_color(&h.id, "blue").unwrap());
        let got = &store.list_highlights("paper-a", None).unwrap()[0];
        assert_eq!((got.question.as_str(), got.answer.as_str(), got.color.as_str()), ("为什么", "因为 X。", "blue"));
        let on_page = &store.list_highlights("paper-a", Some(1)).unwrap()[0];
        assert_eq!(on_page.answer, "因为 X。");
        // Saved with the answer in the first place: it is listed back too.
        let mut saved = h.clone();
        crate::highlight::set_answer(&mut saved, "q2", "a2").unwrap();
        store.insert_highlight(&saved).unwrap();
        assert_eq!(store.list_highlights("paper-a", None).unwrap()[0].answer, "a2");
        // A follow-up answer filed without restating the question keeps the question.
        store.update_highlight_answer(&saved.id, "", "a3").unwrap();
        assert_eq!(store.list_highlights("paper-a", None).unwrap()[0].question, "q2");
        assert!(!store.update_highlight_answer("nope", "q", "a").unwrap());
        assert!(!store.update_highlight_color("nope", "red").unwrap());
    }

    #[test]
    fn keeps_a_close_reading_with_its_highlight() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::open(dir.path().join("study.db")).unwrap();
        let mut highlight = crate::highlight::new_highlight(
            "paper-a",
            3,
            None,
            "We propose X, in which Y.",
            crate::highlight::HighlightRect { x: 0.0, y: 0.0, width: 0.4, height: 0.02 },
            "yellow",
            20,
        )
        .unwrap();
        crate::highlight::set_close_reading(
            &mut highlight,
            &crate::annotation::CloseReading {
                structure: vec!["主干：We propose X".into()],
                words: Vec::new(),
                translation: "我们提出 X。".into(),
                writing: crate::annotation::WritingNotes::default(),
            },
        );
        store.insert_highlight(&highlight).unwrap();

        let listed = store.list_highlights("paper-a", Some(3)).unwrap();
        let reading = listed[0].close_reading.as_ref().expect("close reading saved with the highlight");
        assert_eq!(reading.structure, vec!["主干：We propose X"]);

        // attaching the annotation later must not wipe the reading or the question
        store.update_highlight_answer(&highlight.id, "为何？", "因为 X。").unwrap();
        store.update_highlight_annotation(&highlight.id, "译文", "解释", "").unwrap();
        assert_eq!(store.list_highlights("paper-a", Some(3)).unwrap()[0].question, "为何？");
        let after = store.list_highlights("paper-a", None).unwrap();
        assert!(after[0].close_reading.is_some());
    }

    #[test]
    fn stores_lists_and_updates_highlights_per_page() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::open(dir.path().join("study.db")).unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);

        let rect = crate::highlight::HighlightRect {
            x: 0.1,
            y: 0.2,
            width: 0.3,
            height: 0.05,
        };
        let first = crate::highlight::new_highlight(
            "paper-a",
            2,
            Some("1.1".into()),
            "first passage",
            rect,
            "yellow",
            10,
        )
        .unwrap();
        let second = crate::highlight::new_highlight(
            "paper-a",
            1,
            None,
            "second passage",
            rect,
            "blue",
            11,
        )
        .unwrap();
        let other = crate::highlight::new_highlight(
            "paper-b",
            1,
            None,
            "other paper",
            rect,
            "pink",
            12,
        )
        .unwrap();
        for h in [&first, &second, &other] {
            store.insert_highlight(h).unwrap();
        }

        let all = store.list_highlights("paper-a", None).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].pdf_page, 1);
        assert_eq!(all[1].text, "first passage");

        let page_two = store.list_highlights("paper-a", Some(2)).unwrap();
        assert_eq!(page_two.len(), 1);
        assert_eq!(page_two[0].section.as_deref(), Some("1.1"));

        assert!(store.update_highlight_note(&first.id, "重点").unwrap());
        let reread = store.list_highlights("paper-a", Some(2)).unwrap();
        assert_eq!(reread[0].note, "重点");

        assert!(store.delete_highlight(&second.id).unwrap());
        assert!(!store.delete_highlight("missing").unwrap());
        assert_eq!(store.list_highlights("paper-a", None).unwrap().len(), 1);
        assert_eq!(store.list_highlights("paper-b", None).unwrap().len(), 1);
    }

    fn stores_and_lists_derivations_per_course() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::open(dir.path().join("study.db")).unwrap();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);

        let record = Derivation {
            id: "d-1".into(),
            course_id: "demo".into(),
            episode_id: "p01".into(),
            video_time: 12.5,
            section: Some("0.2".into()),
            pdf_page: Some(4),
            image_path: "data/derivations/d-1.png".into(),
            image_fingerprint: "abc".into(),
            title: "切比雪夫".into(),
            summary: "推导".into(),
            steps: vec![DerivationStep {
                text: "用马尔可夫".into(),
                latex: "P\\le 1".into(),
            }],
            symbols: vec![DerivationSymbol {
                name: "\\mu".into(),
                meaning: "期望".into(),
            }],
            result: "ok".into(),
            confidence: "high".into(),
            model: "m".into(),
            created_at: 1,
            kind: "derivation".into(),
        };
        store.insert_derivation(&record).unwrap();

        let listed = store.list_derivations("demo", 10).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].steps.len(), 1);
        assert_eq!(listed[0].symbols[0].name, "\\mu");
        assert_eq!(listed[0].section.as_deref(), Some("0.2"));

        assert!(store.list_derivations("other", 10).unwrap().is_empty());
        let found = store.find_derivation_by_fingerprint("demo", "abc").unwrap();
        assert_eq!(found.unwrap().id, "d-1");
        assert!(store.find_derivation_by_fingerprint("demo", "zzz").unwrap().is_none());

        assert!(store.delete_derivation("d-1").unwrap());
        assert!(store.list_derivations("demo", 10).unwrap().is_empty());
        assert!(!store.delete_derivation("d-1").unwrap());
    }

    // ── 英语学习知识库 ─────────────────────────────────────────────────────
    fn new_reading(course: &str, page: i64, sentence: &str, translation: &str, pattern: &str) -> crate::reading::NewReading {
        crate::reading::NewReading {
            source: crate::reading::ReadingSource {
                course_id: course.into(),
                pdf_page: page,
                section: Some("III".into()),
                context: "Before. After.".into(),
            },
            sentence: sentence.into(),
            reading: crate::annotation::CloseReading {
                structure: vec!["主干：X".into()],
                words: vec![crate::annotation::HardWord { w: "hybrid".into(), pos: "term".into(), meaning: "混合的".into(), ..Default::default() }],
                translation: translation.into(),
                writing: crate::annotation::WritingNotes {
                    technique: "先亮主张".into(),
                    pattern: pattern.into(),
                    rewrite: String::new(),
                    tip: String::new(),
                },
            },
            model: "deepseek".into(),
        }
    }

    #[test]
    fn studio_task_checkpoints_roundtrip_filter_and_delete() {
        let (_dir, store) = store();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        let task = crate::studio::StudioTask {
            id: "t1".into(),
            kind: "report".into(),
            mode: "closeReading".into(),
            question: "生成综述报告".into(),
            source_ids: vec!["p1".into(), "p2".into()],
            notebook_id: "nb1".into(),
            status: "running".into(),
            error: String::new(),
            created_at: 100,
            updated_at: 100,
        };
        store.upsert_studio_task(&task).unwrap();
        // 同 ID 重复发起：覆盖为最新状态
        let mut again = task.clone();
        again.status = "failed".into();
        again.error = "上游 500".into();
        again.updated_at = 200;
        store.upsert_studio_task(&again).unwrap();

        let all = store.studio_tasks(None).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].status, "failed");
        assert_eq!(all[0].error, "上游 500");
        assert_eq!(all[0].source_ids, vec!["p1".to_string(), "p2".to_string()]);

        // 恢复视图只收 running/failed
        assert_eq!(store.studio_tasks(Some(&["running", "failed"])).unwrap().len(), 1);
        assert_eq!(store.studio_tasks(Some(&["completed"])).unwrap().len(), 0);
        store.set_studio_task_status("t1", "completed", "").unwrap();
        assert_eq!(store.studio_tasks(Some(&["running", "failed"])).unwrap().len(), 0);
        assert!(store.delete_studio_task("t1").unwrap());
        assert!(store.studio_tasks(None).unwrap().is_empty());
        assert!(!store.delete_studio_task("t1").unwrap());
    }

    #[test]
    fn readings_are_filed_once_per_paper_and_sentence() {
        let (_dir, store) = store();
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        let first = store.upsert_reading(&new_reading("p1", 3, "We propose X.", "我们提出 X。", "We propose X")).unwrap();
        assert_eq!(first.id, 1);
        assert_eq!(first.pattern, "We propose X");
        assert_eq!(first.model, "deepseek");
        assert!(first.created_at > 0);
        std::thread::sleep(std::time::Duration::from_millis(3));
        // The same sentence picked again, this time with a line break inside it
        // (the PDF text layer does that): the card is replaced in place.
        let again = store.upsert_reading(&new_reading("p1", 3, "We\npropose X.", "我们提出了 X。", "We propose X")).unwrap();
        assert_eq!(again.id, first.id);
        assert_eq!(again.created_at, first.created_at);
        assert!(again.updated_at > first.updated_at);
        assert_eq!(again.sentence, "We propose X.");
        assert_eq!(again.reading.translation, "我们提出了 X。");
        assert_eq!(store.list_readings(None, None).unwrap().len(), 1);
        // Another paper may file the very same sentence.
        let other = store.upsert_reading(&new_reading("p2", 5, "We propose X.", "", "We propose X")).unwrap();
        assert_ne!(other.id, first.id);
        assert_eq!(store.list_readings(None, None).unwrap().len(), 2);
    }

    #[test]
    fn update_reading_rewrites_the_words_and_keeps_the_sentence_and_its_place() {
        let (_dir, store) = store();
        let card = store.upsert_reading(&new_reading("p1", 3, "We propose X.", "我们提出 X。", "We propose X")).unwrap();
        let mut reading = card.reading.clone();
        reading.words[0].phonetic = "/ˈhaɪbrɪd/".into();
        store.update_reading(card.id, &reading).unwrap();
        let got = &store.list_readings(None, None).unwrap()[0];
        assert_eq!(got.reading.words[0].phonetic, "/ˈhaɪbrɪd/");
        assert_eq!(got.sentence, "We propose X.");
        assert_eq!(got.updated_at, card.updated_at, "a backfill is not a new reading");
        assert_eq!(got.reading.translation, "我们提出 X。");
        assert_eq!(store.list_readings(None, Some("hybrid")).unwrap().len(), 1, "search still finds the words");
        assert!(store.update_reading(999, &reading).is_err(), "no such card");
    }

    #[test]
    fn readings_list_by_paper_or_everything_newest_first() {
        let (_dir, store) = store();
        store.upsert_reading(&new_reading("p1", 3, "A a.", "甲", "X")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
        store.upsert_reading(&new_reading("p2", 4, "B b.", "乙", "Y")).unwrap();
        let all = store.list_readings(None, None).unwrap();
        assert_eq!(all.iter().map(|c| c.sentence.as_str()).collect::<Vec<_>>(), vec!["B b.", "A a."]);
        let mine = store.list_readings(Some("p1"), None).unwrap();
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].course_id, "p1");
        assert_eq!(mine[0].section.as_deref(), Some("III"));
        assert_eq!(mine[0].context, "Before. After.");
    }

    #[test]
    fn readings_search_hits_translation_words_and_pattern_in_both_languages() {
        let (_dir, store) = store();
        let mut a = new_reading("p1", 3, "We propose a hybrid controller.", "我们提出一种混合控制器", "We propose X");
        a.reading.words[0] = crate::annotation::HardWord { w: "hybrid".into(), pos: "term".into(), meaning: "混合的".into(), ..Default::default() };
        let mut b = new_reading("p1", 4, "The error decays.", "定理保证误差衰减", "X guarantees that Y");
        b.reading.words[0] = crate::annotation::HardWord { w: "decays".into(), pos: "v.".into(), meaning: "衰减".into(), ..Default::default() };
        store.upsert_reading(&a).unwrap();
        store.upsert_reading(&b).unwrap();
        let hit = |q: &str| {
            store.list_readings(Some("p1"), Some(q)).unwrap().iter().map(|c| c.sentence.clone()).collect::<Vec<_>>()
        };
        assert_eq!(hit("控制器"), vec!["We propose a hybrid controller."], "translation (CJK bigram)");
        assert_eq!(hit("误差"), vec!["The error decays."]);
        assert_eq!(hit("HYBRID"), vec!["We propose a hybrid controller."], "term, case-insensitive");
        assert_eq!(hit("guarantees"), vec!["The error decays."], "pattern");
        assert_eq!(hit("衰减"), vec!["The error decays."], "word gloss");
        assert_eq!(hit("控制器 decays").len(), 2, "terms are OR-ed");
        assert_eq!(hit("   ").len(), 2, "a blank query lists everything");
        assert_eq!(hit("zzz").len(), 0);
        assert!(store.list_readings(Some("other"), Some("hybrid")).unwrap().is_empty(), "scoped to the paper");
    }

    #[test]
    fn readings_delete_takes_the_search_hit_with_it() {
        let (_dir, store) = store();
        let card = store.upsert_reading(&new_reading("p1", 3, "We propose X.", "我们提出", "We propose X")).unwrap();
        assert!(store.delete_reading(card.id).unwrap());
        assert!(!store.delete_reading(card.id).unwrap());
        assert!(store.list_readings(None, None).unwrap().is_empty());
        assert!(store.list_readings(None, Some("我们")).unwrap().is_empty());
        let fts: i64 = store.conn().query_row("SELECT COUNT(*) FROM readings_fts", [], |r| r.get(0)).unwrap();
        assert_eq!(fts, 0);
    }

    #[test]
    fn readings_reject_broken_cards() {
        let (_dir, store) = store();
        let err = store.upsert_reading(&new_reading("", 3, "We propose X.", "t", "X")).unwrap_err();
        assert_eq!(err, "精读卡片缺少论文");
        let err = store.upsert_reading(&new_reading("p1", 0, "We propose X.", "t", "X")).unwrap_err();
        assert_eq!(err, "页码从 1 开始");
        let row: i64 = store.conn().query_row("SELECT COUNT(*) FROM readings", [], |r| r.get(0)).unwrap();
        assert_eq!(row, 0);
    }

    fn paper_meta(source_id: &str) -> crate::paper_meta::PaperMeta {
        crate::paper_meta::PaperMeta {
            source_id: source_id.into(),
            title: "Mobile Network Control with a World Model".into(),
            authors: "Bouton; Mittsioni; Lindstahl; Jeong (Ericsson Research)".into(),
            year: "2026".into(),
            abstract_text: "The increasing complexity of mobile networks necessitates intelligent control.".into(),
            updated_at: 1_760_000_000,
        }
    }

    #[test]
    fn paper_meta_roundtrip_upsert_and_list() {
        let (_dir, store) = store();
        assert!(store.paper_meta("p1").unwrap().is_none());

        store.save_paper_meta(&paper_meta("p1")).unwrap();
        store.save_paper_meta(&paper_meta("p2")).unwrap();
        let got = store.paper_meta("p1").unwrap().unwrap();
        assert_eq!(got.title, "Mobile Network Control with a World Model");
        assert_eq!(got.authors, "Bouton; Mittsioni; Lindstahl; Jeong (Ericsson Research)");
        assert_eq!(got.year, "2026");

        // upsert overwrites in place (no duplicate rows)
        let mut updated = paper_meta("p1");
        updated.abstract_text = "Revised abstract.".into();
        updated.updated_at = 1_760_000_100;
        store.save_paper_meta(&updated).unwrap();
        let got = store.paper_meta("p1").unwrap().unwrap();
        assert_eq!(got.abstract_text, "Revised abstract.");
        let rows: i64 = store.conn().query_row("SELECT COUNT(*) FROM paper_meta", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 2);

        // batch lookup in caller order, missing ids skipped
        let listed = store.paper_meta_list(&["p2", "missing", "p1"]).unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].source_id, "p2");
        assert_eq!(listed[1].source_id, "p1");
    }
}

fn decode_steps(json: String) -> Vec<DerivationStep> {
    serde_json::from_str(&json).unwrap_or_default()
}

fn decode_symbols(json: String) -> Vec<DerivationSymbol> {
    serde_json::from_str(&json).unwrap_or_default()
}

