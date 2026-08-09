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
