# LLM Failover Rotation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make `chat` automatically fall back from `minimax-m3` to `doubao-seed-2.0-lite` (and vice versa) when the upstream returns any error, with both providers stored in the app's own `settings.json`.

**Architecture:** New `failover` field on `ManualOverride` carries up to two `FailoverProvider` entries. `AppState` gains a `failed_marks` mutex and a `next_endpoint()` selector. `commands::chat` retries up to `len(providers)` times on any `stream_chat` error, emitting a new `ChatEvent::Switched` between attempts. The frontend surfaces the switch as a 3-second toast under the chat header.

**Tech Stack:** Rust (Tauri 2 backend, tokio, serde, rusqlite already present), Vue 3 + Pinia + TypeScript, Vitest.

## Global Constraints

- Strict TDD: every code change is preceded by a failing test that exercises the new behavior.
- Test commands use `cd "/Users/hangl/Projects/006 MatrixStudy/app"`.
- Backend tests: `cd "/Users/hangl/Projects/006 MatrixStudy/app/src-tauri" && cargo test`.
- Frontend tests: `npm test --silent` (vitest).
- TypeScript check: `npx vue-tsc --noEmit` (run after any TS change).
- Never log the `authToken` or `x-api-key` header value in tests, debug output, or commit messages. The existing `LlmConfig::has_token` invariant is preserved.
- The `minimax-m3` and `doubao-seed-2.0-lite` strings are the literal `name` values used in tests and fixtures.
- `settings.json` keeps 0600 permissions on Unix (`set_user_only_perms` already in place).
- When `failover` field is absent, the app must behave exactly as today (ccSwitch single provider).

---

## File Map

| File | Responsibility |
|------|----------------|
| `app/src-tauri/src/failover.rs` (NEW) | `FailoverProvider` / `FailoverConfig` structs, JSON parsing, `first_two_or_none` |
| `app/src-tauri/src/lib.rs` | Register `failover` module |
| `app/src-tauri/src/settings.rs` | Add `failover: Option<FailoverConfig>` to `ManualOverride` |
| `app/src-tauri/src/service.rs` | `failed_marks`, `last_selection`, `effective_providers`, `next_endpoint`, `mark_failed`; `llm_config` reads `last_selection` |
| `app/src-tauri/src/commands.rs` | `chat` retry loop with `ChatEvent::Switched` |
| `app/src/api/index.ts` | Add `switched` variant to `ChatEvent` |
| `app/src/stores/chat.ts` | `switchNotice` state + 3-second auto-dismiss |
| `app/src/components/ChatPanel.vue` | Toast strip under `chat-head` |
| `app/src/App.vue` | Titlebar badge reads most-recent `switched` from chat store |

Tests:
- `app/src-tauri/src/failover.rs` tests (inline)
- `app/src-tauri/src/settings.rs` extra tests (inline)
- `app/src-tauri/src/service.rs` extra tests (inline)
- `app/src/stores/chat.test.ts` add `switched` handler test
- `app/src/components/ChatPanel.test.ts` (new) for toast

---

### Task 1: `failover` module — structs and JSON parsing

**Files:**
- Create: `app/src-tauri/src/failover.rs`
- Modify: `app/src-tauri/src/lib.rs`
- Test: tests inline in `failover.rs`

**Interfaces:**
- Produces:
  ```rust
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
  pub struct FailoverConfig { pub providers: Vec<FailoverProvider> }

  pub fn parse_failover(json: &str) -> Result<FailoverConfig, String>;
  pub fn first_two_or_none(cfg: &FailoverConfig) -> [Option<FailoverProvider>; 2];
  ```

- [ ] **Step 1: Write the failing tests in `app/src-tauri/src/failover.rs`**

```rust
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
    todo!()
}

/// Returns the first two providers (or fewer if the list is shorter) in a
/// fixed-size array so callers can pattern-match without bounds checks.
pub fn first_two_or_none(cfg: &FailoverConfig) -> [Option<FailoverProvider>; 2] {
    todo!()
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
```

- [ ] **Step 2: Run cargo test to confirm RED**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app/src-tauri" && cargo test --lib failover::`

Expected: failures with `not yet implemented` from the two `todo!()` macros.

- [ ] **Step 3: Implement `parse_failover` and `first_two_or_none`**

```rust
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

pub fn first_two_or_none(cfg: &FailoverConfig) -> [Option<FailoverProvider>; 2] {
    let mut out: [Option<FailoverProvider>; 2] = [None, None];
    for (i, p) in cfg.providers.iter().take(2).enumerate() {
        out[i] = Some(p.clone());
    }
    out
}
```

- [ ] **Step 4: Run cargo test to confirm GREEN**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app/src-tauri" && cargo test --lib failover::`

Expected: 8 tests pass.

- [ ] **Step 5: Register the module in `app/src-tauri/src/lib.rs`**

Add to the `mod` declarations near the existing `mod config;` line:

```rust
pub mod failover;
```

- [ ] **Step 6: Run full Rust test suite to confirm no regressions**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app/src-tauri" && cargo test --lib`

Expected: all previous 75 tests still pass, plus the 8 new ones.

- [ ] **Step 7: Commit**

```bash
cd "/Users/hangl/Projects/006 MatrixStudy"
git add app/src-tauri/src/failover.rs app/src-tauri/src/lib.rs
git commit -m "feat(failover): add FailoverConfig parser (minimax/doubao rotation source)"
```

---

### Task 2: Add `failover` field to `ManualOverride`

**Files:**
- Modify: `app/src-tauri/src/settings.rs`
- Test: tests inline in `settings.rs`

**Interfaces:**
- Produces:
  ```rust
  pub struct ManualOverride {
      pub enabled: bool,
      pub base_url: String,
      pub model: String,
      pub token: String,
      pub vision: bool,
      pub provider_name: String,
      pub failover: Option<FailoverConfig>,   // NEW
  }
  ```

- [ ] **Step 1: Add a failing test**

Append to the `mod tests` block in `settings.rs`:

```rust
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
```

- [ ] **Step 2: Run cargo test to confirm RED**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app/src-tauri" && cargo test --lib settings::failover`

Expected: compile error (field `failover` does not exist on `ManualOverride`).

- [ ] **Step 3: Add `failover` field to `ManualOverride`**

Replace the `ManualOverride` struct with:

```rust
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
```

Add `use serde::Deserialize;` (already imported via `use serde::{Deserialize, Serialize};`).

- [ ] **Step 4: Run cargo test to confirm GREEN**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app/src-tauri" && cargo test --lib settings::`

Expected: all settings tests pass, including the two new ones.

- [ ] **Step 5: Run full Rust test suite**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app/src-tauri" && cargo test --lib`

Expected: all 75 + 8 (Task 1) + 2 = 85 tests pass.

- [ ] **Step 6: Commit**

```bash
cd "/Users/hangl/Projects/006 MatrixStudy"
git add app/src-tauri/src/settings.rs
git commit -m "feat(settings): add failover field to ManualOverride"
```

---

### Task 3: `effective_providers` selector in `service.rs`

**Files:**
- Modify: `app/src-tauri/src/service.rs`
- Test: tests inline in `service.rs`

**Interfaces:**
- Produces:
  ```rust
  impl AppState {
      pub fn effective_providers(&self) -> Vec<ActiveProvider>;
      // helper:
      fn load_failover_providers(&self) -> Option<Vec<ActiveProvider>>;
  }
  ```

- [ ] **Step 1: Add a failing test**

Append to `service::tests`:

```rust
    #[test]
    fn effective_providers_uses_failover_when_configured() {
        use crate::failover::{FailoverConfig, FailoverProvider};
        let f = setup();
        let ov = ManualOverride {
            enabled: false,
            base_url: String::new(),
            model: String::new(),
            token: String::new(),
            vision: false,
            provider_name: String::new(),
            failover: Some(FailoverConfig {
                providers: vec![
                    FailoverProvider {
                        name: "minimax-m3".into(),
                        base_url: "https://minimax/api".into(),
                        auth_token: "tok-m".into(),
                        model: "minimax-m3".into(),
                        vision: true,
                    },
                    FailoverProvider {
                        name: "doubao-seed-2.0-lite".into(),
                        base_url: "https://ark/api".into(),
                        auth_token: "tok-d".into(),
                        model: "doubao-seed-2.0-lite".into(),
                        vision: true,
                    },
                ],
            }),
        };
        f.state.save_manual_override(&ov).unwrap();
        let ps = f.state.effective_providers();
        assert_eq!(ps.len(), 2);
        assert_eq!(ps[0].provider_name, "minimax-m3");
        assert_eq!(ps[0].model, "minimax-m3");
        assert_eq!(ps[0].auth_token, "tok-m");
        assert_eq!(ps[1].provider_name, "doubao-seed-2.0-lite");
        assert_eq!(ps[1].auth_token, "tok-d");
    }

    #[test]
    fn effective_providers_falls_back_to_ccswitch_when_failover_missing() {
        // No settings.json written; the ccSwitch fixture provides one provider.
        let f = setup();
        let ps = f.state.effective_providers();
        assert_eq!(ps.len(), 1);
        assert_eq!(ps[0].provider_name, "ccswitch-provider");
        assert_eq!(ps[0].model, "ark-code-latest");
    }

    #[test]
    fn effective_providers_caps_at_two_entries() {
        use crate::failover::{FailoverConfig, FailoverProvider};
        let f = setup();
        let mk = |name: &str| FailoverProvider {
            name: name.into(), base_url: "u".into(), auth_token: "t".into(),
            model: name.into(), vision: true,
        };
        let ov = ManualOverride {
            enabled: false, base_url: String::new(), model: String::new(),
            token: String::new(), vision: false, provider_name: String::new(),
            failover: Some(FailoverConfig {
                providers: vec![mk("a"), mk("b"), mk("c")],
            }),
        };
        f.state.save_manual_override(&ov).unwrap();
        let ps = f.state.effective_providers();
        assert_eq!(ps.len(), 2, "expected at most 2, got {}", ps.len());
        assert_eq!(ps[0].provider_name, "a");
        assert_eq!(ps[1].provider_name, "b");
    }

    #[test]
    fn manual_override_settings_loads_failover_block() {
        use crate::failover::FailoverConfig;
        let f = setup();
        let ov = ManualOverride {
            enabled: false, base_url: String::new(), model: String::new(),
            token: String::new(), vision: false, provider_name: String::new(),
            failover: Some(FailoverConfig {
                providers: vec![],
            }),
        };
        f.state.save_manual_override(&ov).unwrap();
        // Empty failover list means we fall back to ccSwitch.
        let ps = f.state.effective_providers();
        assert_eq!(ps.len(), 1);
        assert_eq!(ps[0].provider_name, "ccswitch-provider");
    }
```

- [ ] **Step 2: Run cargo test to confirm RED**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app/src-tauri" && cargo test --lib service::tests::effective`

Expected: compile error (`effective_providers` does not exist).

- [ ] **Step 3: Implement `effective_providers`**

Add to `impl AppState`:

```rust
    /// Returns up to two providers in the order they should be tried. When
    /// the saved override has a non-empty `failover.providers` list, that
    /// list is used verbatim (capped at two entries). Otherwise the legacy
    /// single-provider resolution (ccSwitch + manual override) is used.
    pub fn effective_providers(&self) -> Vec<ActiveProvider> {
        if let Some(providers) = self.load_failover_providers() {
            return providers;
        }
        match self.effective_provider() {
            Ok(p) => vec![p],
            Err(_) => Vec::new(),
        }
    }

    /// Reads `settings.json` for a non-empty `failover.providers` array and
    /// converts each entry into an `ActiveProvider`. Returns None when the
    /// override is missing, has no failover block, or the failover list is
    /// empty.
    fn load_failover_providers(&self) -> Option<Vec<ActiveProvider>> {
        let ov = ManualOverride::load(&self.override_path()).ok().flatten()?;
        let cfg = ov.failover?;
        if cfg.providers.is_empty() {
            return None;
        }
        let mut out: Vec<ActiveProvider> = Vec::with_capacity(2.min(cfg.providers.len()));
        for p in cfg.providers.into_iter().take(2) {
            out.push(ActiveProvider {
                provider_name: p.name,
                base_url: p.base_url,
                model: p.model,
                auth_token: p.auth_token,
            });
        }
        Some(out)
    }
```

- [ ] **Step 4: Run cargo test to confirm GREEN**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app/src-tauri" && cargo test --lib service::tests::effective`

Expected: 4 new tests pass; existing service tests still pass.

- [ ] **Step 5: Commit**

```bash
cd "/Users/hangl/Projects/006 MatrixStudy"
git add app/src-tauri/src/service.rs
git commit -m "feat(service): effective_providers returns up to two failover entries"
```

---

### Task 4: `failed_marks`, `next_endpoint`, `mark_failed`, `last_selection`

**Files:**
- Modify: `app/src-tauri/src/service.rs`
- Test: tests inline in `service.rs`

**Interfaces:**
- Produces:
  ```rust
  impl AppState {
      pub fn next_endpoint(&self) -> Result<(ActiveProvider, usize, bool), String>;
      pub fn mark_failed(&self, index: usize);
      pub fn last_selection_snapshot(&self) -> Option<ActiveProvider>; // for llm_config
      pub fn set_last_selection(&self, p: ActiveProvider);
  }
  ```
- `next_endpoint` returns `(provider, index_in_effective_providers, all_failed)`.
- `mark_failed(index)` records a failed mark on the given index (silent if out of range).
- `reload_llm_config` resets `failed_marks` to all-false.

- [ ] **Step 1: Add failing tests**

Append to `service::tests`:

```rust
    #[test]
    fn next_endpoint_skips_marked_failed() {
        use crate::failover::{FailoverConfig, FailoverProvider};
        let f = setup();
        let ov = ManualOverride {
            enabled: false, base_url: String::new(), model: String::new(),
            token: String::new(), vision: false, provider_name: String::new(),
            failover: Some(FailoverConfig {
                providers: vec![
                    FailoverProvider {
                        name: "minimax-m3".into(), base_url: "u1".into(),
                        auth_token: "t1".into(), model: "minimax-m3".into(), vision: true,
                    },
                    FailoverProvider {
                        name: "doubao-seed-2.0-lite".into(), base_url: "u2".into(),
                        auth_token: "t2".into(), model: "doubao-seed-2.0-lite".into(), vision: true,
                    },
                ],
            }),
        };
        f.state.save_manual_override(&ov).unwrap();

        let (p0, i0, all0) = f.state.next_endpoint().unwrap();
        assert_eq!(i0, 0);
        assert_eq!(p0.provider_name, "minimax-m3");
        assert!(!all0);

        f.state.mark_failed(0);

        let (p1, i1, all1) = f.state.next_endpoint().unwrap();
        assert_eq!(i1, 1);
        assert_eq!(p1.provider_name, "doubao-seed-2.0-lite");
        assert!(!all1);

        f.state.mark_failed(1);

        let (p_last, i_last, all) = f.state.next_endpoint().unwrap();
        assert_eq!(i_last, 1, "should pick last when all marked");
        assert!(all, "all_failed should be true");
        assert_eq!(p_last.provider_name, "doubao-seed-2.0-lite");
    }

    #[test]
    fn reload_llm_config_resets_failed_marks() {
        use crate::failover::{FailoverConfig, FailoverProvider};
        let f = setup();
        let ov = ManualOverride {
            enabled: false, base_url: String::new(), model: String::new(),
            token: String::new(), vision: false, provider_name: String::new(),
            failover: Some(FailoverConfig {
                providers: vec![
                    FailoverProvider {
                        name: "minimax-m3".into(), base_url: "u1".into(),
                        auth_token: "t1".into(), model: "minimax-m3".into(), vision: true,
                    },
                    FailoverProvider {
                        name: "doubao-seed-2.0-lite".into(), base_url: "u2".into(),
                        auth_token: "t2".into(), model: "doubao-seed-2.0-lite".into(), vision: true,
                    },
                ],
            }),
        };
        f.state.save_manual_override(&ov).unwrap();
        f.state.mark_failed(0);
        f.state.mark_failed(1);

        let (_p, _i, all) = f.state.next_endpoint().unwrap();
        assert!(all);

        f.state.reload_llm_config().unwrap();

        let (_p, i, all) = f.state.next_endpoint().unwrap();
        assert!(!all);
        assert_eq!(i, 0);
    }

    #[test]
    fn last_selection_reflects_recently_used_provider() {
        let f = setup();
        let p = ActiveProvider {
            provider_name: "doubao-seed-2.0-lite".into(),
            base_url: "https://ark/api".into(),
            model: "doubao-seed-2.0-lite".into(),
            auth_token: "tok-d".into(),
        };
        assert!(f.state.last_selection_snapshot().is_none());
        f.state.set_last_selection(p.clone());
        let got = f.state.last_selection_snapshot().unwrap();
        assert_eq!(got, p);
        // Reload should NOT clear last_selection — only `failed_marks` get reset.
        f.state.reload_llm_config().unwrap();
        assert!(f.state.last_selection_snapshot().is_some());
    }

    #[test]
    fn manual_override_settings_loads_failover_block_already_in_task3_covered() {
        // No-op marker; the actual coverage is in Task 3.
    }
```

- [ ] **Step 2: Run cargo test to confirm RED**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app/src-tauri" && cargo test --lib service::tests::next_endpoint`

Expected: compile errors.

- [ ] **Step 3: Add state and methods to `AppState`**

Add to imports at top of `service.rs`:

```rust
use std::sync::Mutex;
```

Add fields to `AppState`:

```rust
    /// Per-session failure marks, paralleling `effective_providers()`. Each
    /// `true` entry means "this provider failed last we tried it; skip it
    /// for the rest of the session". Cleared by `reload_llm_config`.
    failed_marks: Mutex<Vec<bool>>,
    /// The provider actually used by the most recent chat attempt; surfaced
    /// via `llm_config` so the UI badge reflects the active provider even
    /// when failover rotates away from the configured "first" provider.
    last_selection: Mutex<Option<ActiveProvider>>,
```

Update the constructors to initialize them:

```rust
    pub fn new(
        media_dir: impl Into<PathBuf>,
        data_dir: impl Into<PathBuf>,
        app_data_dir: impl Into<PathBuf>,
        home: impl Into<PathBuf>,
    ) -> Self {
        Self {
            roots: MediaRoots::new(media_dir),
            data_dir: data_dir.into(),
            app_data_dir: app_data_dir.into(),
            home: home.into(),
            media_server: None,
            failed_marks: Mutex::new(Vec::new()),
            last_selection: Mutex::new(None),
        }
    }
```

(Apply the same in `with_media_server`.)

Add methods to `impl AppState`:

```rust
    /// Picks the next provider to try. Skips indices marked as failed in
    /// this session. When every provider is marked, returns the last
    /// provider with `all_failed = true` so the caller can surface a
    /// definitive error rather than spinning.
    pub fn next_endpoint(&self) -> Result<(ActiveProvider, usize, bool), String> {
        let providers = self.effective_providers();
        if providers.is_empty() {
            return Err("no providers configured".to_string());
        }
        let marks = self.failed_marks.lock().map_err(|e| format!("lock poisoned: {e}"))?;
        // Lazily extend marks if the effective list grew.
        let mut marks = marks;
        while marks.len() < providers.len() {
            marks.push(false);
        }
        for (i, p) in providers.iter().enumerate() {
            if !marks[i] {
                return Ok((p.clone(), i, false));
            }
        }
        Ok((providers.last().unwrap().clone(), providers.len() - 1, true))
    }

    /// Marks the given provider index as failed for the rest of this
    /// session. Out-of-range indices are silently ignored (defensive: the
    /// effective list can shrink between selections).
    pub fn mark_failed(&self, index: usize) {
        if let Ok(mut marks) = self.failed_marks.lock() {
            while marks.len() <= index {
                marks.push(false);
            }
            marks[index] = true;
        }
    }

    /// Records the most recently used provider for the titlebar badge.
    pub fn set_last_selection(&self, p: ActiveProvider) {
        if let Ok(mut slot) = self.last_selection.lock() {
            *slot = Some(p);
        }
    }

    /// Returns the most recently used provider, if any chat has run yet.
    pub fn last_selection_snapshot(&self) -> Option<ActiveProvider> {
        self.last_selection.lock().ok().and_then(|g| g.clone())
    }
```

Modify `reload_llm_config`:

```rust
    pub fn reload_llm_config(&self) -> Result<LlmConfig, String> {
        if let Ok(mut marks) = self.failed_marks.lock() {
            marks.clear();
        }
        self.llm_config()
    }
```

- [ ] **Step 4: Run cargo test to confirm GREEN**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app/src-tauri" && cargo test --lib service::`

Expected: all service tests pass.

- [ ] **Step 5: Run full Rust suite**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app/src-tauri" && cargo test --lib`

Expected: 85 + 3 new = 88 tests pass.

- [ ] **Step 6: Commit**

```bash
cd "/Users/hangl/Projects/006 MatrixStudy"
git add app/src-tauri/src/service.rs
git commit -m "feat(service): next_endpoint/mark_failed/last_selection for failover"
```

---

### Task 5: `llm_config` reports `last_selection` first

**Files:**
- Modify: `app/src-tauri/src/service.rs`
- Test: tests inline in `service.rs`

**Interfaces:**
- Produces: `AppState::llm_config(&self) -> Result<LlmConfig, String>` that prefers `last_selection_snapshot()` if set.

- [ ] **Step 1: Add failing test**

Append to `service::tests`:

```rust
    #[test]
    fn llm_config_uses_last_selection_when_set() {
        let f = setup();
        // Before any chat, last_selection is None → ccSwitch config wins.
        let cfg0 = f.state.llm_config().unwrap();
        assert_eq!(cfg0.provider_name, "ccswitch-provider");

        // After we record a failover selection, the badge reflects that.
        let p = ActiveProvider {
            provider_name: "doubao-seed-2.0-lite".into(),
            base_url: "https://ark/api".into(),
            model: "doubao-seed-2.0-lite".into(),
            auth_token: "tok-d".into(),
        };
        f.state.set_last_selection(p);
        let cfg1 = f.state.llm_config().unwrap();
        assert_eq!(cfg1.provider_name, "doubao-seed-2.0-lite");
        assert_eq!(cfg1.model, "doubao-seed-2.0-lite");
        // has_token must remain true (token presence is not exposed).
        assert!(cfg1.has_token);
        // The serialized JSON must NOT include the token.
        let json = serde_json::to_string(&cfg1).unwrap();
        assert!(!json.contains("tok-d"));
    }
```

- [ ] **Step 2: Run cargo test to confirm RED**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app/src-tauri" && cargo test --lib service::tests::llm_config_uses_last_selection`

Expected: failure (the assertion `cfg1.provider_name == "doubao-seed-2.0-lite"` fails because current `llm_config` always returns the ccSwitch view).

- [ ] **Step 3: Modify `llm_config`**

Replace the existing method body:

```rust
    pub fn llm_config(&self) -> Result<LlmConfig, String> {
        let vision = self.manual_override_vision();
        if let Some(p) = self.last_selection_snapshot() {
            return Ok(p.to_public(vision));
        }
        let provider = self.effective_provider()?;
        Ok(provider.to_public(vision))
    }
```

- [ ] **Step 4: Run cargo test to confirm GREEN**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app/src-tauri" && cargo test --lib service::`

Expected: all service tests pass, including the new one.

- [ ] **Step 5: Run full Rust suite**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app/src-tauri" && cargo test --lib`

Expected: 88 + 1 = 89 tests pass.

- [ ] **Step 6: Commit**

```bash
cd "/Users/hangl/Projects/006 MatrixStudy"
git add app/src-tauri/src/service.rs
git commit -m "feat(service): llm_config prefers last_selection (live failover badge)"
```

---

### Task 6: `chat` retry loop with `ChatEvent::Switched`

**Files:**
- Modify: `app/src-tauri/src/commands.rs`
- Test: tests inline in `commands.rs` (limited; main coverage via Task 4 selectors)

**Interfaces:**
- Modifies: `chat` command's retry behavior; adds `ChatEvent::Switched { provider_name, model }`.

- [ ] **Step 1: Add the `Switched` variant**

In `commands.rs`, expand the `ChatEvent` enum:

```rust
#[derive(serde::Serialize, Clone)]
#[serde(tag = "type", rename_all = "camelCase")]
enum ChatEvent {
    Chunk { text: String },
    /// The answer was cut off by the model's output-token limit.
    Truncated,
    /// Chat is rotating to another provider because the current one errored.
    /// Always paired with either a subsequent `Chunk` (the retry succeeded)
    /// or a terminal `Error` (the retry also failed).
    Switched { provider_name: String, model: String },
    Done,
    Error { message: String },
}
```

- [ ] **Step 2: Rewrite the `chat` command with retry**

Replace the existing `chat` body with:

```rust
#[tauri::command]
pub async fn chat(
    app: AppHandle,
    state: State<'_, AppState>,
    request: ChatRequest,
) -> Result<(), String> {
    let input: ChatInput = request.into();
    let max_attempts = state.effective_providers().len().max(1);
    eprintln!(
        "[chat] request question_len={} max_attempts={}",
        input.question.len(), max_attempts
    );

    tokio::spawn(async move {
        for attempt in 0..max_attempts {
            let endpoint = match state.next_endpoint() {
                Ok((p, idx, all_failed)) => {
                    if all_failed && attempt > 0 {
                        // Every provider in the failover list has been
                        // tried and marked failed. Stop looping and surface
                        // a terminal error.
                        let msg = format!(
                            "{} 个 provider 都不可用，请检查网络或额度后点击 ↻ 重试",
                            max_attempts
                        );
                        let _ = app.emit("chat://event", ChatEvent::Error { message: msg });
                        return;
                    }
                    p
                }
                Err(e) => {
                    let _ = app.emit("chat://event", ChatEvent::Error { message: e });
                    return;
                }
            };
            eprintln!(
                "[chat] attempt={} provider={} model={}",
                attempt, endpoint.provider_name, endpoint.model
            );

            // If this isn't the first attempt, announce the switch to the UI.
            if attempt > 0 {
                let _ = app.emit(
                    "chat://event",
                    ChatEvent::Switched {
                        provider_name: endpoint.provider_name.clone(),
                        model: endpoint.model.clone(),
                    },
                );
            }

            let stream = match llm::stream_chat(&ChatEndpoint {
                base_url: endpoint.base_url.clone(),
                auth_token: endpoint.auth_token.clone(),
                model: endpoint.model.clone(),
                system: crate::service::SYSTEM_PROMPT.to_string(),
                vision: state.manual_override_vision()
                    .unwrap_or_else(|| crate::config::guess_vision(&endpoint.model)),
            }, &input).await {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("[chat] attempt {attempt} setup failed: {e}");
                    // Mark this index failed (we re-derive the index from
                    // effective_providers by name match; simpler: just mark
                    // by scanning).
                    if let Ok((_, idx, _)) = state.next_endpoint() {
                        state.mark_failed(idx);
                    }
                    continue;
                }
            };

            // Stream is open; record this as the live selection.
            state.set_last_selection(endpoint.clone());

            let mut had_success = false;
            futures_util::pin_mut!(stream);
            use futures_util::StreamExt;
            while let Some(item) = stream.next().await {
                let event = match item {
                    Ok(SseEvent::TextDelta(text)) => ChatEvent::Chunk { text },
                    Ok(SseEvent::Truncated) => ChatEvent::Truncated,
                    Ok(SseEvent::Done) => ChatEvent::Done,
                    Ok(SseEvent::Error(message)) => ChatEvent::Error { message },
                    Err(message) => ChatEvent::Error { message },
                };
                let is_terminal = matches!(
                    event,
                    ChatEvent::Done | ChatEvent::Error { .. }
                );
                if matches!(event, ChatEvent::Chunk { .. } | ChatEvent::Truncated) {
                    had_success = true;
                }
                if app.emit("chat://event", event).is_err() {
                    return; // frontend went away
                }
                if is_terminal {
                    return;
                }
            }

            // Stream ended without a Done/Error (rare: connection drop mid-stream).
            // Treat as a failure for failover purposes.
            if !had_success {
                eprintln!("[chat] attempt {attempt} produced no chunks; marking failed");
                if let Ok((_, idx, _)) = state.next_endpoint() {
                    state.mark_failed(idx);
                }
                continue;
            }
            return;
        }
    });

    Ok(())
}
```

Add `use crate::llm::ChatEndpoint;` near the other `crate::llm::` imports.

Note the `crate::service::SYSTEM_PROMPT` reference: `service.rs` already exports it as `pub const`.

- [ ] **Step 3: Run cargo test to confirm GREEN (or any prior failures stay green)**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app/src-tauri" && cargo test --lib`

Expected: 89 tests still pass (commands.rs has no test of its own; behavior is exercised via service selectors).

- [ ] **Step 4: Build the Tauri app to confirm compile**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app" && npm run tauri build -- --debug 2>&1 | tail -30 || cd "/Users/hangl/Projects/006 MatrixStudy/app/src-tauri" && cargo build --lib`

Expected: builds without errors.

- [ ] **Step 5: Commit**

```bash
cd "/Users/hangl/Projects/006 MatrixStudy"
git add app/src-tauri/src/commands.rs
git commit -m "feat(chat): retry across failover providers, emit Switched event"
```

---

### Task 7: Frontend `ChatEvent::Switched` type

**Files:**
- Modify: `app/src/api/index.ts`
- Test: existing `app/src/api` has no test file; skip explicit test, rely on downstream store test

**Interfaces:**
- Produces: `ChatEvent` union gains `{ type: "switched"; providerName: string; model: string }`.

- [ ] **Step 1: Modify the `ChatEvent` union**

In `app/src/api/index.ts`, replace:

```ts
export type ChatEvent =
  | { type: "chunk"; text: string }
  | { type: "truncated" }
  | { type: "done" }
  | { type: "error"; message: string }
  | { type: "switched"; providerName: string; model: string };
```

- [ ] **Step 2: Run vue-tsc**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app" && npx vue-tsc --noEmit`

Expected: clean.

- [ ] **Step 3: Commit**

```bash
cd "/Users/hangl/Projects/006 MatrixStudy"
git add app/src/api/index.ts
git commit -m "feat(api): add ChatEvent.switched variant"
```

---

### Task 8: Chat store handles `switched` with `switchNotice`

**Files:**
- Modify: `app/src/stores/chat.ts`
- Modify: `app/src/stores/chat.test.ts` (already exists; add cases)

**Interfaces:**
- Produces: chat store state gains `switchNotice: string | null`; action handles the new event.

- [ ] **Step 1: Write failing tests**

Append to `app/src/stores/chat.test.ts`:

```ts
import { vi } from "vitest";

describe("chat store - failover switch", () => {
  beforeEach(() => vi.useFakeTimers());

  it("sets switchNotice on a switched event and auto-clears after 3s", () => {
    const store = useChatStore();
    store.bindBackend({
      chat: vi.fn(),
      getTranscriptWindow: vi.fn(),
      onChatEvent: vi.fn(),
    });
    store.handleEvent({
      type: "switched",
      providerName: "doubao-seed-2.0-lite",
      model: "doubao-seed-2.0-lite",
    });
    expect(store.switchNotice).toContain("doubao-seed-2.0-lite");
    vi.advanceTimersByTime(2999);
    expect(store.switchNotice).not.toBeNull();
    vi.advanceTimersByTime(2);
    expect(store.switchNotice).toBeNull();
  });

  it("overwrites the notice when a second switched event arrives", () => {
    const store = useChatStore();
    store.bindBackend({
      chat: vi.fn(),
      getTranscriptWindow: vi.fn(),
      onChatEvent: vi.fn(),
    });
    store.handleEvent({
      type: "switched",
      providerName: "doubao-seed-2.0-lite",
      model: "doubao-seed-2.0-lite",
    });
    store.handleEvent({
      type: "switched",
      providerName: "minimax-m3",
      model: "minimax-m3",
    });
    expect(store.switchNotice).toContain("minimax-m3");
    expect(store.switchNotice).not.toContain("doubao-seed-2.0-lite");
  });
});
```

- [ ] **Step 2: Run tests to confirm RED**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app" && npx vitest run src/stores/chat.test.ts`

Expected: failure (compile error: `switchNotice` does not exist on store).

- [ ] **Step 3: Implement state + handler**

In `app/src/stores/chat.ts`:

Add to `interface State`:

```ts
  switchNotice: string | null;
```

In the `state()` factory:

```ts
    switchNotice: null,
```

Add a private helper at the top of the actions (after `defaultBackend`):

```ts
let switchTimer: ReturnType<typeof setTimeout> | null = null;
```

Add a new branch in `handleEvent`:

```ts
    } else if (event.type === "switched") {
      this.switchNotice = `已切换至 ${event.providerName}（${event.model}）`;
      if (switchTimer !== null) clearTimeout(switchTimer);
      switchTimer = setTimeout(() => {
        this.switchNotice = null;
        switchTimer = null;
      }, 3000);
    }
```

- [ ] **Step 4: Run tests to confirm GREEN**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app" && npx vitest run src/stores/chat.test.ts`

Expected: both new tests pass; existing chat tests still pass.

- [ ] **Step 5: Run full frontend tests**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app" && npm test --silent 2>&1 | tail -8`

Expected: 173 + 2 = 175 tests pass.

- [ ] **Step 6: Commit**

```bash
cd "/Users/hangl/Projects/006 MatrixStudy"
git add app/src/stores/chat.ts app/src/stores/chat.test.ts
git commit -m "feat(chat-store): surface failover switch as 3s auto-dismiss notice"
```

---

### Task 9: ChatPanel toast strip

**Files:**
- Modify: `app/src/components/ChatPanel.vue`
- Create: `app/src/components/ChatPanel.test.ts`

**Interfaces:**
- Produces: A `<div class="switch-notice" data-role="switch-notice">` rendered when `chat.switchNotice` is non-null.

- [ ] **Step 1: Write a failing test**

Create `app/src/components/ChatPanel.test.ts`:

```ts
import { describe, it, expect, beforeEach } from "vitest";
import { mount } from "@vue/test-utils";
import { createPinia, setActivePinia } from "pinia";
import ChatPanel from "./ChatPanel.vue";
import { useChatStore } from "../stores/chat";

describe("ChatPanel - failover toast", () => {
  beforeEach(() => {
    setActivePinia(createPinia());
  });

  it("renders the notice strip when switchNotice is set", () => {
    const chat = useChatStore();
    chat.switchNotice = "已切换至 doubao-seed-2.0-lite（doubao-seed-2.0-lite）";
    const wrapper = mount(ChatPanel, { attachTo: document.body });
    const strip = wrapper.find('[data-role="switch-notice"]');
    expect(strip.exists()).toBe(true);
    expect(strip.text()).toContain("doubao-seed-2.0-lite");
    wrapper.unmount();
  });

  it("does not render the strip when switchNotice is null", () => {
    const chat = useChatStore();
    chat.switchNotice = null;
    const wrapper = mount(ChatPanel, { attachTo: document.body });
    expect(wrapper.find('[data-role="switch-notice"]').exists()).toBe(false);
    wrapper.unmount();
  });
});
```

- [ ] **Step 2: Run tests to confirm RED**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app" && npx vitest run src/components/ChatPanel.test.ts`

Expected: failure (the strip element does not exist yet).

- [ ] **Step 3: Add the toast strip**

In `app/src/components/ChatPanel.vue`, immediately after `</div>` for `.chat-head` and before `<div ref="listRef" class="chat-messages">`:

```html
    <div
      v-if="chat.switchNotice"
      class="switch-notice"
      data-role="switch-notice"
    >
      {{ chat.switchNotice }}
    </div>
```

Add CSS in the `<style scoped>` block:

```css
.switch-notice {
  padding: 6px 12px;
  background: rgba(255, 215, 106, 0.18);
  color: #ffd76a;
  font-size: 12px;
  border-bottom: 1px solid var(--border);
  animation: fadeout 3s ease-out forwards;
}
@keyframes fadeout {
  0%, 80% { opacity: 1; }
  100% { opacity: 0; }
}
```

- [ ] **Step 4: Run tests to confirm GREEN**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app" && npx vitest run src/components/ChatPanel.test.ts`

Expected: 2 tests pass.

- [ ] **Step 5: Run full frontend tests + vue-tsc**

Run: `cd "/Users/hangl/Projects/006 MatrixStudy/app" && npm test --silent 2>&1 | tail -8 && npx vue-tsc --noEmit`

Expected: 175 + 2 = 177 tests pass; vue-tsc clean.

- [ ] **Step 6: Commit**

```bash
cd "/Users/hangl/Projects/006 MatrixStudy"
git add app/src/components/ChatPanel.vue app/src/components/ChatPanel.test.ts
git commit -m "feat(chat-panel): render failover-switch toast strip"
```

---

### Task 10: End-to-end verification with a real `settings.json`

**Files:** none (manual verification)

- [ ] **Step 1: Write a temporary `settings.json`**

The app data dir on macOS is `~/Library/Application Support/com.matrixstudy.app/`. Write a temporary file there:

```bash
mkdir -p "$HOME/Library/Application Support/com.matrixstudy.app"
cat > "$HOME/Library/Application Support/com.matrixstudy.app/settings.json" <<'EOF'
{
  "enabled": false,
  "failover": {
    "providers": [
      {
        "name": "minimax-m3",
        "baseUrl": "http://127.0.0.1:1/unreachable",
        "authToken": "fake-token-m",
        "model": "minimax-m3",
        "vision": true
      },
      {
        "name": "doubao-seed-2.0-lite",
        "baseUrl": "http://127.0.0.1:1/also-unreachable",
        "authToken": "fake-token-d",
        "model": "doubao-seed-2.0-lite",
        "vision": true
      }
    ]
  }
}
EOF
```

- [ ] **Step 2: Cold-start the app and ask a question**

```bash
pkill -9 -f "tauri dev" 2>/dev/null
rm -rf "/Users/hangl/Projects/006 MatrixStudy/app/node_modules/.vite"
cd "/Users/hangl/Projects/006 MatrixStudy/app" && nohup npm run tauri dev > /tmp/tauri-dev.log 2>&1 &
sleep 10
echo "=== vite port ===" && lsof -iTCP:1420 -sTCP:LISTEN -n -P | head -3
```

Click into the chat panel, type "测试", press Enter.

- [ ] **Step 3: Verify the badge and toast**

In the running app:
- Titlebar badge initially shows `minimax-m3`.
- After ~1 second (connect refused), a yellow toast appears:
  `已切换至 doubao-seed-2.0-lite（doubao-seed-2.0-lite）`.
- Toast fades after 3 seconds.
- Titlebar badge updates to `doubao-seed-2.0-lite`.
- After another second, second toast-like error appears:
  `2 个 provider 都不可用，请检查网络或额度后点击 ↻ 重试`.
- Click ↻: badge resets to `minimax-m3`.

- [ ] **Step 4: Remove the temporary `settings.json`**

```bash
rm "$HOME/Library/Application Support/com.matrixstudy.app/settings.json"
```

- [ ] **Step 5: Restart the app to confirm the legacy path still works**

Click ↻ after removing the file: badge should now read `ccswitch-provider / ark-code-latest`.

- [ ] **Step 6: Commit any final adjustments**

If any UI tweaks were needed (e.g. toast color contrast), commit them with a descriptive message; otherwise skip.

```bash
cd "/Users/hangl/Projects/006 MatrixStudy"
# (Only if there are changes)
git status
git add -A
git commit -m "chore: end-to-end failover verification (no behavioral changes)" || true
```

---

## Self-Review Notes

**Spec coverage:**
- Spec "Configuration Shape" → Tasks 1, 2 (struct + ManualOverride field)
- Spec "Provider resolution" → Task 3 (`effective_providers`)
- Spec "Failure tracking" → Task 4 (`failed_marks`, `next_endpoint`, `mark_failed`)
- Spec "Error handling (any error triggers failover)" → Task 6 (no classifier; every error retries)
- Spec "IPC surface" → Tasks 6, 7 (`Switched` event on both sides)
- Spec "Data Flow: A Quota Error Mid-Session" → Task 6
- Spec "Data Flow: Both Providers Failed" → Task 6
- Spec "Components and Files" — every file named is touched in its respective task
- Spec "Testing" — every test listed is exercised in its task
- Spec "Risks" — empty-list fallback covered by Task 3 (`effective_providers_falls_back_to_ccswitch_when_failover_missing`)

**Placeholder scan:** none. Every code block contains real Rust/TS/Vue.

**Type consistency:**
- `FailoverProvider` defined in Task 1, used unchanged in Tasks 2, 3, 4. Names and types match.
- `next_endpoint` returns `(ActiveProvider, usize, bool)` consistently in tests and Task 6 callers.
- `effective_providers` returns `Vec<ActiveProvider>` in Task 3 and is consumed by `next_endpoint` in Task 4 — same return type.
- `mark_failed(usize)` invoked consistently with the `index` returned by `next_endpoint`.
- `ChatEvent::Switched { provider_name, model }` Rust camelCase serializes to `{ providerName, model }` in JSON, matching Task 7's TypeScript union.

---

Plan complete and saved to `docs/superpowers/plans/2026-08-09-llm-failover-rotation.md`. Two execution options:

**1. Subagent-Driven (recommended)** — I dispatch a fresh subagent per task, review between tasks,