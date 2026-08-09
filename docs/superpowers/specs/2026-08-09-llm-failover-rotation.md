# LLM Failover Rotation (App-Managed Two-Provider Config)

**Date:** 2026-08-09
**Status:** Draft

## Problem

The chat command always calls the single "current" provider configured in
ccSwitch (`~/.claude/settings.json`). When that provider's coding-plan quota
is exhausted (HTTP 429 / quota error) or its gateway errors out, the
question fails immediately with no recovery. We want automatic rotation
between two configured providers (`minimax-m3` and `doubao-seed-2.0-lite`)
so a quota-exhausted provider does not block study sessions.

## Goals

- Chat failures (any non-success response from upstream) transparently fall
  through to the other configured provider.
- Both providers are configured in **the app's own `settings.json`** under a
  new field. No ccSwitch failover-queue integration.
- The currently-active provider is visible in the titlebar badge at all
  times; switching produces a 3-second toast so the user knows what
  happened.
- Reloading config (clicking the existing ↻ button) resets the failed mark
  so a manually-restored provider is retried.
- Failover triggers on **any** error from the upstream API — including quota
  exhaustion (HTTP 429, `quota_exceeded`, `rate_limit`, billing errors).
  There is no separate "permanent" failure mode: we always have two
  providers to try.

## Non-Goals

- No integration with ccSwitch's failover queue, proxy, or takeover mode.
  ccSwitch's role is unchanged: it still writes `~/.claude/settings.json` as
  before, and we still respect that file as a "current provider" baseline
  when the app has no failover config.
- No UI for editing the failover list. Users edit `settings.json` (or the
  future settings panel — out of scope here) directly.
- We do not persist failure marks across process restarts (session-local
  only; reload re-reads `settings.json`).
- No third candidate. The list is exactly two entries.

## Configuration Shape

`settings.json` gains one new optional field `failover` on the existing
`ManualOverride` payload (or as a separate sibling field — see
"Implementation choice" below):

```json
{
  "enabled": false,
  "failover": {
    "providers": [
      {
        "name": "minimax-m3",
        "baseUrl": "https://minimax.example/api",
        "authToken": "sk-...",
        "model": "minimax-m3",
        "vision": true
      },
      {
        "name": "doubao-seed-2.0-lite",
        "baseUrl": "https://ark.cn-beijing.volces.com/api/coding",
        "authToken": "...",
        "model": "doubao-seed-2.0-lite",
        "vision": true
      }
    ]
  }
}
```

Behavior:

- If `failover.providers` is **missing or empty**, the app behaves exactly
  as today: read ccSwitch active provider from `~/.claude/settings.json`,
  use it once, surface errors as-is. No regression for existing setups.
- If `failover.providers` has **one entry**, that entry is used as a single
  provider (no rotation possible; errors surface as-is).
- If `failover.providers` has **two or more entries**, the app uses the
  first entry as the initial endpoint and rotates to subsequent entries on
  error. **Today we only support exactly two entries**; anything beyond two
  is accepted in the schema but only the first two are consulted (avoids
  unbounded retry loops).

The two specific models we expect to ship with are
`minimax-m3` and `doubao-seed-2.0-lite`, in that order — the user has
both as coding-plan subscriptions and wants them to swap when one runs
out of quota.

## Architecture

```
chat() command
  → service::next_endpoint()   selects first non-failed provider from failover list
  → llm::stream_chat(endpoint)
  → on any error:
    mark_failed(index)
    if another provider available → emit ChatEvent::Switched + try next
    else                          → emit ChatEvent::Error, stop
```

### Provider resolution (Rust side, no new IPC)

A new module-level struct `FailoverConfig` and `FailoverProvider`:

```rust
pub struct FailoverProvider {
    pub name: String,
    pub base_url: String,
    pub auth_token: String,
    pub model: String,
    pub vision: bool,
}

pub struct FailoverConfig {
    pub providers: Vec<FailoverProvider>,
}
```

Loaded from `app_data_dir/settings.json` (same file as `ManualOverride`).
If absent, the failover chain is empty and the app uses the legacy
ccSwitch path.

Loading logic:

```rust
fn load_failover(app_data_dir: &Path) -> Option<FailoverConfig> {
    ManualOverride::load(&app_data_dir.join("settings.json"))
        .ok()
        .flatten()
        .and_then(|ov| ov.failover)
        .filter(|f| !f.providers.is_empty())
}
```

`ManualOverride` gains an optional `failover: Option<FailoverConfig>` field
(serialized as `failover` only when present; defaults to `None` for old
files). `save_manual_override` writes it as part of the JSON.

### Failure tracking (session-local)

`AppState` gains a `Mutex<Vec<bool>>` named `failed_marks` paralleling the
two-entry failover list length. `next_endpoint()` returns the first entry
whose mark is `false`. If both are `true`, returns the **last** entry with
`all_failed: true`.

`reload_llm_config()` resets the marks to all-`false`.

### Error handling (any error triggers failover)

The original spec had a Retryable/Permanent classifier. With exactly two
candidates and no risk of looping past `providers.len()` attempts, we
**drop the classifier entirely**: any error from `stream_chat` is
`mark_failed` and we move to the next provider. The only non-error exit is
a successful stream start.

This is a deliberate simplification for v1: it matches the user's request
("只要发生 API 返回错误就切换") and avoids special-casing rate-limit vs.
permanent-4xx semantics. Future iterations may reintroduce the classifier
once we have three or more candidates or once we observe false-positive
switches.

### IPC surface (frontend-visible changes)

`ChatEvent` gains one variant:

```ts
type ChatEvent =
  | { type: "chunk"; text: string }
  | { type: "truncated" }
  | { type: "done" }
  | { type: "error"; message: string }
  | { type: "switched"; providerName: string; model: string };
```

`switched` fires once per chat attempt when we move to the next provider,
before the `error` (if the second attempt also fails) or alongside the
first chunk (if it succeeds).

`LlmConfig` is unchanged in shape but its semantics shift: when failover is
active, `providerName` and `model` reflect the **most recently used**
provider, not necessarily the ccSwitch active one. We store the last
selection in a `Mutex<Option<ProviderSelection>>` on `AppState` and read it
in `llm_config()`.

## Components and Files

- `app/src-tauri/src/failover.rs` (NEW)
  - `FailoverProvider` and `FailoverConfig` structs (camelCase serde).
  - `parse_failover(json: &str) -> Result<FailoverConfig, String>` for
    direct JSON parsing (tests use this; production goes through
    `ManualOverride`).
  - `first_two_or_none(cfg: &FailoverConfig) -> [Option<FailoverProvider>; 2]`
    returning the first two entries (or fewer if the list is shorter).
- `app/src-tauri/src/settings.rs`
  - Add `pub failover: Option<FailoverConfig>` to `ManualOverride`
    (defaults to `None`).
  - Round-trip test: write a `ManualOverride` with failover, read it back,
    confirm equality.
- `app/src-tauri/src/service.rs`
  - `AppState` gains `Mutex<Vec<bool>> failed_marks` and
    `Mutex<Option<ActiveProvider>> last_selection`.
  - Add `effective_providers() -> Vec<ActiveProvider>`:
    - If failover config has ≥ 1 entry, return those providers converted
      to `ActiveProvider` (first two only).
    - Else, fall back to `effective_provider()` (the legacy single
      ccSwitch-derived provider).
  - Add `next_endpoint() -> Result<(ActiveProvider, usize, bool), String>`:
    - Iterates `effective_providers()`, skips indices where
      `failed_marks[i]` is true. If none match, returns last index with
      `all_failed = true`.
  - Add `mark_failed(index: usize)`.
  - `chat_endpoint()` is replaced by `next_endpoint()` for production use;
    the legacy method stays for tests that only exercise the ccSwitch path.
  - `reload_llm_config()` resets `failed_marks` to `vec![false; n]`.
  - `llm_config()` reads `last_selection` if set, otherwise derives the
    public view from `effective_providers()[0]` (or the ccSwitch fallback).
- `app/src-tauri/src/commands.rs`
  - `chat` calls `next_endpoint()`; on any `stream_chat` error, calls
    `mark_failed(index)` and emits `ChatEvent::Switched { providerName,
    model }`, then retries with `next_endpoint()`. Loops up to
    `effective_providers().len()` times. On final failure (or
    `all_failed`), emits `ChatEvent::Error { message }` and stops.
  - On successful stream start, store the chosen endpoint in
    `last_selection`.
- `app/src/api/index.ts`
  - Add `{ type: "switched"; providerName: string; model: string }` to
    `ChatEvent`.
- `app/src/stores/chat.ts`
  - Add `switchNotice: string | null` state; set on `switched` event;
    cleared after 3 seconds via `setTimeout`.
- `app/src/components/ChatPanel.vue`
  - Render a dismissable toast below `chat-head` when `switchNotice` is
    set.
- `app/src/App.vue` (titlebar badge)
  - When failover is active, the badge displays the most recent
    `switched.providerName`/`model`; otherwise it shows the ccSwitch
    derived config as today.

## Data Flow: A Quota Error Mid-Session

1. User clicks Send. `chat.send()` invokes `chat`.
2. `commands::chat` calls `next_endpoint()` →
   `(provider[0] = minimax-m3, 0, false)`.
3. `stream_chat(provider[0])` returns `Err(...)` (HTTP 429 from the
   `minimax` coding-plan endpoint saying quota exhausted).
4. `mark_failed(0)`. `failed_marks = [true, false]`.
5. Emit `ChatEvent::Switched { providerName: "doubao-seed-2.0-lite",
   model: "doubao-seed-2.0-lite" }`. Frontend shows the toast.
6. Loop iteration 2. `next_endpoint()` → `(provider[1] = doubao-seed, 1,
   false)`.
7. `stream_chat(provider[1])` succeeds. Chunks stream normally.
   `last_selection = provider[1]`.
8. `get_llm_config()` now returns the `doubao-seed` view (provider name
   and model).

## Data Flow: Both Providers Failed

1. `next_endpoint()` returns `(provider[1], 1, true)`.
2. Stream attempt fails. `mark_failed(1)`. `failed_marks = [true, true]`.
3. Loop iteration 3. `next_endpoint()` returns `(provider[1], 1, true)`
   again (last available).
4. `commands::chat` detects `all_failed` and emits
   `ChatEvent::Error { message: format!("两个 provider 都不可用: {last_err}") }`.
5. The frontend shows the error in the chat bubble; the badge stays on the
   last attempted provider until reload.

## Testing

`failover.rs`:
- `parse_failover_extracts_two_providers`
- `parse_failover_accepts_single_provider`
- `parse_failover_rejects_empty_providers_array`
- `parse_failover_rejects_missing_token_or_model`
- `parse_failover_tolerates_extra_fields`
- `first_two_returns_both_when_two_provided`
- `first_two_returns_one_when_only_one_provided`
- `first_two_returns_none_when_empty`

`settings.rs`:
- `failover_round_trips_through_save_and_load` — write a
  `ManualOverride` with `failover`, read it back, verify equality.
- `failover_defaults_to_none_when_field_absent` — old-format JSON
  (no `failover` key) loads cleanly with `failover == None`.

`service.rs`:
- `effective_providers_uses_failover_when_configured`
- `effective_providers_falls_back_to_ccswitch_when_failover_missing`
- `effective_providers_caps_at_two_entries`
- `next_endpoint_skips_marked_failed`
- `next_endpoint_returns_last_with_all_failed_when_both_marked`
- `reload_llm_config_resets_failed_marks`
- `manual_override_settings_loads_failover_block`

`commands.rs` / end-to-end:
- The chat retry loop is exercised by mocking `llm::stream_chat` to return
  failures; covered indirectly by integration tests on the service-level
  `next_endpoint`/`mark_failed` pair (which the commands call).

## Risks

- Saving the override file wipes the failover block if the frontend does
  not send it. The frontend always sends the full current state, so this
  is mitigated, but worth a guard test: `save` then `load` of an override
  without `failover` produces an override with `failover: None` (not a
  panic).
- Token storage: `auth_token` joins the existing 0600-permission settings
  file, which already contains manual-override tokens. No new storage
  concerns.
- If a provider's token in `settings.json` is wrong (typo, expired), the
  first attempt fails and we switch — that is exactly the intended
  behavior.