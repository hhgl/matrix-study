//! Combine ccSwitch settings into the active LLM configuration, and provide
//! a vision-capability heuristic.

use crate::ccs;
use crate::settings::ManualOverride;
use std::path::Path;

/// Full active provider info. `auth_token` is retained for backend calls and is
/// never serialized to the frontend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveProvider {
    pub provider_name: String,
    pub base_url: String,
    pub model: String,
    pub auth_token: String,
    /// Wire dialect this provider speaks (Anthropic unless the catalog says
    /// otherwise — e.g. a relay that only accepts OpenAI dispatch).
    pub protocol: crate::llm::Protocol,
}

/// The LLM config surfaced to the frontend (no token).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmConfig {
    pub provider_name: String,
    pub base_url: String,
    pub model: String,
    pub has_token: bool,
    pub vision: bool,
}

impl ActiveProvider {
    pub fn to_public(&self, manual_vision: Option<bool>) -> LlmConfig {
        LlmConfig {
            provider_name: self.provider_name.clone(),
            base_url: self.base_url.clone(),
            model: self.model.clone(),
            has_token: !self.auth_token.is_empty(),
            vision: manual_vision.unwrap_or_else(|| guess_vision(&self.model)),
        }
    }
}

/// Reads the active Claude provider from a home directory layout:
///   `<home>/.claude/settings.json`
///   `<home>/.cc-switch/settings.json`
///   `<home>/.cc-switch/cc-switch.db`
pub fn load_active_provider(home: &Path) -> Result<ActiveProvider, String> {
    let claude_settings = home.join(".claude").join("settings.json");
    let ccs_settings = home.join(".cc-switch").join("settings.json");
    let ccs_db = home.join(".cc-switch").join("cc-switch.db");

    let claude_json = std::fs::read_to_string(&claude_settings)
        .map_err(|e| format!("cannot read {}: {e}", claude_settings.display()))?;
    let env = ccs::parse_claude_settings(&claude_json)?;

    let ccs_json = std::fs::read_to_string(&ccs_settings)
        .map_err(|e| format!("cannot read {}: {e}", ccs_settings.display()))?;
    let provider_id = ccs::parse_current_provider(&ccs_json)?;

    let name = ccs::provider_name(&ccs_db, &provider_id)?;

    Ok(ActiveProvider {
        provider_name: name,
        base_url: env.base_url,
        model: normalize_model(&env.model),
        auth_token: env.auth_token,
        protocol: crate::llm::Protocol::Anthropic,
    })
}

/// Resolves the effective provider: if an enabled manual override is given, it
/// replaces the ccSwitch provider's base_url/model/name; an empty override
/// token falls back to the ccSwitch token (so users can point at a different
/// endpoint without re-entering a key).
pub fn resolve_provider(ccswitch: ActiveProvider, ov: Option<ManualOverride>) -> ActiveProvider {
    let Some(ov) = ov else {
        return ccswitch;
    };
    if !ov.enabled || ov.base_url.trim().is_empty() || ov.model.trim().is_empty() {
        return ccswitch;
    }
    let same_endpoint = ov.base_url.trim().trim_end_matches('/')
        == ccswitch.base_url.trim().trim_end_matches('/');

    // A token belongs to the endpoint that issued it. Borrowing ccSwitch's token
    // for a *different* endpoint sends someone else's key to the wrong server and
    // comes back as a 401 "API key format is incorrect" — the bug this guards.
    let auth_token = if !ov.token.trim().is_empty() {
        ov.token.clone()
    } else if same_endpoint && !ccswitch.auth_token.trim().is_empty() {
        ccswitch.auth_token.clone()
    } else {
        return ccswitch;
    };

    ActiveProvider {
        provider_name: if ov.provider_name.trim().is_empty() {
            ccswitch.provider_name
        } else {
            ov.provider_name
        },
        base_url: ov.base_url,
        model: normalize_model(&ov.model),
        auth_token,
        // Manual overrides configure Claude-format endpoints by construction
        // (they edit ~/.claude/settings.json env keys).
        protocol: crate::llm::Protocol::Anthropic,
    }
}

/// Claude Code writes a context hint into the model id (`MiniMax-M3.1-Flash[1M]`),
/// but Anthropic-compatible endpoints reject the suffix (`unknown model`). Strip
/// it wherever a model id enters the app.
pub fn normalize_model(model: &str) -> String {
    let trimmed = model.trim();
    let base = match trimmed.rfind('[') {
        Some(i) if trimmed.ends_with(']') => &trimmed[..i],
        _ => trimmed,
    };
    let base = base.trim();
    // Legacy DeepSeek ids (retired but still routed by the API). Canonicalising
    // here keeps one name in the catalog, the request body and the logs.
    match base {
        "deepseek-v4-flash" | "deepseek-v4-flash-vision-exp" => "deepseek-flash".to_string(),
        other => other.to_string(),
    }
}

/// Best-effort guess at whether a model id supports image input. Conservative:
/// unknown models default to false; the user can override in settings.
pub fn guess_vision(model: &str) -> bool {
    let m = model.to_lowercase();
    // Names/substrings strongly indicating a vision-capable model.
    let markers = [
        "vision", "-vl", "4o", "4o-mini", "gemini", "claude-3", "claude-4",
        "claude-5", "opus", "sonnet", "haiku", "doubao-seed-1-6",
        "doubao-seed-1.6", "doubao-seed-2", "qwen2-vl", "qwen2.5-vl",
        "glm-4v", "glm-5", "glm-4.5", "glm-4.6",
        "deepseek-flash", "deepseek-vl",
        // Ark's coding-plan alias routes to a multimodal model: verified by
        // posting a 720p blackboard frame and getting a correct transcription.
        "ark-code",
    ];
    markers.iter().any(|s| m.contains(s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Sets up a fake $HOME with .claude/settings.json, .cc-switch/settings.json
    /// and a cc-switch.db containing one claude provider.
    fn setup_home(uuid: &str, provider_name: &str, model: &str) -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        fs::create_dir_all(home.join(".claude")).unwrap();
        fs::create_dir_all(home.join(".cc-switch")).unwrap();

        fs::write(
            home.join(".claude/settings.json"),
            format!(
                r#"{{"env":{{
                    "ANTHROPIC_BASE_URL":"https://example.test/api",
                    "ANTHROPIC_AUTH_TOKEN":"tok-xyz",
                    "ANTHROPIC_MODEL":"{model}"
                }}}}"#
            ),
        )
        .unwrap();

        fs::write(
            home.join(".cc-switch/settings.json"),
            format!(r#"{{"currentProviderClaude":"{uuid}"}}"#),
        )
        .unwrap();

        // Build a minimal providers table with the requested provider.
        let conn = rusqlite::Connection::open(home.join(".cc-switch/cc-switch.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE providers (
                id TEXT, app_type TEXT, name TEXT, settings_config TEXT,
                website_url TEXT, category TEXT, created_at INTEGER,
                sort_index INTEGER, notes TEXT, icon TEXT, icon_color TEXT,
                meta TEXT DEFAULT '{}', is_current INTEGER DEFAULT 0,
                in_failover_queue INTEGER DEFAULT 0, cost_multiplier DEFAULT '1.0',
                limit_daily_usd TEXT, limit_monthly_usd TEXT, provider_type TEXT,
                PRIMARY KEY (id, app_type)
            );",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO providers (id, app_type, name, settings_config, is_current)
             VALUES (?1, 'claude', ?2, '{}', 1)",
            rusqlite::params![uuid, provider_name],
        )
        .unwrap();
        drop(conn);
        tmp
    }

    // --- resolve_provider: never mix a token from a different endpoint ---

    fn ccswitch() -> ActiveProvider {
        ActiveProvider {
            provider_name: "MiniMax".into(),
            base_url: "https://api.minimaxi.com/anthropic".into(),
            model: "MiniMax-M3.1-Flash".into(),
            auth_token: "minimax-token".into(),
            protocol: crate::llm::Protocol::Anthropic,
        }
    }

    fn ov(base_url: &str, model: &str, token: &str) -> ManualOverride {
        ManualOverride {
            enabled: true,
            base_url: base_url.into(),
            model: model.into(),
            token: token.into(),
            vision: true,
            provider_name: "手动".into(),
            failover: None,
        }
    }

    #[test]
    fn override_with_the_same_endpoint_reuses_the_ccswitch_token() {
        let p = resolve_provider(
            ccswitch(),
            Some(ov("https://api.minimaxi.com/anthropic", "MiniMax-M2.7", "")),
        );
        assert_eq!(p.model, "MiniMax-M2.7");
        assert_eq!(p.auth_token, "minimax-token", "same endpoint, token is valid");
    }

    #[test]
    fn override_with_a_different_endpoint_and_no_token_is_ignored() {
        // Sending the MiniMax token to ark is exactly the 401 seen in production.
        let p = resolve_provider(
            ccswitch(),
            Some(ov(
                "https://ark.cn-beijing.volces.com/api/coding",
                "doubao-seed-2.0-lite",
                "",
            )),
        );
        assert_eq!(p, ccswitch(), "tokenless override for another endpoint must be ignored");
    }

    #[test]
    fn override_with_a_token_is_used_verbatim() {
        let p = resolve_provider(
            ccswitch(),
            Some(ov(
                "https://ark.cn-beijing.volces.com/api/coding",
                "ark-code-latest",
                "ark-token",
            )),
        );
        assert_eq!(p.base_url, "https://ark.cn-beijing.volces.com/api/coding");
        assert_eq!(p.auth_token, "ark-token");
    }

    #[test]
    fn loads_active_provider_from_home_layout() {
        let tmp = setup_home("abc-uuid", "volark-coding", "ark-code-latest");
        let p = load_active_provider(tmp.path()).unwrap();
        assert_eq!(p.provider_name, "volark-coding");
        assert_eq!(p.base_url, "https://example.test/api");
        assert_eq!(p.model, "ark-code-latest");
        assert_eq!(p.auth_token, "tok-xyz");
    }

    #[test]
    fn active_provider_model_strips_the_context_hint_suffix() {
        let tmp = setup_home("abc", "MiniMax", "MiniMax-M3.1-Flash[1M]");
        let p = load_active_provider(tmp.path()).unwrap();
        assert_eq!(p.model, "MiniMax-M3.1-Flash", "endpoints reject the [1M] suffix");
    }

    #[test]
    fn public_config_hides_token_and_reports_has_token() {
        let tmp = setup_home("abc", "prov", "ark-code-latest");
        let p = load_active_provider(tmp.path()).unwrap();
        let pubc = p.to_public(None);
        assert_eq!(pubc.has_token, true);
        // no token field in serialized output
        let json = serde_json::to_string(&pubc).unwrap();
        assert!(!json.contains("tok-xyz"));
        assert!(!json.contains("authToken"));
    }

    #[test]
    fn errors_when_claude_settings_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let err = load_active_provider(tmp.path()).unwrap_err();
        assert!(err.contains(".claude/settings.json"), "got: {err}");
    }

    #[test]
    fn errors_when_ccswitch_settings_missing() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join(".claude")).unwrap();
        std::fs::write(
            tmp.path().join(".claude/settings.json"),
            r#"{"env":{"ANTHROPIC_BASE_URL":"u","ANTHROPIC_AUTH_TOKEN":"t","ANTHROPIC_MODEL":"m"}}"#,
        )
        .unwrap();
        let err = load_active_provider(tmp.path()).unwrap_err();
        assert!(err.contains(".cc-switch/settings.json"), "got: {err}");
    }

    #[test]
    fn guesses_vision_for_known_models() {
        assert!(guess_vision("gpt-4o"));
        assert!(guess_vision("gpt-4o-mini"));
        assert!(guess_vision("claude-3-5-sonnet-20241022"));
        assert!(guess_vision("claude-opus-4"));
        assert!(guess_vision("gemini-2.0-flash"));
        assert!(guess_vision("doubao-seed-1.6-vision"));
        assert!(guess_vision("qwen2.5-vl-72b"));
        // Doubao-Seed-2.0-lite (May 2026) is Doubao's first fully-multimodal
        // model: native video/image/audio/text understanding.
        assert!(guess_vision("doubao-seed-2.0-lite"));
        assert!(guess_vision("doubao-seed-2.0-pro"));
        assert!(guess_vision("doubao-seed-2.0-mini"));
        assert!(guess_vision("ark-code-latest"));
        assert!(guess_vision("glm-5.3-Flash"));
    }

    #[test]
    fn does_not_guess_vision_for_text_only_models() {
        assert!(!guess_vision("deepseek-chat"));
        assert!(!guess_vision("gpt-3.5-turbo"));
        assert!(!guess_vision("kimi-k2"));
    }

    #[test]
    fn manual_vision_override_overrides_heuristic() {
        let tmp = setup_home("abc", "prov", "ark-code-latest");
        let p = load_active_provider(tmp.path()).unwrap();
        // heuristic already says true for the ark coding alias
        assert_eq!(p.to_public(None).vision, true);
        // manual override forces true
        assert_eq!(p.to_public(Some(true)).vision, true);
    }

    fn base_provider() -> ActiveProvider {
        ActiveProvider {
            provider_name: "ccswitch-provider".into(),
            base_url: "https://ccswitch/api".into(),
            model: "ark-code-latest".into(),
            auth_token: "ccswitch-token".into(),
            protocol: crate::llm::Protocol::Anthropic,
        }
    }

    #[test]
    fn no_override_returns_ccswitch_provider() {
        let p = resolve_provider(base_provider(), None);
        assert_eq!(p.provider_name, "ccswitch-provider");
        assert_eq!(p.base_url, "https://ccswitch/api");
        assert_eq!(p.auth_token, "ccswitch-token");
    }

    #[test]
    fn disabled_override_is_ignored() {
        let ov = ManualOverride {
            enabled: false,
            base_url: "https://manual/api".into(),
            model: "gpt-4o".into(),
            token: "manual-token".into(),
            vision: true,
            provider_name: "Manual".into(),
            failover: None,
        };
        let p = resolve_provider(base_provider(), Some(ov));
        assert_eq!(p.provider_name, "ccswitch-provider");
        assert_eq!(p.model, "ark-code-latest");
        assert_eq!(p.auth_token, "ccswitch-token");
    }

    #[test]
    fn enabled_override_replaces_ccswitch_values() {
        let ov = ManualOverride {
            enabled: true,
            base_url: "https://manual/api".into(),
            model: "gpt-4o".into(),
            token: "manual-token".into(),
            vision: true,
            provider_name: "My Manual".into(),
            failover: None,
        };
        let p = resolve_provider(base_provider(), Some(ov));
        assert_eq!(p.provider_name, "My Manual");
        assert_eq!(p.base_url, "https://manual/api");
        assert_eq!(p.model, "gpt-4o");
        assert_eq!(p.auth_token, "manual-token");
    }

    #[test]
    fn enabled_override_with_empty_token_keeps_the_ccswitch_key_only_on_the_same_endpoint() {
        // Same endpoint: the ccSwitch key is valid there, so reuse it.
        let same = ManualOverride {
            enabled: true,
            base_url: "https://ccswitch/api".into(),
            model: "gpt-4o".into(),
            token: "".into(),
            vision: true,
            provider_name: "Key from ccSwitch".into(),
            failover: None,
        };
        let p = resolve_provider(base_provider(), Some(same));
        assert_eq!(p.auth_token, "ccswitch-token");
        assert_eq!(p.model, "gpt-4o");

        // Different endpoint: borrowing the key is what caused a production 401.
        let other = ManualOverride {
            enabled: true,
            base_url: "https://manual/api".into(),
            model: "gpt-4o".into(),
            token: String::new(),
            vision: true,
            provider_name: "Key from ccSwitch".into(),
            failover: None,
        };
        let p = resolve_provider(base_provider(), Some(other));
        assert_eq!(p, base_provider(), "must fall back instead of sending the wrong key");
    }
}
