use serde::Deserialize;

#[derive(Debug, Deserialize, serde::Serialize, Clone)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    #[serde(default)]
    pub text: String,
}

/// One subtitle line, shaped for the frontend (camelCase over IPC).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// Whisper hallucinations that show up regardless of the audio content.
const BOILERPLATE: &[&str] = &[
    "请不吝点赞",
    "点赞 订阅 转发 打赏",
    "订阅 转发 打赏",
    "打赏支持",
    "明镜与点点栏目",
    "明镜与点栏目",
    "点栏目",
    "字幕由amara",
    "amara.org",
    "字幕提供",
    "中文字幕",
    "感谢观看",
    "谢谢观看",
    "请订阅",
];

/// Whisper also emits purely repetitive junk ("楼档楼档楼档…", "担担担担…")
/// when the audio is unclear; those carry no information and pollute retrieval.
fn is_repetition(text: &str) -> bool {
    let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    if chars.len() < 6 {
        return false;
    }
    let mut run = 1usize;
    for w in chars.windows(2) {
        if w[0] == w[1] {
            run += 1;
            if run >= 4 {
                return true;
            }
        } else {
            run = 1;
        }
    }
    let unique: std::collections::HashSet<char> = chars.iter().copied().collect();
    unique.len() <= 2
}

fn is_boilerplate(text: &str) -> bool {
    let lower = text.to_lowercase();
    BOILERPLATE.iter().any(|b| lower.contains(b))
}

#[derive(Debug, Deserialize)]
pub struct Transcript {
    #[serde(default)]
    pub segments: Vec<Segment>,
}

impl Transcript {
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        // Whisper/faster-whisper serialize non-finite floats as bare
        // `NaN`/`Infinity`/`-Infinity`, which are not valid JSON and make
        // serde_json fail. We don't use those fields, so replace the bare
        // tokens with `null` before parsing. We only match them as JSON values
        // (i.e. after a `:` or `,` and optional whitespace) to avoid touching
        // the literal letters inside strings.
        let bytes = json.as_bytes();
        let tokens: [(&[u8], &[u8]); 3] = [
            (b"-Infinity", b"null"),
            (b"Infinity", b"null"),
            (b"NaN", b"null"),
        ];
        let mut cleaned: Vec<u8> = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            let mut matched = None;
            // Only attempt a match at a position that could begin a JSON
            // number/value token.
            if matches!(bytes[i], b'N' | b'I' | b'-') {
                for (tok, rep) in &tokens {
                    if bytes[i..].starts_with(tok) {
                        // Must look like a JSON value: preceded by `:` or `,`
                        // (skipping whitespace), and followed by a terminator.
                        let before_ok = {
                            let mut j = i;
                            loop {
                                if j == 0 {
                                    break true;
                                }
                                j -= 1;
                                match bytes[j] {
                                    b' ' | b'\t' | b'\n' | b'\r' => continue,
                                    b':' | b',' | b'[' => break true,
                                    _ => break false,
                                }
                            }
                        };
                        let after = i + tok.len();
                        let after_ok = after >= bytes.len()
                            || matches!(
                                bytes[after],
                                b',' | b'}' | b']' | b' ' | b'\n' | b'\r' | b'\t'
                            );
                        if before_ok && after_ok {
                            matched = Some((tok.len(), rep));
                            break;
                        }
                    }
                }
            }
            if let Some((len, rep)) = matched {
                cleaned.extend_from_slice(rep);
                i += len;
            } else {
                cleaned.push(bytes[i]);
                i += 1;
            }
        }
        let mut transcript: Transcript = serde_json::from_slice(&cleaned)?;
        // Whisper's systematic homophone errors are fixed at the single point
        // where a transcript enters the app, so subtitles, retrieval and the
        // ±2 min context all see the corrected text.
        for seg in &mut transcript.segments {
            if !seg.text.trim().is_empty() {
                seg.text = crate::corrections::correct(&seg.text);
            }
        }
        // Drop hallucinated segments here, once, so captions, retrieval and the
        // ±2 min context all agree instead of each filtering separately.
        transcript
            .segments
            .retain(|seg| !is_boilerplate(&seg.text) && !is_repetition(&seg.text));
        Ok(transcript)
    }

    /// Subtitle lines: blank and hallucinated segments removed, timestamps sane.
    pub fn lines(&self) -> Vec<Line> {
        self.segments
            .iter()
            .filter_map(|seg| {
                let text = seg.text.trim().to_string();
                if text.is_empty() || is_boilerplate(&text) {
                    return None;
                }
                Some(Line {
                    start: seg.start,
                    end: seg.end.max(seg.start),
                    text,
                })
            })
            .collect()
    }

    /// Concatenates the text of every segment overlapping the half-open
    /// window [center - before, center + after).
    ///
    /// A segment [start, end) overlaps [lo, hi) when start < hi && end > lo.
    /// Zero-length segments (end <= start) never contribute.
    pub fn window_text(&self, center: f64, before: f64, after: f64) -> String {
        let lo = center - before;
        let hi = center + after;
        let mut out = String::new();
        for seg in &self.segments {
            if seg.end > seg.start && seg.start < hi && seg.end > lo {
                out.push_str(&seg.text);
            }
        }
        out
    }
}

/// Transcripts live next to the videos as `pNN_result.json` (preferred) or the
/// long `pNN - 【…】 …_result.json` variant produced by the downloader.
/// Looks up a localized transcript next to the original one
/// (`<episode>_zh_result.json`, or `<episode> <title>_zh_result.json`).
pub fn find_localized(
    dir: &std::path::Path,
    episode_id: &str,
    lang: &str,
) -> Option<std::path::PathBuf> {
    let suffix = format!("_{lang}_result.json");
    let short = dir.join(format!("{episode_id}{suffix}"));
    if short.exists() {
        return Some(short);
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path.file_name()?.to_str()?;
        if name.starts_with(&format!("{episode_id} ")) && name.ends_with(&suffix) {
            return Some(path);
        }
    }
    None
}

pub fn find_file(dir: &std::path::Path, episode_id: &str) -> Option<std::path::PathBuf> {
    let short = dir.join(format!("{episode_id}_result.json"));
    if short.exists() {
        return Some(short);
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path.file_name()?.to_str()?;
        if name.starts_with(&format!("{episode_id} ")) && name.ends_with("_result.json") {
            return Some(path);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(start: f64, end: f64, text: &str) -> Segment {
        Segment {
            start,
            end,
            text: text.to_string(),
        }
    }

    fn transcript() -> Transcript {
        Transcript {
            segments: vec![
                seg(0.0, 10.0, "alpha "),
                seg(10.0, 20.0, "beta "),
                seg(20.0, 30.0, "gamma "),
                seg(30.0, 30.0, ""), // zero-length, should be ignored
            ],
        }
    }

    #[test]
    fn parses_minimal_result_json() {
        let json = r#"{
            "text": "ignored",
            "language": "zh",
            "segments": [
                {"start": 0.0, "end": 5.0, "text": "hi "},
                {"start": 5.0, "end": 9.0, "text": "there"}
            ]
        }"#;
        let t = Transcript::from_json(json).expect("parse");
        assert_eq!(t.segments.len(), 2);
        assert_eq!(t.segments[0].text, "hi ");
        assert_eq!(t.segments[1].end, 9.0);
    }

    #[test]
    fn tolerates_bare_nan_emitted_by_whisper() {
        // faster-whisper/whisper serialize float NaN as bare `NaN`, which is
        // not valid JSON. We only need start/end/text, so sanitize it away.
        let json = r#"{
            "segments": [
                {"start": 1.0, "end": 2.0, "text": "ok",
                 "avg_logprob": NaN, "no_speech_prob": -Infinity}
            ]
        }"#;
        let t = Transcript::from_json(json).expect("parse with NaN");
        assert_eq!(t.segments.len(), 1);
        assert_eq!(t.segments[0].text, "ok");
    }

    #[test]
    fn returns_segments_overlapping_window_around_center() {
        // center 15, ±5s -> window [10, 20): the "beta" segment only
        let out = transcript().window_text(15.0, 5.0, 5.0);
        assert_eq!(out, "beta ");
    }

    #[test]
    fn includes_segments_that_partially_overlap_window_edges() {
        // center 10, ±2s -> window [8, 12): "alpha" (ends at 10, but overlap
        // on [8,10)) and "beta" (starts at 10, overlap on [10,12))
        let out = transcript().window_text(10.0, 2.0, 2.0);
        assert_eq!(out, "alpha beta ");
    }

    #[test]
    fn zero_radius_returns_only_the_segment_containing_center() {
        // window [20, 20) is empty -> no segment overlaps
        let out = transcript().window_text(20.0, 0.0, 0.0);
        assert_eq!(out, "");
    }

    #[test]
    fn window_before_all_segments_returns_empty() {
        let out = transcript().window_text(-100.0, 1.0, 1.0);
        assert_eq!(out, "");
    }

    #[test]
    fn window_after_all_segments_returns_empty() {
        let out = transcript().window_text(100.0, 1.0, 1.0);
        assert_eq!(out, "");
    }

    #[test]
    fn ignores_zero_length_segments() {
        // A zero-length segment [10,10) sits between "alpha" [0,10) and
        // "beta" [10,20). The window [8,12) overlaps both real segments; the
        // zero-length one must contribute nothing (no panic, no empty text).
        let t = Transcript {
            segments: vec![
                seg(0.0, 10.0, "alpha "),
                seg(10.0, 10.0, "SHOULD NOT APPEAR"),
                seg(10.0, 20.0, "beta "),
            ],
        };
        let out = t.window_text(10.0, 2.0, 2.0);
        assert_eq!(out, "alpha beta ");
    }

    #[test]
    fn parsing_applies_term_corrections() {
        let json = r#"{"segments":[
            {"start":0,"end":5,"text":"这个举证的内极"},
            {"start":5,"end":9,"text":"這個線性空間"}
        ]}"#;
        let t = Transcript::from_json(json).unwrap();
        assert_eq!(t.segments[0].text, "这个矩阵的内积");
        assert_eq!(t.segments[1].text, "这个线性空间");
    }

    #[test]
    fn lines_drop_boilerplate_and_blanks_and_clamp_end() {
        let t = Transcript {
            segments: vec![
                seg(0.0, 5.0, "请不吝点赞 订阅 转发 打赏支持明镜与点点栏目"),
                seg(5.0, 10.0, "矩阵的满秩分解"),
                seg(10.0, 15.0, "   "),
                seg(15.0, 12.0, "若当标准形"),
            ],
        };
        let lines = t.lines();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "矩阵的满秩分解");
        assert_eq!(lines[1].text, "若当标准形");
        assert_eq!(lines[1].end, 15.0, "end must not precede start");
    }

    #[test]
    fn finds_the_short_transcript_first() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("p03 - week3_result.json"), "{}").unwrap();
        std::fs::write(dir.path().join("p03_result.json"), "{}").unwrap();
        let found = find_file(dir.path(), "p03").unwrap();
        assert_eq!(found.file_name().unwrap(), "p03_result.json");
    }

    #[test]
    fn falls_back_to_the_long_filename() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("p07 - 【工程矩阵理论】习题课_result.json"), "{}").unwrap();
        assert!(find_file(dir.path(), "p07").is_some());
        assert!(find_file(dir.path(), "p09").is_none());
    }

    #[test]
    fn parsing_drops_hallucinated_segments() {
        let json = r#"{"segments":[
            {"start":0,"end":5,"text":"请不吝点赞 订阅 转发 打赏支持明镜与点点栏目"},
            {"start":5,"end":9,"text":"担担担担担担担担"},
            {"start":9,"end":13,"text":"楼档楼档楼档楼档楼档"},
            {"start":13,"end":17,"text":"矩阵的满秩分解"}
        ]}"#;
        let t = Transcript::from_json(json).unwrap();
        assert_eq!(t.segments.len(), 1, "junk leaked: {:?}", t.segments);
        assert_eq!(t.segments[0].text, "矩阵的满秩分解");
    }

}
