//! Read the active Claude model configuration managed by ccSwitch.
//!
//! ccSwitch writes the active provider's connection info into
//! `~/.claude/settings.json` under `env` (ANTHROPIC_BASE_URL,
//! ANTHROPIC_AUTH_TOKEN, ANTHROPIC_MODEL). The provider display name lives in
//! `~/.cc-switch/cc-switch.db`, keyed by `currentProviderClaude` from
//! `~/.cc-switch/settings.json`.

use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeEnv {
    pub base_url: String,
    pub auth_token: String,
    pub model: String,
}

#[derive(Debug, Deserialize)]
struct ClaudeSettingsFile {
    #[serde(default)]
    env: std::collections::BTreeMap<String, String>,
}

/// Parses the `env` block of a `~/.claude/settings.json`-shaped JSON string
/// and extracts the three Anthropic connection fields. Returns an error if
/// any required field is missing or empty.
pub fn parse_claude_settings(json: &str) -> Result<ClaudeEnv, String> {
    let parsed: ClaudeSettingsFile =
        serde_json::from_str(json).map_err(|e| format!("invalid settings.json: {e}"))?;
    let get = |key: &str| -> Result<String, String> {
        parsed
            .env
            .get(key)
            .filter(|v| !v.trim().is_empty())
            .cloned()
            .ok_or_else(|| format!("missing or empty {key}"))
    };
    Ok(ClaudeEnv {
        base_url: get("ANTHROPIC_BASE_URL")?,
        auth_token: get("ANTHROPIC_AUTH_TOKEN")?,
        model: get("ANTHROPIC_MODEL")?,
    })
}

/// Parses the `env` block of a ccSwitch `settings_config` column.
fn parse_settings_config(cfg: &str) -> Result<ClaudeEnv, String> {
    parse_claude_settings(cfg)
}

/// Reads every provider ccSwitch knows about, with its configured model.
/// Rows without a usable base_url/token/model are skipped (ccSwitch also
/// stores app entries that carry no Anthropic config).
pub fn list_providers(db_path: &Path) -> Result<Vec<ProviderEntry>, String> {
    let conn = rusqlite::Connection::open(db_path)
        .map_err(|e| format!("cannot open {}: {e}", db_path.display()))?;
    let mut stmt = conn
        .prepare(
            "SELECT id, name, settings_config FROM providers
             WHERE app_type IS NULL OR app_type = 'claude'
             ORDER BY sort_index",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        let (id, name, cfg) = row.map_err(|e| e.to_string())?;
        let Some(cfg) = cfg else { continue };
        let Ok(env) = parse_settings_config(&cfg) else { continue };
        out.push(ProviderEntry {
            id,
            name,
            base_url: env.base_url,
            auth_token: env.auth_token,
            model: env.model,
            protocol: crate::llm::Protocol::Anthropic,
        });
    }
    Ok(out)
}

/// Shape of a ccSwitch `codex` row's `settings_config` (OpenAI-style auth plus
/// a TOML config blob).
#[derive(Debug, Deserialize)]
struct CodexConfigFile {
    #[serde(default)]
    auth: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    config: String,
}

/// One `key = "value"` line extracted from the codex TOML blob.
fn toml_string_value(line: &str) -> Option<String> {
    let (k, v) = line.split_once('=')?;
    let v = v.trim();
    let v = v.strip_prefix('"')?;
    let v = v.strip_suffix('"')?;
    let k = k.trim();
    (!v.is_empty() && !k.is_empty()).then(|| v.to_string())
}

/// Parses a ccSwitch `codex` row into a provider entry speaking the OpenAI
/// chat-completions dialect. Rows configured for the OpenAI **Responses**
/// API (`wire_api = "responses"`) are skipped — that is a different endpoint
/// shape our client does not speak.
pub fn parse_codex_provider(id: &str, name: &str, cfg: &str) -> Option<ProviderEntry> {
    let parsed: CodexConfigFile = serde_json::from_str(cfg).ok()?;
    let auth_token = parsed
        .auth
        .get("OPENAI_API_KEY")
        .filter(|t| !t.trim().is_empty())
        .cloned()?;
    let mut wire_api = String::new();
    let mut base_url = String::new();
    let mut model = String::new();
    let mut in_provider_section = false;
    for line in parsed.config.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_provider_section = line.starts_with("[model_providers.");
            continue;
        }
        if let Some(v) = toml_string_value(line) {
            let key = line.split('=').next()?.trim();
            match key {
                "wire_api" => wire_api = v,
                "base_url" if in_provider_section && base_url.is_empty() => base_url = v,
                "model" if model.is_empty() => model = v,
                _ => {}
            }
        }
    }
    if wire_api == "responses" || base_url.is_empty() || model.is_empty() {
        return None;
    }
    Some(ProviderEntry {
        id: id.to_string(),
        name: name.to_string(),
        base_url,
        auth_token,
        model,
        protocol: crate::llm::Protocol::OpenAi,
    })
}

/// Reads every ccSwitch `codex`-type provider usable as an OpenAI
/// chat-completions endpoint. Entries configured for the Responses API or
/// without auth/model are skipped.
pub fn list_openai_providers(db_path: &Path) -> Result<Vec<ProviderEntry>, String> {
    let conn = rusqlite::Connection::open(db_path)
        .map_err(|e| format!("cannot open {}: {e}", db_path.display()))?;
    let mut stmt = conn
        .prepare(
            "SELECT id, name, settings_config FROM providers
             WHERE app_type = 'codex'
             ORDER BY sort_index",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        let (id, name, cfg) = row.map_err(|e| e.to_string())?;
        let Some(cfg) = cfg else { continue };
        if let Some(entry) = parse_codex_provider(&id, &name, &cfg) {
            out.push(entry);
        }
    }
    Ok(out)
}

/// A provider row usable as a chat endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderEntry {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub auth_token: String,
    pub model: String,
    /// `Anthropic` for `claude` rows; `OpenAi` for usable `codex` rows.
    pub protocol: crate::llm::Protocol,
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r#"{
        "env": {
            "ANTHROPIC_BASE_URL": "https://ark.cn-beijing.volces.com/api/coding",
            "ANTHROPIC_AUTH_TOKEN": "abc-123",
            "ANTHROPIC_MODEL": "ark-code-latest",
            "UNRELATED": "ignored"
        }
    }"#;

    #[test]
    fn extracts_anthropic_fields_from_env() {
        let env = parse_claude_settings(VALID).expect("parse");
        assert_eq!(env.base_url, "https://ark.cn-beijing.volces.com/api/coding");
        assert_eq!(env.auth_token, "abc-123");
        assert_eq!(env.model, "ark-code-latest");
    }

    #[test]
    fn ignores_extra_fields_and_keys() {
        let env = parse_claude_settings(VALID).unwrap();
        // No field for UNRELATED; just ensure parsing succeeds and model set.
        assert_eq!(env.model, "ark-code-latest");
    }

    fn fake_db(dir: &Path, rows: &[(&str, &str, Option<&str>)]) -> std::path::PathBuf {
        let path = dir.join("cc-switch.db");
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE providers (id TEXT PRIMARY KEY, app_type TEXT, name TEXT NOT NULL,
             settings_config TEXT, sort_index INTEGER DEFAULT 0);",
        )
        .unwrap();
        for (i, (id, name, cfg)) in rows.iter().enumerate() {
            conn.execute(
                "INSERT INTO providers (id, app_type, name, settings_config, sort_index)
                 VALUES (?1, 'claude', ?2, ?3, ?4)",
                rusqlite::params![id, name, cfg, i as i64],
            )
            .unwrap();
        }
        path
    }

    const CFG_A: &str = r#"{"env":{"ANTHROPIC_BASE_URL":"https://a/api","ANTHROPIC_AUTH_TOKEN":"ta","ANTHROPIC_MODEL":"Model-A"}}"#;
    const CFG_B: &str = r#"{"env":{"ANTHROPIC_BASE_URL":"https://b/api","ANTHROPIC_AUTH_TOKEN":"tb","ANTHROPIC_MODEL":"Model-B"}}"#;

    #[test]
    fn lists_providers_with_usable_config() {
        let dir = tempfile::tempdir().unwrap();
        let db = fake_db(
            dir.path(),
            &[
                ("id-a", "Provider A", Some(CFG_A)),
                ("id-empty", "No Config", None),
                ("id-bad", "Bad Config", Some("{not json")),
                ("id-b", "Provider B", Some(CFG_B)),
            ],
        );
        let entries = list_providers(&db).unwrap();
        assert_eq!(entries.len(), 2, "only usable rows: {entries:?}");
        assert_eq!(entries[0].model, "Model-A");
        assert_eq!(entries[1].name, "Provider B");
        assert_eq!(entries[1].auth_token, "tb");
    }

    #[test]
    fn list_providers_skips_rows_missing_the_model() {
        let dir = tempfile::tempdir().unwrap();
        let no_model = r#"{"env":{"ANTHROPIC_BASE_URL":"https://c/api","ANTHROPIC_AUTH_TOKEN":"tc"}}"#;
        let db = fake_db(dir.path(), &[("id-c", "No Model", Some(no_model))]);
        assert!(list_providers(&db).unwrap().is_empty());
    }

    #[test]
    fn list_providers_errors_when_db_missing() {
        let dir = tempfile::tempdir().unwrap();
        assert!(list_providers(&dir.path().join("nope.db")).is_err());
    }

    #[test]
    fn errors_when_env_block_missing() {
        let err = parse_claude_settings(r#"{"other": 1}"#).unwrap_err();
        assert!(err.contains("ANTHROPIC_BASE_URL"));
    }

    #[test]
    fn errors_when_a_required_field_is_empty() {
        let json = r#"{"env": {
            "ANTHROPIC_BASE_URL": "https://x",
            "ANTHROPIC_AUTH_TOKEN": "   ",
            "ANTHROPIC_MODEL": "m"
        }}"#;
        let err = parse_claude_settings(json).unwrap_err();
        assert!(err.contains("ANTHROPIC_AUTH_TOKEN"));
    }

    #[test]
    fn errors_on_malformed_json() {
        let err = parse_claude_settings("{ not json").unwrap_err();
        assert!(err.starts_with("invalid settings.json:"));
    }

    #[test]
    fn extracts_current_claude_provider_uuid() {
        let json = r#"{
            "language": "zh",
            "currentProviderClaude": "6fe682bc-aac6-4a74-9bc6-4a292de1d2da",
            "currentProviderCodex": "other-uuid"
        }"#;
        assert_eq!(
            parse_current_provider(json).unwrap(),
            "6fe682bc-aac6-4a74-9bc6-4a292de1d2da"
        );
    }

    #[test]
    fn errors_when_current_provider_missing() {
        let err = parse_current_provider(r#"{"language":"zh"}"#).unwrap_err();
        assert!(err.contains("currentProviderClaude"));
    }

    #[test]
    fn looks_up_provider_name_from_ccs_db() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let path = tmp.path();
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE providers (
                id TEXT NOT NULL, app_type TEXT NOT NULL, name TEXT NOT NULL,
                settings_config TEXT NOT NULL, website_url TEXT, category TEXT,
                created_at INTEGER, sort_index INTEGER, notes TEXT, icon TEXT,
                icon_color TEXT, meta TEXT NOT NULL DEFAULT '{}',
                is_current BOOLEAN NOT NULL DEFAULT 0, in_failover_queue BOOLEAN NOT NULL DEFAULT 0,
                cost_multiplier TEXT NOT NULL DEFAULT '1.0', limit_daily_usd TEXT,
                limit_monthly_usd TEXT, provider_type TEXT,
                PRIMARY KEY (id, app_type)
            );
            INSERT INTO providers (id, app_type, name, settings_config, is_current)
                VALUES ('uuid-1', 'claude', 'volark-coding', '{}', 1);
            INSERT INTO providers (id, app_type, name, settings_config, is_current)
                VALUES ('uuid-2', 'codex', 'should-not-match', '{}', 1);",
        )
        .unwrap();
        drop(conn);

        let name = provider_name(path, "uuid-1").unwrap();
        assert_eq!(name, "volark-coding");
    }

    #[test]
    fn provider_name_errors_when_not_found() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let path = tmp.path();
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE providers (
                id TEXT, app_type TEXT, name TEXT, settings_config TEXT,
                website_url TEXT, category TEXT, created_at INTEGER,
                sort_index INTEGER, notes TEXT, icon TEXT, icon_color TEXT,
                meta TEXT DEFAULT '{}', is_current INTEGER DEFAULT 0,
                in_failover_queue INTEGER DEFAULT 0, cost_multiplier DEFAULT '1.0',
                limit_daily_usd TEXT, limit_monthly_usd TEXT, provider_type TEXT
            );",
        )
        .unwrap();
        drop(conn);
        let err = provider_name(path, "missing").unwrap_err();
        assert!(err.contains("no claude provider"));
    }

    // ---------- codex (OpenAI dialect) providers ----------

    const CODEX_CHAT: &str = r#"{
        "auth": {"OPENAI_API_KEY": "sk-codex-token"},
        "config": "model = \"gpt-6.3-astra\"\n\n[model_providers.timicc]\nname = \"timicc\"\nbase_url = \"https://timicc.com/v1\"\nwire_api = \"chat\"\n"
    }"#;

    const CODEX_RESPONSES: &str = r#"{
        "auth": {"OPENAI_API_KEY": "sk-x"},
        "config": "model = \"glm-5.1\"\n[model_providers.deep]\nbase_url = \"https://open.bigmodel.cn/api/coding/paas/v4\"\nwire_api = \"responses\"\n"
    }"#;

    #[test]
    fn parses_chat_wire_codex_provider_as_openai() {
        let e = parse_codex_provider("54e12021", "timicc", CODEX_CHAT).expect("chat row parses");
        assert_eq!(e.base_url, "https://timicc.com/v1");
        assert_eq!(e.model, "gpt-6.3-astra");
        assert_eq!(e.auth_token, "sk-codex-token");
        assert_eq!(e.protocol, crate::llm::Protocol::OpenAi);
        assert_eq!(e.name, "timicc");
    }

    #[test]
    fn skips_responses_wire_and_incomplete_codex_rows() {
        // Responses API is a different endpoint shape — not usable.
        assert!(parse_codex_provider("id", "deep", CODEX_RESPONSES).is_none());
        // Missing auth key.
        let no_auth = r#"{"config":"model = \"m\"\n[model_providers.x]\nbase_url = \"https://h\"\nwire_api = \"chat\"\n"}"#;
        assert!(parse_codex_provider("id", "n", no_auth).is_none());
        // Missing model in the TOML blob.
        let no_model = r#"{"auth":{"OPENAI_API_KEY":"k"},"config":"[model_providers.x]\nbase_url = \"https://h\"\nwire_api = \"chat\"\n"}"#;
        assert!(parse_codex_provider("id", "n", no_model).is_none());
        // Not JSON at all.
        assert!(parse_codex_provider("id", "n", "{oops").is_none());
    }

    #[test]
    fn list_openai_providers_reads_codex_rows_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cc-switch.db");
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE providers (id TEXT PRIMARY KEY, app_type TEXT, name TEXT NOT NULL,
             settings_config TEXT, sort_index INTEGER DEFAULT 0);",
        )
        .unwrap();
        for (i, (id, app, name, cfg)) in [
            ("c1", "codex", "timicc", CODEX_CHAT),
            ("r1", "codex", "responses-only", CODEX_RESPONSES),
            ("cl", "claude", "claude-side", CFG_A),
        ]
        .iter()
        .enumerate()
        {
            conn.execute(
                "INSERT INTO providers (id, app_type, name, settings_config, sort_index)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![id, app, name, cfg, i as i64],
            )
            .unwrap();
        }
        drop(conn);
        let out = list_openai_providers(&path).unwrap();
        assert_eq!(out.len(), 1, "only the chat-wire codex row qualifies");
        assert_eq!(out[0].id, "c1");
        assert_eq!(out[0].model, "gpt-6.3-astra");
    }
}

/// Parses `~/.cc-switch/settings.json` and returns the active Claude provider
/// UUID (`currentProviderClaude`).
pub fn parse_current_provider(json: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct SwitchFile {
        #[serde(rename = "currentProviderClaude")]
        current_provider_claude: Option<String>,
    }
    let parsed: SwitchFile =
        serde_json::from_str(json).map_err(|e| format!("invalid cc-switch settings.json: {e}"))?;
    parsed
        .current_provider_claude
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "missing or empty currentProviderClaude".to_string())
}

/// Looks up the display name of the Claude provider with the given UUID from a
/// cc-switch SQLite database.
pub fn provider_name(db_path: &Path, provider_id: &str) -> Result<String, String> {
    let conn = rusqlite::Connection::open(db_path)
        .map_err(|e| format!("cannot open cc-switch.db: {e}"))?;
    let result = conn.query_row(
        "SELECT name FROM providers WHERE id = ?1 AND app_type = 'claude'",
        rusqlite::params![provider_id],
        |row| row.get::<_, String>(0),
    );
    match result {
        Ok(name) if !name.trim().is_empty() => Ok(name),
        Ok(_) => Err(format!(
            "claude provider {provider_id} has an empty display name"
        )),
        Err(rusqlite::Error::QueryReturnedNoRows) => {
            Err(format!("no claude provider found for id {provider_id}"))
        }
        Err(e) => Err(format!("cc-switch.db query failed: {e}")),
    }
}
