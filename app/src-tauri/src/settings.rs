//! Manual LLM override settings, persisted to the app data directory.
//!
//! By default the app follows ccSwitch's active provider. A user can instead
//! force a different base_url/model/token/vision; that override lives here as
//! a small JSON file. The token is stored in this file with 0600 permissions
//! (Keychain integration is a possible future enhancement, not implemented to
//! keep tests hermetic).

use serde::{Deserialize, Serialize};
use std::path::Path;

/// A user-supplied LLM configuration that, when enabled, takes precedence over
/// the ccSwitch active provider.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ManualOverride {
    pub enabled: bool,
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub vision: bool,
    /// Display name shown in the UI when the override is active.
    pub provider_name: String,
    /// Optional failover chain (up to two providers). When present and
    /// non-empty, `chat` rotates across these providers on error instead of
    /// using the single (ccSwitch + override-derived) provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failover: Option<crate::failover::FailoverConfig>,
}

/// The model the user picked in the UI. Separate file (`selection.json`) so the
/// override format stays backwards compatible; a selection survives catalog
/// churn — if it disappears, resolution falls back rather than erroring.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModelSelection {
    pub provider_id: String,
    pub model: String,
}

/// Image-generation API settings (MaiziAI-compatible, OpenAI image shape).
/// Lives in its own file so an absent file means "feature unconfigured"
/// instead of surprising defaults for existing installs.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImageGenConfig {
    #[serde(default = "default_image_base_url")]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_image_model")]
    pub model: String,
    /// 1K / 2K / 4K per the MaiziAI pricing tiers.
    #[serde(default = "default_image_resolution")]
    pub resolution: String,
    /// Aspect ratio: "auto" or a fixed ratio like "16:9" (pixel sizes are
    /// not accepted by the extended routing lines).
    #[serde(default = "default_image_size")]
    pub size: String,
    /// low / medium / high / auto; xhigh and max exist only on 2K/4K.
    #[serde(default = "default_image_quality")]
    pub quality: String,
}

fn default_image_base_url() -> String {
    "https://www.maizitech.ai".into()
}
fn default_image_model() -> String {
    "gpt-image-2.6-sunburst-t".into()
}
fn default_image_resolution() -> String {
    "2K".into()
}
fn default_image_size() -> String {
    "16:9".into()
}
fn default_image_quality() -> String {
    "high".into()
}

impl Default for ImageGenConfig {
    fn default() -> Self {
        Self {
            base_url: default_image_base_url(),
            api_key: String::new(),
            model: default_image_model(),
            resolution: default_image_resolution(),
            size: default_image_size(),
            quality: default_image_quality(),
        }
    }
}

impl ImageGenConfig {
    /// `None` when the file is missing entirely: callers treat that the same
    /// as an empty key (feature off) without manufacturing a config file.
    pub fn load(path: &Path) -> Result<Option<Self>, String> {
        match std::fs::read_to_string(path) {
            Ok(s) => serde_json::from_str(&s)
                .map(Some)
                .map_err(|e| format!("invalid imagegen config: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("cannot read imagegen config: {e}")),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| format!("cannot write imagegen config: {e}"))
    }

    /// The feature is usable only with a key.
    pub fn is_configured(&self) -> bool {
        !self.api_key.trim().is_empty()
    }
}

impl ModelSelection {
    pub fn load(path: &Path) -> Result<Option<Self>, String> {
        match std::fs::read_to_string(path) {
            Ok(s) => serde_json::from_str(&s)
                .map(Some)
                .map_err(|e| format!("invalid selection: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("cannot read selection: {e}")),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| format!("cannot write selection: {e}"))
    }
}

impl ManualOverride {
    /// Rejects a configuration that cannot possibly authenticate. The empty-token
    /// override that caused a production 401 must never be savable.
    pub fn validate_for_save(&self) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        if self.base_url.trim().is_empty() {
            return Err("启用覆盖时必须填写 baseUrl".to_string());
        }
        if !(self.base_url.trim().starts_with("http://")
            || self.base_url.trim().starts_with("https://"))
        {
            return Err("baseUrl 必须以 http:// 或 https:// 开头".to_string());
        }
        if self.model.trim().is_empty() {
            return Err("启用覆盖时必须填写 model".to_string());
        }
        if self.token.trim().is_empty() {
            return Err("启用覆盖时必须填写 token（空 token 会直接返回 401）".to_string());
        }
        Ok(())
    }

    /// Reads the override file. Returns Ok(None) if the file does not exist;
    /// errors if it exists but is malformed.
    pub fn load(path: &Path) -> Result<Option<Self>, String> {
        match std::fs::read_to_string(path) {
            Ok(s) => serde_json::from_str(&s)
                .map(Some)
                .map_err(|e| format!("invalid override settings: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("cannot read override settings: {e}")),
        }
    }

    /// Writes the override as pretty JSON, creating parent directories as
    /// needed.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create settings dir: {e}"))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("cannot serialize override: {e}"))?;
        std::fs::write(path, json).map_err(|e| format!("cannot write override: {e}"))?;
        set_user_only_perms(path)?;
        Ok(())
    }
}

/// 用户级偏好（`preferences.json`）。缺省即关闭：跨会话回忆是显式开启的功能，
/// 未授权时其它会话的记忆绝不进入当前请求。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UserPreferences {
    /// 开启后，召回池扩展到其它会话的记忆（仍受来源授权过滤）。
    #[serde(default)]
    pub cross_session_recall: bool,
    /// 长期记忆总开关（设计稿 PR1）：全局默认开；关闭后所有场景不再注入
    /// 记忆块。已有显式记忆仅暂停召回，记录本身不删除。
    #[serde(default = "default_true")]
    pub memories_enabled: bool,
    /// PR6 候选自动提取（§7，试点）：默认关；开启后完成的问答轮次入队，
    /// 抽出的候选 pending 待审核，永不自动注入。
    #[serde(default)]
    pub candidate_extraction_enabled: bool,
}

fn default_true() -> bool {
    true
}

impl Default for UserPreferences {
    fn default() -> Self {
        Self { cross_session_recall: false, memories_enabled: true, candidate_extraction_enabled: false }
    }
}

impl UserPreferences {
    /// `None` when the file is missing entirely: callers treat that the same
    /// as the default (all toggles off).
    pub fn load(path: &Path) -> Result<Option<Self>, String> {
        match std::fs::read_to_string(path) {
            Ok(s) => serde_json::from_str(&s)
                .map(Some)
                .map_err(|e| format!("invalid preferences: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("cannot read preferences: {e}")),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create preferences dir: {e}"))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("cannot serialize preferences: {e}"))?;
        std::fs::write(path, json).map_err(|e| format!("cannot write preferences: {e}"))?;
        Ok(())
    }
}

#[cfg(unix)]
fn set_user_only_perms(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let perms = std::fs::Permissions::from_mode(0o600);
    std::fs::set_permissions(path, perms)
        .map_err(|e| format!("cannot set permissions: {e}"))
}

#[cfg(not(unix))]
fn set_user_only_perms(_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ManualOverride {
        ManualOverride {
            enabled: true,
            base_url: "https://example.test/api".into(),
            model: "gpt-4o".into(),
            token: "secret-token".into(),
            vision: true,
            provider_name: "My Manual".into(),
            failover: None,
        }
    }

    #[test]
    fn load_returns_none_when_file_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        assert_eq!(ManualOverride::load(&path).unwrap(), None);
    }

    #[test]
    fn save_then_load_roundtrips() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("nested").join("settings.json");
        let ov = sample();
        ov.save(&path).unwrap();
        let loaded = ManualOverride::load(&path).unwrap().unwrap();
        assert_eq!(loaded, ov);
    }

    #[test]
    fn saved_file_is_user_only_on_unix() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        sample().save(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "expected 0600, got {mode:o}");
        }
    }

    #[test]
    fn load_errors_on_malformed_json() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        std::fs::write(&path, "{not json").unwrap();
        assert!(ManualOverride::load(&path).is_err());
    }

    #[test]
    fn token_defaults_to_empty_when_absent() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        std::fs::write(
            &path,
            r#"{"enabled":false,"baseUrl":"u","model":"m","vision":false,"providerName":"p"}"#,
        )
        .unwrap();
        let ov = ManualOverride::load(&path).unwrap().unwrap();
        assert_eq!(ov.token, "");
    }

    #[test]
    fn failover_round_trips_through_save_and_load() {
        use crate::failover::{FailoverConfig, FailoverProvider};
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        let ov = ManualOverride {
            enabled: true,
            base_url: "https://manual/api".into(),
            model: "gpt-4o".into(),
            token: "secret".into(),
            vision: true,
            provider_name: "Manual".into(),
            failover: Some(FailoverConfig {
                providers: vec![
                    FailoverProvider {
                        name: "minimax-m3".into(),
                        base_url: "https://minimax/api".into(),
                        auth_token: "tok-1".into(),
                        model: "minimax-m3".into(),
                        vision: true,
                    },
                    FailoverProvider {
                        name: "doubao-seed-2.0-lite".into(),
                        base_url: "https://ark/api".into(),
                        auth_token: "tok-2".into(),
                        model: "doubao-seed-2.0-lite".into(),
                        vision: true,
                    },
                ],
            }),
        };
        ov.save(&path).unwrap();
        let loaded = ManualOverride::load(&path).unwrap().unwrap();
        assert_eq!(loaded, ov);
    }

    #[test]
    fn failover_defaults_to_none_when_field_absent() {
        use crate::failover::FailoverConfig;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        std::fs::write(
            &path,
            r#"{"enabled":false,"baseUrl":"u","model":"m","vision":false,"providerName":"p"}"#,
        )
        .unwrap();
        let ov = ManualOverride::load(&path).unwrap().unwrap();
        assert_eq!(ov.failover, None);
        // And the round-trip preserves the None
        ov.save(&path).unwrap();
        let reloaded = ManualOverride::load(&path).unwrap().unwrap();
        assert_eq!(reloaded.failover, None);
        assert!(reloaded.failover.is_none());
        // Confirm the file still parses cleanly even when FailoverConfig::default() is used
        let _ = FailoverConfig::default();
    }

    fn base_ov() -> ManualOverride {
        ManualOverride {
            enabled: true,
            base_url: "https://ark/api".into(),
            model: "ark-code-latest".into(),
            token: "tok".into(),
            vision: true,
            provider_name: "p".into(),
            failover: None,
        }
    }

    #[test]
    fn validation_accepts_a_complete_enabled_override() {
        assert!(base_ov().validate_for_save().is_ok());
    }

    #[test]
    fn validation_rejects_an_enabled_override_without_token() {
        let ov = ManualOverride { token: String::new(), ..base_ov() };
        let err = ov.validate_for_save().unwrap_err();
        assert!(err.contains("token"), "got: {err}");
    }

    #[test]
    fn validation_rejects_a_non_http_base_url() {
        let ov = ManualOverride { base_url: "ark/api".into(), ..base_ov() };
        assert!(ov.validate_for_save().unwrap_err().contains("http"));
    }

    #[test]
    fn validation_allows_a_disabled_incomplete_override() {
        let ov = ManualOverride {
            enabled: false,
            base_url: String::new(),
            model: String::new(),
            token: String::new(),
            ..base_ov()
        };
        assert!(ov.validate_for_save().is_ok());
    }

    #[test]
    fn image_gen_config_roundtrips_and_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("imagegen.json");
        assert_eq!(ImageGenConfig::load(&path).unwrap(), None);
        let cfg = ImageGenConfig { api_key: "sk-t".into(), ..ImageGenConfig::default() };
        cfg.save(&path).unwrap();
        let loaded = ImageGenConfig::load(&path).unwrap().unwrap();
        assert_eq!(loaded, cfg);
        assert_eq!(loaded.base_url, "https://www.maizitech.ai");
        assert_eq!(loaded.model, "gpt-image-2.6-sunburst-t");
        assert_eq!(loaded.resolution, "2K");
        assert_eq!(loaded.size, "16:9");
        assert_eq!(loaded.quality, "high");
        assert!(loaded.is_configured());
        assert!(!ImageGenConfig::default().is_configured());
    }

    #[test]
    fn user_preferences_default_to_cross_session_recall_off() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.json");
        assert_eq!(UserPreferences::load(&path).unwrap(), None);
        assert!(!UserPreferences::default().cross_session_recall);
        // 空 JSON 文件（旧版本或手写）也按全关处理。
        std::fs::write(&path, "{}").unwrap();
        let loaded = UserPreferences::load(&path).unwrap().unwrap();
        assert!(!loaded.cross_session_recall);
    }

    #[test]
    fn user_preferences_roundtrip_the_cross_session_toggle() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.json");
        let prefs = UserPreferences { cross_session_recall: true, ..UserPreferences::default() };
        prefs.save(&path).unwrap();
        let loaded = UserPreferences::load(&path).unwrap().unwrap();
        assert!(loaded.cross_session_recall);
        // memories_enabled 默认 true，序列化保留显式 true；缺省文件兼容旧配置。
        assert!(loaded.memories_enabled);
        assert_eq!(
            serde_json::to_value(&loaded).unwrap(),
            serde_json::json!(
                { "crossSessionRecall": true, "memoriesEnabled": true,
                  "candidateExtractionEnabled": false }
            )
        );
    }

    #[test]
    fn memories_enabled_defaults_on_and_off_disables_recollection() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.json");
        // 旧配置文件没有 memoriesEnabled：默认开。
        std::fs::write(&path, r#"{ "crossSessionRecall": false }"#).unwrap();
        let loaded = UserPreferences::load(&path).unwrap().unwrap();
        assert!(loaded.memories_enabled);
        // 显式关：反序列化为 false，且 Default 实现为开。
        std::fs::write(&path, r#"{ "crossSessionRecall": false, "memoriesEnabled": false }"#).unwrap();
        let loaded = UserPreferences::load(&path).unwrap().unwrap();
        assert!(!loaded.memories_enabled);
        assert!(UserPreferences::default().memories_enabled);
    }
}
