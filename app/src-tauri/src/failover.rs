//! Failover provider configuration.
//!
//! Stored in `settings.json` under `ManualOverride::failover`. Lets the app
//! keep its own two-provider rotation list independent of ccSwitch's
//! failover queue. We never log or serialize `auth_token` outside of the
//! caller-supplied JSON.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FailoverProvider {
    pub name: String,
    pub base_url: String,
    pub auth_token: String,
    pub model: String,
    pub vision: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FailoverConfig {
    #[serde(default)]
    pub providers: Vec<FailoverProvider>,
}

/// Parses a `FailoverConfig` from JSON. Returns an error if the JSON is
/// malformed or any provider is missing `name` / `baseUrl` / `authToken` /
/// `model`. Extra fields are tolerated.
pub fn parse_failover(json: &str) -> Result<FailoverConfig, String> {
    let cfg: FailoverConfig = serde_json::from_str(json)
        .map_err(|e| format!("invalid failover config: {e}"))?;
    if cfg.providers.is_empty() {
        return Err("failover.providers must contain at least one entry".to_string());
    }
    for (i, p) in cfg.providers.iter().enumerate() {
        if p.name.trim().is_empty() {
            return Err(format!("providers[{i}].name is empty"));
        }
        if p.base_url.trim().is_empty() {
            return Err(format!("providers[{i}].baseUrl is empty"));
        }
        if p.auth_token.trim().is_empty() {
            return Err(format!("providers[{i}].authToken is empty"));
        }
        if p.model.trim().is_empty() {
            return Err(format!("providers[{i}].model is empty"));
        }
    }
    Ok(cfg)
}

/// Returns the first two providers (or fewer if the list is shorter) in a
/// fixed-size array so callers can pattern-match without bounds checks.
pub fn first_two_or_none(cfg: &FailoverConfig) -> [Option<FailoverProvider>; 2] {
    let mut out: [Option<FailoverProvider>; 2] = [None, None];
    for (i, p) in cfg.providers.iter().take(2).enumerate() {
        out[i] = Some(p.clone());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_TWO: &str = r#"{
        "providers": [
            {"name":"minimax-m3","baseUrl":"https://minimax.example/api",
             "authToken":"tok-minimax","model":"minimax-m3","vision":true},
            {"name":"doubao-seed-2.0-lite","baseUrl":"https://ark.example/api",
             "authToken":"tok-doubao","model":"doubao-seed-2.0-lite","vision":true}
        ]
    }"#;

    #[test]
    fn parse_failover_extracts_two_providers() {
        let cfg = parse_failover(SAMPLE_TWO).expect("parse");
        assert_eq!(cfg.providers.len(), 2);
        assert_eq!(cfg.providers[0].name, "minimax-m3");
        assert_eq!(cfg.providers[1].model, "doubao-seed-2.0-lite");
        assert_eq!(cfg.providers[0].auth_token, "tok-minimax");
    }

    #[test]
    fn parse_failover_accepts_single_provider() {
        let json = r#"{"providers":[
            {"name":"minimax-m3","baseUrl":"u","authToken":"t",
             "model":"minimax-m3","vision":false}
        ]}"#;
        let cfg = parse_failover(json).expect("parse");
        assert_eq!(cfg.providers.len(), 1);
    }

    #[test]
    fn parse_failover_rejects_empty_providers_array() {
        let err = parse_failover(r#"{"providers":[]}"#).unwrap_err();
        assert!(err.contains("empty") || err.contains("at least"));
    }

    #[test]
    fn parse_failover_rejects_missing_token_or_model() {
        let json = r#"{"providers":[
            {"name":"minimax-m3","baseUrl":"u","model":"minimax-m3","vision":false}
        ]}"#;
        let err = parse_failover(json).unwrap_err();
        assert!(err.contains("authToken"), "got: {err}");
        let json2 = r#"{"providers":[
            {"name":"minimax-m3","baseUrl":"u","authToken":"t","vision":false}
        ]}"#;
        let err2 = parse_failover(json2).unwrap_err();
        assert!(err2.contains("model"), "got: {err2}");
    }

    #[test]
    fn parse_failover_tolerates_extra_fields() {
        let json = r#"{"providers":[
            {"name":"minimax-m3","baseUrl":"u","authToken":"t",
             "model":"minimax-m3","vision":true,"unknown":"x"}
        ]}"#;
        let cfg = parse_failover(json).expect("parse tolerates extra");
        assert_eq!(cfg.providers[0].name, "minimax-m3");
    }

    #[test]
    fn first_two_returns_both_when_two_provided() {
        let cfg = parse_failover(SAMPLE_TWO).unwrap();
        let arr = first_two_or_none(&cfg);
        assert_eq!(arr[0].as_ref().unwrap().name, "minimax-m3");
        assert_eq!(arr[1].as_ref().unwrap().name, "doubao-seed-2.0-lite");
    }

    #[test]
    fn first_two_returns_one_when_only_one_provided() {
        let json = r#"{"providers":[
            {"name":"minimax-m3","baseUrl":"u","authToken":"t",
             "model":"minimax-m3","vision":true}
        ]}"#;
        let cfg = parse_failover(json).unwrap();
        let arr = first_two_or_none(&cfg);
        assert!(arr[0].is_some());
        assert!(arr[1].is_none());
    }

    #[test]
    fn first_two_returns_none_when_empty() {
        let cfg = FailoverConfig::default();
        let arr = first_two_or_none(&cfg);
        assert!(arr[0].is_none());
        assert!(arr[1].is_none());
    }
}
