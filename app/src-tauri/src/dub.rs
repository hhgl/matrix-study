//! 中文配音：把一讲英文转写翻成中文，用 DeepSeek TTS 合成为中文音轨，
//! 再与视频合并成配音版 mp4。
//!
//! 关键限制（见 DeepSeek TTS 文档）：单次请求最多 10,000 计费字符、最多 30 分钟
//! 音频，**不支持变速**。所以按「块」处理：每块 ≤ [`MAX_BLOCK_CHARS`] 字、
//! ≤ [`MAX_BLOCK_SECS`] 秒，TTS 后用 ffmpeg 的 atempo 把音频拉伸/压缩到该块的
//! 时间槽里（tempo 限制在 [`MIN_TEMPO`]–[`MAX_TEMPO`]，避免明显失真）。

use crate::llm::{self, ChatEndpoint};
use crate::transcript::Segment;

/// 每块最多多少字（TTS 按 10,000 计费字符上限，留足余量）。
pub const MAX_BLOCK_CHARS: usize = 1800;
/// 每块最多多少秒（块越长，块内字幕与配音越容易漂移）。
pub const MAX_BLOCK_SECS: f64 = 120.0;
/// DeepSeek TTS 的 `pcm` 输出：24 kHz、16 bit、单声道。
pub const SAMPLE_RATE: u32 = 24_000;
pub const BYTES_PER_SEC: usize = (SAMPLE_RATE as usize) * 2;
pub const MIN_TEMPO: f64 = 0.8;
pub const MAX_TEMPO: f64 = 1.35;

pub const TRANSLATE_SYSTEM: &str = "你是课程视频的中文配音翻译，把技术讲座翻成自然、口语化的中文。";

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub start: f64,
    pub end: f64,
    pub first: usize,
    pub last: usize,
    pub text: String,
}

/// 把转写按「字数 / 时长」切成块。空白句子跳过。
pub fn plan_blocks(segments: &[Segment], max_chars: usize, max_secs: f64) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut first: Option<usize> = None;
    let mut last = 0;
    let mut chars = 0;
    let mut start = 0.0;
    let mut text: Vec<&str> = Vec::new();

    let flush = |blocks: &mut Vec<Block>, first: &mut Option<usize>, last: usize, start: f64, end: f64, text: &mut Vec<&str>| {
        if let Some(first) = *first {
            if !text.is_empty() {
                blocks.push(Block {
                    start,
                    end,
                    first,
                    last,
                    text: text.join(" "),
                });
            }
        }
        *first = None;
        text.clear();
    };

    for (i, segment) in segments.iter().enumerate() {
        let piece = segment.text.trim();
        if piece.is_empty() {
            continue;
        }
        if first.is_none() {
            first = Some(i);
            start = segment.start;
        }
        let would_chars = chars + piece.chars().count() + 1;
        let would_secs = segment.end - start;
        if first.is_some() && (would_chars > max_chars || would_secs > max_secs) {
            flush(&mut blocks, &mut first, last, start, segments[i - 1].end, &mut text);
            first = Some(i);
            start = segment.start;
            chars = 0;
        }
        chars += piece.chars().count() + 1;
        text.push(piece);
        last = i;
    }
    if first.is_some() {
        let end = segments.last().map(|s| s.end).unwrap_or(start);
        flush(&mut blocks, &mut first, last, start, end, &mut text);
    }
    blocks
}

/// DeepSeek TTS 的独立端点（与聊天端点同 host，路径固定）。
pub fn tts_url(base_url: &str) -> Option<String> {
    let trimmed = base_url.trim().trim_end_matches('/');
    let (scheme, rest) = trimmed.split_once("://")?;
    let host = rest.split('/').next()?;
    if host.is_empty() {
        return None;
    }
    Some(format!("{scheme}://{host}/v1/tools/tts"))
}

/// 翻译提示词：逐句翻译，保持序号。
pub fn translate_prompt(block: &Block, segments: &[Segment]) -> String {
    let items: Vec<String> = (block.first..=block.last)
        .filter_map(|i| segments.get(i))
        .enumerate()
        .filter(|(_, s)| !s.text.trim().is_empty())
        .map(|(n, s)| format!("{{\"i\":{n},\"text\":{}}}", json_string(s.text.trim())))
        .collect();
    format!(
        "下面是一段英文课程录音的逐句转写。请逐句翻译成自然、口语化的中文讲稿：\
         保留 MIMO、SNR、capacity、beamforming 这类技术词（可用英文或通行译法），\
         不要合并或拆分句子，不要意译成书面语。只输出 JSON 数组 \
         [{{\"i\":0,\"zh\":\"译文\"}}]，不要代码块、不要解释。\n[{}]",
        items.join(",")
    )
}

fn json_string(raw: &str) -> String {
    serde_json::to_string(raw).unwrap_or_else(|_| "\"\"".to_string())
}

/// 解析翻译结果，按 `i` 顺序返回中文句子（缺失的用空串占位）。
pub fn parse_translation(raw: &str, count: usize) -> Result<Vec<String>, String> {
    let start = raw.find('[').ok_or_else(|| "翻译结果里没有 JSON 数组".to_string())?;
    let end = raw.rfind(']').ok_or_else(|| "翻译结果里没有 JSON 数组".to_string())?;
    if end <= start {
        return Err("翻译结果是不完整的 JSON".to_string());
    }
    let value: serde_json::Value = serde_json::from_str(&raw[start..=end])
        .map_err(|e| format!("翻译结果不是合法 JSON：{e}"))?;
    let mut out = vec![String::new(); count];
    for item in value.as_array().ok_or_else(|| "翻译结果不是数组".to_string())? {
        let Some(index) = item.get("i").and_then(|v| v.as_u64()) else {
            continue;
        };
        let Some(zh) = item.get("zh").and_then(|v| v.as_str()) else {
            continue;
        };
        if let Some(slot) = out.get_mut(index as usize) {
            *slot = zh.trim().to_string();
        }
    }
    if out.iter().all(|line| line.is_empty()) {
        return Err("翻译结果里没有可用句子".to_string());
    }
    Ok(out)
}

pub fn pcm_duration(bytes: usize) -> f64 {
    bytes as f64 / BYTES_PER_SEC as f64
}

/// 16 bit 单声道 24 kHz 的静音字节。
pub fn silence(secs: f64) -> Vec<u8> {
    vec![0u8; (secs.max(0.0) * BYTES_PER_SEC as f64).round() as usize]
}

/// 给裸 PCM 加 WAV 头，方便 ffmpeg 读取/合并。
pub fn wav(pcm: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(pcm.len() + 44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((pcm.len() + 36) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

/// 把每块的中文音频贴到整轨的对应时间点（块起点之前补静音，块后的空白保持静音）。
pub fn paste(track: &mut Vec<u8>, offset_secs: f64, pcm: &[u8]) {
    let offset = (offset_secs.max(0.0) * BYTES_PER_SEC as f64).round() as usize;
    let end = offset + pcm.len();
    if track.len() < end {
        track.resize(end, 0);
    }
    track[offset..end].copy_from_slice(pcm);
}

/// 把时间槽压缩/拉伸到 `slot` 秒：返回 tempo（1.0 表示无需处理）。
pub fn tempo_for(actual: f64, slot: f64) -> f64 {
    if actual <= 0.01 || slot <= 0.01 {
        return 1.0;
    }
    let ratio = actual / slot;
    ratio.clamp(MIN_TEMPO, MAX_TEMPO)
}

/// 中文句子按字数比例分配到块内各句的时间槽，得到中文字幕。
pub fn zh_segments(block: &Block, zh: &[String]) -> Vec<Segment> {
    let joined: Vec<&String> = zh.iter().filter(|line| !line.trim().is_empty()).collect();
    if joined.is_empty() {
        return Vec::new();
    }
    let total: usize = joined.iter().map(|line| line.chars().count().max(1)).sum();
    let span = (block.end - block.start).max(0.1);
    let mut cursor = block.start;
    let mut out = Vec::with_capacity(joined.len());
    for line in joined {
        let share = line.chars().count().max(1) as f64 / total as f64;
        let end = (cursor + span * share).min(block.end);
        out.push(Segment {
            start: (cursor * 1000.0).round() / 1000.0,
            end: (end * 1000.0).round() / 1000.0,
            text: line.trim().to_string(),
        });
        cursor = end;
    }
    if let Some(last) = out.last_mut() {
        last.end = (block.end * 1000.0).round() / 1000.0;
    }
    out
}

/// 一次翻译：调用聊天模型，把块内英文翻成中文句子。
pub async fn translate_block(
    endpoint: &ChatEndpoint,
    block: &Block,
    segments: &[Segment],
) -> Result<Vec<String>, String> {
    let count = block.last - block.first + 1;
    let prompt = translate_prompt(block, segments);
    let raw = llm::complete(endpoint, TRANSLATE_SYSTEM, &prompt, 2000).await?;
    parse_translation(&raw, count)
}

/// 调 DeepSeek TTS，返回 24 kHz 单声道 16 bit 裸 PCM。
pub async fn tts_block(token: &str, url: &str, text: &str, voice: &str) -> Result<Vec<u8>, String> {
    if text.trim().is_empty() {
        return Err("没有可朗读的文字".to_string());
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(180))
        .build()
        .map_err(|e| format!("client: {e}"))?;
    let resp = client
        .post(url)
        .header("authorization", format!("Bearer {token}"))
        .json(&serde_json::json!({
            "text": text,
            "voice_id": voice,
            "format": "pcm",
            "filter_markdown": true,
        }))
        .send()
        .await
        .map_err(|e| format!("TTS 请求失败：{e}"))?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("TTS 返回 {status}：{}", body.chars().take(200).collect::<String>()));
    }
    let bytes = resp.bytes().await.map_err(|e| format!("读取 TTS 音频失败：{e}"))?;
    if bytes.is_empty() {
        return Err("TTS 返回了空音频".to_string());
    }
    Ok(bytes.to_vec())
}


/// 给裸 PCM 做变速（atempo），返回新的 PCM。tempo > 1 变快、< 1 变慢。
pub fn stretch_pcm(pcm: Vec<u8>, tempo: f64) -> Result<Vec<u8>, String> {
    let dir = std::env::temp_dir().join(format!("matrixstudy-dub-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建临时目录失败：{e}"))?;
    let input = dir.join("in.pcm");
    let output = dir.join("out.pcm");
    std::fs::write(&input, &pcm).map_err(|e| format!("写临时 PCM 失败：{e}"))?;
    let status = std::process::Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-f", "s16le", "-ar", "24000", "-ac", "1", "-i"])
        .arg(&input)
        .args(["-filter:a", &format!("atempo={tempo:.3}"), "-f", "s16le", "-ar", "24000", "-ac", "1"])
        .arg(&output)
        .status()
        .map_err(|e| format!("运行 ffmpeg 失败（是否已安装？）：{e}"))?;
    if !status.success() {
        return Err("ffmpeg 变速失败".to_string());
    }
    std::fs::read(&output).map_err(|e| format!("读取变速后 PCM 失败：{e}"))
}

/// 把中文音轨混入视频（视频流直接复制，音频编码成 AAC）。
pub fn mux(video: &std::path::Path, audio: &std::path::Path, output: &std::path::Path) -> Result<(), String> {
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建输出目录失败：{e}"))?;
    }
    let status = std::process::Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-i"])
        .arg(video)
        .arg("-i")
        .arg(audio)
        .args(["-map", "0:v:0", "-map", "1:a:0", "-c:v", "copy", "-c:a", "aac", "-b:a", "128k", "-shortest"])
        .arg(output)
        .status()
        .map_err(|e| format!("运行 ffmpeg 失败（是否已安装？）：{e}"))?;
    if !status.success() {
        return Err("ffmpeg 合并音轨失败".to_string());
    }
    Ok(())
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

    fn sample() -> Vec<Segment> {
        vec![
            seg(0.0, 5.0, "hello there"),
            seg(5.0, 12.0, "welcome to the third part"),
            seg(12.0, 20.0, "today we talk about capacity"),
            seg(20.0, 30.0, "let us start with the channel"),
        ]
    }

    #[test]
    fn blocks_split_by_duration_and_cover_every_segment() {
        let blocks = plan_blocks(&sample(), 1800, 14.0);
        assert_eq!(blocks.len(), 3);
        assert_eq!((blocks[0].first, blocks[0].last), (0, 1));
        assert_eq!((blocks[1].first, blocks[1].last), (2, 2));
        assert_eq!((blocks[2].first, blocks[2].last), (3, 3));
        assert!(blocks[2].end >= 30.0);
        assert!(blocks[0].text.contains("welcome"));
    }

    #[test]
    fn blocks_split_by_characters() {
        let blocks = plan_blocks(&sample(), 30, 600.0);
        assert_eq!(blocks.len(), 4);
        assert_eq!(blocks[3].last, 3);
        assert!(blocks.iter().all(|b| b.text.chars().count() <= 30));
    }

    #[test]
    fn translation_is_parsed_by_index() {
        let raw = "```json\n[{\"i\":1,\"zh\":\"欢迎来到第三部分\"},{\"i\":0,\"zh\":\"大家好\"}]\n```";
        let out = parse_translation(raw, 2).unwrap();
        assert_eq!(out, vec!["大家好".to_string(), "欢迎来到第三部分".to_string()]);
    }

    #[test]
    fn translation_without_json_is_an_error() {
        assert!(parse_translation("sorry, I cannot", 2).is_err());
    }

    #[test]
    fn tts_url_uses_the_chat_host() {
        assert_eq!(
            tts_url("https://api.deepseek.com/anthropic").unwrap(),
            "https://api.deepseek.com/v1/tools/tts"
        );
        assert_eq!(
            tts_url("https://api.deepseek.com/").unwrap(),
            "https://api.deepseek.com/v1/tools/tts"
        );
        assert!(tts_url("nonsense").is_none());
    }

    #[test]
    fn pcm_duration_and_paste_keep_the_timeline() {
        assert_eq!(pcm_duration(BYTES_PER_SEC * 3), 3.0);
        let mut track = silence(2.0);
        let audio = vec![7u8; BYTES_PER_SEC / 2];
        paste(&mut track, 1.0, &audio);
        let offset = BYTES_PER_SEC;
        assert_eq!(track[offset], 7);
        assert_eq!(track[offset + audio.len() - 1], 7);
        assert_eq!(track[0], 0);
        assert!(track.len() >= offset + audio.len());
    }

    #[test]
    fn tempo_is_clamped_to_a_listenable_range() {
        assert_eq!(tempo_for(12.0, 12.0), 1.0);
        assert!(tempo_for(30.0, 12.0) <= MAX_TEMPO);
        assert!(tempo_for(6.0, 12.0) >= MIN_TEMPO);
    }

    #[test]
    fn chinese_subtitles_follow_the_block_timeframe() {
        let block = Block {
            start: 10.0,
            end: 20.0,
            first: 0,
            last: 1,
            text: "hi there".to_string(),
        };
        let lines = zh_segments(&block, &["你好".to_string(), "这是一个测试句子".to_string()]);
        assert_eq!(lines.len(), 2);
        assert!((lines[0].start - 10.0).abs() < 0.01);
        assert!((lines[1].end - 20.0).abs() < 0.01);
        assert!(lines[1].start > lines[0].start);
    }

    #[test]
    fn wav_header_describes_the_pcm_payload() {
        let bytes = wav(&vec![0u8; 100]);
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), SAMPLE_RATE);
        assert_eq!(bytes.len(), 144);
    }
}
