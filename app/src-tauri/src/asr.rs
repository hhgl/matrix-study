//! DeepSeek speech-to-text.
//!
//! The API accepts one audio file of at most 120 seconds / 8 MiB per request,
//! so a lecture is cut into chunks with ffmpeg, transcribed one by one and
//! stitched back together with sentence-level timings.

use crate::transcript::Segment;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// The service rejects audio longer than this.
pub const MAX_CHUNK_SECS: f64 = 120.0;
/// The service rejects uploads larger than this.
pub const MAX_UPLOAD_BYTES: usize = 8 * 1024 * 1024;
/// Sample rate the WAV we build uses.
pub const SAMPLE_RATE: u32 = 16_000;
/// Path of the transcription endpoint.
pub const ASR_PATH: &str = "/v1/tools/asr";

/// Whether `base_url` belongs to DeepSeek and therefore has the ASR API.
pub fn supports(base_url: &str) -> bool {
    let host = base_url
        .split("://")
        .nth(1)
        .unwrap_or(base_url)
        .split('/')
        .next()
        .unwrap_or("");
    host.eq_ignore_ascii_case("api.deepseek.com") || host.ends_with(".deepseek.com")
}

/// Turns a chat base URL (`https://api.deepseek.com/anthropic`) into the ASR URL.
pub fn endpoint(base_url: &str) -> String {
    let trimmed = base_url.trim_end_matches('/');
    let root = match trimmed.find("://") {
        Some(pos) => {
            let rest = &trimmed[pos + 3..];
            match rest.find('/') {
                Some(slash) => &trimmed[..pos + 3 + slash],
                None => trimmed,
            }
        }
        None => trimmed,
    };
    format!("{root}{ASR_PATH}")
}

/// `(start_sec, length_sec)` for every chunk of an audio of `duration` seconds.
pub fn chunk_plan(duration: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    let mut start = 0.0f64;
    while start < duration - 0.05 {
        let len = (duration - start).min(MAX_CHUNK_SECS);
        out.push((start, len));
        start += MAX_CHUNK_SECS;
    }
    out
}

/// Splits transcript text into sentences so each chunk becomes readable lines.
pub fn split_sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        current.push(ch);
        let ends = matches!(ch, '。' | '！' | '？' | '；' | '!' | '?' | ';' | '.');
        if ends {
            let trimmed = current.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
            current.clear();
        }
    }
    let tail = current.trim();
    if !tail.is_empty() {
        out.push(tail.to_string());
    }
    out
}

/// Builds timed segments for one chunk by spreading its duration over the
/// sentences in proportion to their length (the API returns no timings).
pub fn segments_for_chunk(start: f64, length: f64, text: &str) -> Vec<Segment> {
    let sentences = split_sentences(text);
    if sentences.is_empty() {
        return Vec::new();
    }
    let total_chars: f64 = sentences.iter().map(|s| s.chars().count() as f64).sum();
    let mut out = Vec::new();
    let mut cursor = start;
    for sentence in &sentences {
        let share = if total_chars > 0.0 {
            sentence.chars().count() as f64 / total_chars
        } else {
            1.0 / sentences.len() as f64
        };
        let span = (length * share).max(0.2);
        out.push(Segment {
            start: cursor,
            end: cursor + span,
            text: sentence.clone(),
        });
        cursor += span;
    }
    if let Some(last) = out.last_mut() {
        last.end = start + length;
    }
    out
}

/// Extracts `[start, start + length)` as 16 kHz mono 16-bit WAV.
pub fn extract_chunk(video: &Path, out: &Path, start: f64, length: f64) -> Result<PathBuf, String> {
    let _ = std::fs::create_dir_all(out.parent().unwrap_or(out));
    let status = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-ss"])
        .arg(format!("{start:.3}"))
        .args(["-t"])
        .arg(format!("{length:.3}"))
        .arg("-i")
        .arg(video)
        .args([
            "-vn",
            "-ac",
            "1",
            "-ar",
            &SAMPLE_RATE.to_string(),
            "-c:a",
            "pcm_s16le",
        ])
        .arg(out)
        .status()
        .map_err(|e| format!("无法运行 ffmpeg：{e}"))?;
    if !status.success() {
        return Err(format!("ffmpeg 提取音频失败：{}", video.display()));
    }
    Ok(out.to_path_buf())
}

/// Uploads one WAV file and returns the recognised text.
pub async fn transcribe_chunk(
    client: &reqwest::Client,
    url: &str,
    token: &str,
    audio: PathBuf,
) -> Result<String, String> {
    let bytes = std::fs::read(&audio).map_err(|e| format!("无法读取音频：{e}"))?;
    if bytes.len() > MAX_UPLOAD_BYTES {
        return Err(format!(
            "音频分片过大（{} 字节，上限 8 MiB）",
            bytes.len()
        ));
    }
    let part = reqwest::multipart::Part::bytes(bytes)
        .file_name("chunk.wav")
        .mime_str("audio/wav")
        .map_err(|e| format!("无法构造上传：{e}"))?;
    let form = reqwest::multipart::Form::new().part("file", part);
    let response = client
        .post(url)
        .bearer_auth(token)
        .multipart(form)
        .timeout(std::time::Duration::from_secs(300))
        .send()
        .await
        .map_err(|e| format!("ASR 请求失败：{e}"))?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        let brief: String = body.chars().take(300).collect();
        return Err(format!("ASR 返回 HTTP {}：{}", status.as_u16(), brief));
    }
    let json: serde_json::Value =
        serde_json::from_str(&body).map_err(|e| format!("ASR 返回格式异常：{e}"))?;
    json.get("text")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .ok_or_else(|| "ASR 返回里没有 text 字段".to_string())
}

/// Transcribes one video into `transcripts/<id>_result.json`.
pub async fn transcribe_video(
    client: &reqwest::Client,
    url: &str,
    token: &str,
    video: &Path,
    transcript: &Path,
    cancel: &AtomicBool,
) -> Result<usize, String> {
    let duration = crate::autochapters::probe_duration(video)?;
    let plan = chunk_plan(duration);
    let mut segments: Vec<Segment> = Vec::new();
    for (index, (start, length)) in plan.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            return Err("已取消".to_string());
        }
        let wav = std::env::temp_dir().join(format!(
            "matrixstudy-asr-{}-{index}.wav",
            std::process::id()
        ));
        let video_path = video.to_path_buf();
        let wav_path = wav.clone();
        let start_at = *start;
        let len = *length;
        let extracted = tauri::async_runtime::spawn_blocking(move || {
            extract_chunk(&video_path, &wav_path, start_at, len)
        })
        .await
        .map_err(|e| format!("音频切分失败：{e}"))?;
        let wav = match extracted {
            Ok(path) => path,
            Err(error) => {
                return Err(error);
            }
        };
        let result = transcribe_chunk(client, url, token, wav.clone()).await;
        let _ = std::fs::remove_file(&wav);
        let text = result?;
        segments.extend(segments_for_chunk(*start, *length, &text));
    }
    if let Some(parent) = transcript.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let count = segments.len();
    let json = serde_json::json!({ "segments": segments });
    std::fs::write(transcript, serde_json::to_string(&json).map_err(|e| e.to_string())?)
        .map_err(|e| format!("无法写入字幕：{e}"))?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_deepseek_base_urls() {
        assert!(supports("https://api.deepseek.com/anthropic"));
        assert!(supports("https://api.deepseek.com"));
        assert!(!supports("https://open.bigmodel.cn/api/anthropic"));
        assert!(!supports("http://127.0.0.1:8080"));
    }

    #[test]
    fn builds_the_asr_url_from_a_chat_url() {
        assert_eq!(
            endpoint("https://api.deepseek.com/anthropic"),
            "https://api.deepseek.com/v1/tools/asr"
        );
        assert_eq!(
            endpoint("https://api.deepseek.com/"),
            "https://api.deepseek.com/v1/tools/asr"
        );
        assert_eq!(
            endpoint("http://localhost:11434/v1/chat"),
            "http://localhost:11434/v1/tools/asr"
        );
    }

    #[test]
    fn plans_chunks_within_the_two_minute_limit() {
        assert_eq!(chunk_plan(100.0), vec![(0.0, 100.0)]);
        assert_eq!(
            chunk_plan(250.0),
            vec![(0.0, 120.0), (120.0, 120.0), (240.0, 10.0)]
        );
        assert!(chunk_plan(0.0).is_empty());
    }

    #[test]
    fn splits_chinese_and_english_sentences() {
        assert_eq!(
            split_sentences("第一句。第二句！Third one. Fourth?"),
            vec!["第一句。", "第二句！", "Third one.", "Fourth?"]
        );
        assert!(split_sentences("   ").is_empty());
    }

    /// Real network check: `DEEPSEEK_TOKEN=sk-... cargo test --lib live_asr -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn live_asr_accepts_a_generated_clip() {
        let Ok(token) = std::env::var("DEEPSEEK_TOKEN") else {
            return;
        };
        let wav = std::env::temp_dir().join("matrixstudy-asr-test.wav");
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i",
                "anullsrc=r=16000:cl=mono", "-t", "2", "-c:a", "pcm_s16le",
            ])
            .arg(&wav)
            .status()
            .expect("ffmpeg");
        assert!(status.success());
        let client = reqwest::Client::new();
        let text = transcribe_chunk(
            &client,
            "https://api.deepseek.com/v1/tools/asr",
            &token,
            wav,
        )
        .await
        .expect("ASR 请求失败");
        println!("transcript: {text:?}");
    }

    #[test]
    fn spreads_a_chunk_over_its_sentences() {
        let segments = segments_for_chunk(120.0, 30.0, "短的。这一句比较长一些。");
        assert_eq!(segments.len(), 2);
        assert!((segments[0].start - 120.0).abs() < 1e-6);
        assert!(segments[1].start > segments[0].start);
        assert!((segments[1].end - 150.0).abs() < 1e-6);
        assert!(segments[0].end >= segments[0].start);
    }
}
