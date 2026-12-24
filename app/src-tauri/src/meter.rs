//! Token estimation and context-pressure decisions for compaction.
//!
//! Mirrors DSH's approach at desktop scale: one estimate used by every decision,
//! calibrated from the provider's own reported usage when it is available, and a
//! fixed heuristic otherwise (Chinese is ~1.6 characters per token).

/// Stable local namespace for each gateway and model. Ignore URL user info,
/// query and fragment; those are not part of the calibration identity.
pub(crate) fn calibration_key(base_url: &str, model: &str) -> String {
    let gateway = reqwest::Url::parse(base_url).ok().map(|mut url| {
        let _ = url.set_username("");
        let _ = url.set_password(None);
        url.set_query(None);
        url.set_fragment(None);
        url.to_string()
    }).unwrap_or_default();
    // FNV-1a is a stable namespace hash, not a security or integrity check.
    let hash = gateway.trim_end_matches('/').bytes().chain([0]).chain(model.bytes())
        .fold(0xcbf29ce484222325u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
    format!("chars_per_token.v1.{hash:016x}")
}

/// Fallback ratio for Chinese text when the provider has not reported usage yet.
pub const DEFAULT_CHARS_PER_TOKEN: f64 = 1.6;

/// Per-message and per-block overhead (role tags, separators) in tokens.
pub const MESSAGE_OVERHEAD: usize = 8;

/// Coarse token estimate for one block of text.
pub fn estimate_tokens(text: &str, chars_per_token: f64) -> usize {
    let chars = text.chars().count();
    if chars == 0 {
        return 0;
    }
    let ratio = if chars_per_token > 0.1 {
        chars_per_token
    } else {
        DEFAULT_CHARS_PER_TOKEN
    };
    (chars as f64 / ratio).ceil() as usize + MESSAGE_OVERHEAD
}

/// Pressure = estimated input tokens / model context window (0..).
pub fn pressure(estimated_tokens: usize, context_limit: usize) -> f64 {
    if context_limit == 0 {
        return 0.0;
    }
    estimated_tokens as f64 / context_limit as f64
}

/// Compaction triggers at this pressure (DSH default: 0.8).
pub const COMPACT_THRESHOLD: f64 = 0.8;

/// How much of the window the *recent* tail should occupy after compaction
/// (DSH default: 0.16). The rest of the freed space becomes a summary.
pub const RETAIN_RATIO: f64 = 0.16;

pub fn should_compact(p: f64) -> bool {
    p >= COMPACT_THRESHOLD
}

/// Updates the calibrated characters-per-token ratio with one observed sample.
/// `chars` is the request size we sent, `tokens` the provider's `input_tokens`.
pub fn calibrate(current: f64, chars: usize, tokens: usize) -> f64 {
    if chars == 0 || tokens == 0 {
        return current;
    }
    let sample = chars as f64 / tokens as f64;
    // ignore absurd samples (provider caching / counting quirks)
    if !(0.5..=8.0).contains(&sample) {
        return current;
    }
    // exponential smoothing: the first sample seeds the estimate
    if current <= 0.0 {
        sample
    } else {
        current * 0.7 + sample * 0.3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates_chinese_text_with_the_default_ratio() {
        // 16 chars / 1.6 = 10 tokens + overhead
        assert_eq!(estimate_tokens(&"矩".repeat(16), DEFAULT_CHARS_PER_TOKEN), 18);
        assert_eq!(estimate_tokens("", DEFAULT_CHARS_PER_TOKEN), 0);
    }

    #[test]
    fn estimate_grows_with_the_text() {
        let short = estimate_tokens("短句", 1.6);
        let long = estimate_tokens(&"很长的一段话".repeat(50), 1.6);
        assert!(long > short);
    }

    #[test]
    fn pressure_is_ratio_to_the_window() {
        assert!((pressure(80_000, 100_000) - 0.8).abs() < 1e-9);
        assert_eq!(pressure(10, 0), 0.0);
    }

    #[test]
    fn compaction_triggers_at_the_threshold() {
        assert!(!should_compact(0.79));
        assert!(should_compact(0.8));
        assert!(should_compact(0.95));
    }

    #[test]
    fn calibration_converges_toward_observed_samples() {
        // provider says 100 tokens for 160 chars -> 1.6 chars/token
        let r = calibrate(0.0, 160, 100);
        assert!((r - 1.6).abs() < 1e-9, "{r}");
        // a much denser sample pulls the estimate down but not all the way at once
        let r2 = calibrate(r, 100, 100); // 1.0 chars/token
        assert!(r2 < r && r2 > 1.0, "{r2}");
    }

    #[test]
    fn calibration_ignores_absurd_samples() {
        assert_eq!(calibrate(1.6, 100, 1), 1.6, "cached/odd usage must not skew it");
        assert_eq!(calibrate(1.6, 0, 100), 1.6);
        assert_eq!(calibrate(1.6, 100, 0), 1.6);
    }
}
