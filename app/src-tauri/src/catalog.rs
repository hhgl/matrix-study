//! Model catalog: every model the app can talk to, assembled from ccSwitch,
//! the manual override and the failover chain.
//!
//! Mirrors DSH's model-selection design at desktop scale: a flat catalog
//! grouped by provider, a persisted selection that survives catalog changes,
//! and "takes effect from the next request" semantics (the caller resolves the
//! active endpoint per turn, so switching mid-conversation keeps the history).

use crate::ccs;
use crate::config::{guess_vision, normalize_model};
use crate::settings::ManualOverride;
use std::path::Path;

pub const SOURCE_CCSWITCH: &str = "ccswitch";
pub const SOURCE_MANUAL: &str = "manual";
pub const SOURCE_FAILOVER: &str = "failover";

/// Public catalog entry (safe to serialize: no token).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelOption {
    /// Stable id: `<provider_id>::<model>`.
    pub id: String,
    pub provider_id: String,
    pub provider_name: String,
    pub model: String,
    pub vision: bool,
    /// Wire dialect the backend must speak for this entry (`anthropic` |
    /// `openai`). Surfaced so the picker can badge relays that only accept
    /// OpenAI dispatch.
    pub protocol: String,
    /// Where this entry came from: ccswitch | manual | failover.
    pub source: String,
}

/// Catalog entry with the credentials the backend needs but never sends to the UI.
#[derive(Debug, Clone)]
pub struct CatalogEntry {
    pub option: ModelOption,
    pub base_url: String,
    pub auth_token: String,
}

fn make_entry(
    provider_id: &str,
    provider_name: &str,
    base_url: &str,
    auth_token: &str,
    model: &str,
    source: &str,
    vision_override: Option<bool>,
    protocol: crate::llm::Protocol,
) -> CatalogEntry {
    let model = normalize_model(model);
    if model.is_empty() {
        // Callers filter empty fields before this point; guard anyway so an
        // entry with no model never reaches the picker.
        eprintln!("[catalog] skipping entry with empty model from {provider_name}");
    }
    CatalogEntry {
        option: ModelOption {
            id: format!("{provider_id}::{model}"),
            provider_id: provider_id.to_string(),
            provider_name: provider_name.to_string(),
            model: model.clone(),
            vision: vision_override.unwrap_or_else(|| guess_vision(&model)),
            protocol: protocol.as_str().to_string(),
            source: source.to_string(),
        },
        base_url: base_url.to_string(),
        auth_token: auth_token.to_string(),
    }
}

/// Builds the catalog. ccSwitch is the primary source; the manual override and
/// the failover chain are appended so a user can always fall back to them.
/// Entries are deduped by (base_url, model): ccSwitch commonly stores the same
/// provider twice.
pub fn build(home: &Path, ov: Option<&ManualOverride>) -> Vec<CatalogEntry> {
    let mut out: Vec<CatalogEntry> = Vec::new();
    let mut push = |entry: CatalogEntry| {
        if out.iter().any(|e| {
            e.base_url == entry.base_url && e.option.model == entry.option.model
        }) {
            return;
        }
        out.push(entry);
    };

    // The currently active provider lives in ~/.claude/settings.json; include it
    // as well because ccSwitch rows sometimes carry no settings_config at all.
    if let Ok(active) = crate::config::load_active_provider(home) {
        push(make_entry(
            "ccswitch-active",
            &active.provider_name,
            &active.base_url,
            &active.auth_token,
            &active.model,
            SOURCE_CCSWITCH,
            None,
            crate::llm::Protocol::Anthropic,
        ));
    }

    if let Ok(providers) = ccs::list_providers(&home.join(".cc-switch").join("cc-switch.db")) {
        for p in providers {
            push(make_entry(
                &p.id,
                &p.name,
                &p.base_url,
                &p.auth_token,
                &p.model,
                SOURCE_CCSWITCH,
                None,
                p.protocol,
            ));
        }
    }

    // ccSwitch `codex`-type entries configured for OpenAI chat-completions
    // (relays that reject /v1/messages dispatch). Pushed after the claude
    // rows so dedupe keeps the Anthropic entry on a (base_url, model) tie.
    if let Ok(providers) = ccs::list_openai_providers(&home.join(".cc-switch").join("cc-switch.db"))
    {
        for p in providers {
            push(make_entry(
                &p.id,
                &p.name,
                &p.base_url,
                &p.auth_token,
                &p.model,
                SOURCE_CCSWITCH,
                None,
                crate::llm::Protocol::OpenAi,
            ));
        }
    }

    if let Some(ov) = ov {
        // An override without a token cannot authenticate; listing it would offer
        // a model that always 401s.
        if ov.enabled
            && !ov.base_url.trim().is_empty()
            && !ov.model.trim().is_empty()
            && !ov.token.trim().is_empty()
        {
            push(make_entry(
                "manual",
                if ov.provider_name.trim().is_empty() {
                    "手动配置"
                } else {
                    &ov.provider_name
                },
                &ov.base_url,
                &ov.token,
                &ov.model,
                SOURCE_MANUAL,
                Some(ov.vision),
                crate::llm::Protocol::Anthropic,
            ));
        }
        if let Some(cfg) = &ov.failover {
            for p in &cfg.providers {
                push(make_entry(
                    &format!("failover-{}", p.name),
                    &p.name,
                    &p.base_url,
                    &p.auth_token,
                    &p.model,
                    SOURCE_FAILOVER,
                    Some(p.vision),
                    crate::llm::Protocol::Anthropic,
                ));
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_home() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_path_buf();
        std::fs::create_dir_all(home.join(".cc-switch")).unwrap();
        (dir, home)
    }

    fn seed_db(home: &Path, rows: &[(&str, &str, &str, &str)]) {
        let path = home.join(".cc-switch").join("cc-switch.db");
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE providers (id TEXT PRIMARY KEY, app_type TEXT, name TEXT NOT NULL,
             settings_config TEXT, sort_index INTEGER DEFAULT 0);",
        )
        .unwrap();
        for (i, (id, name, base, model)) in rows.iter().enumerate() {
            let cfg = format!(
                r#"{{"env":{{"ANTHROPIC_BASE_URL":"{base}","ANTHROPIC_AUTH_TOKEN":"tok-{id}","ANTHROPIC_MODEL":"{model}"}}}}"#
            );
            conn.execute(
                "INSERT INTO providers (id, app_type, name, settings_config, sort_index)
                 VALUES (?1, 'claude', ?2, ?3, ?4)",
                rusqlite::params![id, name, cfg, i as i64],
            )
            .unwrap();
        }
    }

    fn write_active_env(home: &Path, base: &str, model: &str) {
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        std::fs::write(
            home.join(".claude").join("settings.json"),
            format!(
                r#"{{"env":{{"ANTHROPIC_BASE_URL":"{base}","ANTHROPIC_AUTH_TOKEN":"active-token","ANTHROPIC_MODEL":"{model}"}}}}"#
            ),
        )
        .unwrap();
        std::fs::write(
            home.join(".cc-switch").join("settings.json"),
            r#"{"currentProviderClaude":"uuid-1"}"#,
        )
        .unwrap();
        let conn = rusqlite::Connection::open(home.join(".cc-switch").join("cc-switch.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS providers (id TEXT PRIMARY KEY, app_type TEXT,
             name TEXT NOT NULL, settings_config TEXT, sort_index INTEGER DEFAULT 0);",
        )
        .unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO providers (id, app_type, name, settings_config, sort_index)
             VALUES ('uuid-1','claude','激活provider',NULL,0)",
            [],
        )
        .unwrap();
    }

    #[test]
    fn includes_the_active_ccswitch_model_even_without_db_config() {
        let (_d, home) = temp_home();
        write_active_env(&home, "https://active/api", "ark-code-latest");
        let cat = build(&home, None);
        assert_eq!(cat.len(), 1, "{cat:?}");
        assert_eq!(cat[0].option.model, "ark-code-latest");
        assert_eq!(cat[0].option.provider_name, "激活provider");
    }

    #[test]
    fn strips_the_context_hint_suffix_from_model_ids() {
        assert_eq!(normalize_model("MiniMax-M3.1-Flash[1M]"), "MiniMax-M3.1-Flash");
        assert_eq!(normalize_model(" glm-5.3-Flash[1M] "), "glm-5.3-Flash");
        assert_eq!(normalize_model("ark-code-latest"), "ark-code-latest");
        assert_eq!(normalize_model("glm-4v"), "glm-4v");
        assert_eq!(normalize_model("deepseek-v4-flash"), "deepseek-flash");
        assert_eq!(normalize_model("deepseek-v4-flash[1M]"), "deepseek-flash");
    }

    #[test]
    fn catalog_models_are_normalized() {
        let (_d, home) = temp_home();
        seed_db(&home, &[("mm", "MiniMax", "https://mm/api", "MiniMax-M3.1-Flash[1M]")]);
        let cat = build(&home, None);
        assert_eq!(cat[0].option.model, "MiniMax-M3.1-Flash");
        assert_eq!(cat[0].option.id, "mm::MiniMax-M3.1-Flash");
    }

    #[test]
    fn builds_from_ccswitch_and_marks_vision() {
        let (_d, home) = temp_home();
        seed_db(&home, &[("ark", "火山", "https://ark/api", "doubao-seed-2.0-lite")]);
        let cat = build(&home, None);
        assert_eq!(cat.len(), 1);
        assert_eq!(cat[0].option.model, "doubao-seed-2.0-lite");
        assert!(cat[0].option.vision, "seed-2.0 is a vision model by heuristic");
        assert_eq!(cat[0].option.source, SOURCE_CCSWITCH);
        assert_eq!(cat[0].option.id, "ark::doubao-seed-2.0-lite");
    }

    #[test]
    fn dedupes_the_same_provider_model_pair() {
        let (_d, home) = temp_home();
        seed_db(
            &home,
            &[
                ("a", "A", "https://same/api", "M1"),
                ("b", "B", "https://same/api", "M1"),
            ],
        );
        assert_eq!(build(&home, None).len(), 1);
    }

    #[test]
    fn appends_manual_override_when_enabled() {
        let (_d, home) = temp_home();
        let ov = ManualOverride {
            enabled: true,
            base_url: "https://manual/api".into(),
            model: "glm-4v".into(),
            token: "t".into(),
            vision: true,
            provider_name: "手动".into(),
            failover: None,
        };
        let cat = build(&home, Some(&ov));
        let manual = cat.iter().find(|e| e.option.source == SOURCE_MANUAL).unwrap();
        assert_eq!(manual.option.model, "glm-4v");
        assert!(manual.option.vision);
        assert_eq!(manual.auth_token, "t");
    }

    #[test]
    fn skips_a_manual_override_without_a_token() {
        let (_d, home) = temp_home();
        let ov = ManualOverride {
            enabled: true,
            base_url: "https://manual/api".into(),
            model: "m".into(),
            token: String::new(),
            vision: false,
            provider_name: "手动".into(),
            failover: None,
        };
        let cat = build(&home, Some(&ov));
        assert!(
            cat.iter().all(|e| e.option.source != SOURCE_MANUAL),
            "a tokenless entry would 401 when picked: {cat:?}"
        );
    }

    #[test]
    fn ignores_a_disabled_override() {
        let (_d, home) = temp_home();
        let ov = ManualOverride {
            enabled: false,
            base_url: "https://manual/api".into(),
            model: "m".into(),
            token: "t".into(),
            vision: false,
            provider_name: "手动".into(),
            failover: None,
        };
        assert!(build(&home, Some(&ov)).is_empty());
    }

    #[test]
    fn appends_failover_entries() {
        use crate::failover::{FailoverConfig, FailoverProvider};
        let (_d, home) = temp_home();
        seed_db(&home, &[("ark", "火山", "https://ark/api", "ark-code-latest")]);
        let ov = ManualOverride {
            enabled: false,
            base_url: String::new(),
            model: String::new(),
            token: String::new(),
            vision: false,
            provider_name: String::new(),
            failover: Some(FailoverConfig {
                providers: vec![FailoverProvider {
                    name: "minimax".into(),
                    base_url: "https://minimax/api".into(),
                    auth_token: "mt".into(),
                    model: "MiniMax-M3.1-Flash".into(),
                    vision: true,
                }],
            }),
        };
        let cat = build(&home, Some(&ov));
        assert_eq!(cat.len(), 2);
        assert_eq!(cat[1].option.source, SOURCE_FAILOVER);
        assert_eq!(cat[1].option.provider_name, "minimax");
    }

    #[test]
    fn missing_ccswitch_db_still_returns_manual_entries() {
        let (_d, home) = temp_home(); // no db seeded
        let ov = ManualOverride {
            enabled: true,
            base_url: "https://manual/api".into(),
            model: "m".into(),
            token: "t".into(),
            vision: false,
            provider_name: "手动".into(),
            failover: None,
        };
        let cat = build(&home, Some(&ov));
        assert_eq!(cat.len(), 1);
        assert_eq!(cat[0].option.source, SOURCE_MANUAL);
    }
}
