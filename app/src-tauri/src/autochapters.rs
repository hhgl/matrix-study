//! Automatic chapter generation for courses that were added as a loose folder
//! of videos. Transcripts (Whisper) are the cheap, reliable signal: the model
//! reads a ten-minute window of text and reports where the topic changes.
//! Results are turned into the same `index.json` shape the hand-authored
//! courses use, so the tree / jump / citation code needs no special case.

use crate::models::{Chapter, Episode, Index, Section, Segment, TextbookInfo};
use crate::transcript::Transcript;

/// Window handed to the model in one request. Ten minutes keeps the call count
/// sane (a two-hour lecture is ~12 calls) while leaving enough context to see
/// where a new topic starts.
pub const WINDOW_SECS: f64 = 1800.0;
pub const WINDOW_MAX_CHARS: usize = 12000;
/// Sections closer together than this are merged: teachers often say a heading
/// twice and we do not want duplicate tree entries.
pub const MIN_SECTION_SECS: f64 = 40.0;
/// Chapter label used when the model cannot name the chapter.
pub const FALLBACK_CHAPTER: &str = "未分章";

/// Response budget for one window: ten minutes rarely holds more than a few
/// sections, but a verbose model still needs room to close the array.
pub const MAX_TOKENS: u32 = 1600;

pub const SYSTEM_PROMPT: &str = "你在为课程视频生成章节目录。只输出 JSON 数组，不要解释、不要 Markdown。";

#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SectionDraft {
    pub chapter: String,
    pub title: String,
    pub start_sec: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EpisodeDraft {
    pub episode_id: String,
    pub duration_sec: f64,
    pub sections: Vec<SectionDraft>,
}

/// Splits a transcript into windows of at most `WINDOW_SECS` / `WINDOW_MAX_CHARS`.
pub fn windows(transcript: &Transcript) -> Vec<Window> {
    let mut out: Vec<Window> = Vec::new();
    let mut current: Option<Window> = None;
    for seg in &transcript.segments {
        let text = seg.text.trim();
        if text.is_empty() {
            continue;
        }
        let start = if seg.start.is_finite() { seg.start.max(0.0) } else { 0.0 };
        let end = if seg.end.is_finite() { seg.end.max(start) } else { start };
        let too_long = current
            .as_ref()
            .map(|w| {
                end - w.start > WINDOW_SECS
                    || w.text.chars().count() + text.chars().count() > WINDOW_MAX_CHARS
            })
            .unwrap_or(false);
        if too_long {
            if let Some(w) = current.take() {
                out.push(w);
            }
        }
        match current.as_mut() {
            Some(w) => {
                w.text.push_str(text);
                w.text.push(' ');
                w.end = end;
            }
            None => {
                current = Some(Window {
                    start: start,
                    end,
                    text: format!("{text} "),
                });
            }
        }
    }
    if let Some(w) = current {
        out.push(w);
    }
    out
}

/// Prompt for one window; `offset` is the absolute start of the window.
pub fn prompt_for(window: &Window) -> String {
    format!(
        "下面是某节课的转写文本，覆盖视频第 {:.0} 秒到第 {:.0} 秒。\n\
         请找出这段文本里出现的知识点切换点，输出 JSON 数组，每个元素形如：\n\
         {{\"start\": <该知识点在视频里的开始秒数，数字>, \"chapter\": \"<所属章，如「第1章 线性空间」>\", \"title\": \"<该知识点的小节标题，不超过 20 字>\"}}\n\
         要求：\n\
         - 只列真正换了主题的位置；同一段连续讲同一个知识点时只输出一个元素，start 取该段起点。\n\
         - start 必须落在 {:.0} 到 {:.0} 之间，按时间升序。\n\
         - 章名尽量沿用课程自然的章节命名（第0章、第1章…）；拿不准就用「第1章」。\n\
         转写：\n{}",
        window.start, window.end, window.start, window.end, window.text
    )
}

/// Tolerant JSON-array extraction: models occasionally wrap the array in a code
/// fence or prepend a sentence even when told not to.
pub fn parse_drafts(raw: &str) -> Result<Vec<SectionDraft>, String> {
    let text = raw.trim();
    let start = text.find('[').ok_or_else(|| "回答里没有 JSON 数组".to_string())?;
    let end = text.rfind(']').ok_or_else(|| "JSON 数组没有结束".to_string())?;
    if end <= start {
        return Err("回答里的 JSON 数组不完整".to_string());
    }
    let value: serde_json::Value =
        serde_json::from_str(&text[start..=end]).map_err(|e| format!("JSON 解析失败: {e}"))?;
    let items = value.as_array().ok_or_else(|| "不是数组".to_string())?;
    let mut out = Vec::new();
    for item in items {
        let title = item["title"].as_str().unwrap_or("").trim().to_string();
        if title.is_empty() {
            continue;
        }
        let chapter = item["chapter"].as_str().unwrap_or("").trim().to_string();
        let start = item["start"].as_f64().unwrap_or(f64::NAN);
        if !start.is_finite() {
            continue;
        }
        out.push(SectionDraft {
            chapter: if chapter.is_empty() { "第1章".to_string() } else { chapter },
            title,
            start_sec: start.max(0.0),
        });
    }
    if out.is_empty() {
        return Err("回答里没有有效的知识点".to_string());
    }
    Ok(out)
}

/// Frames are sampled every `duration / 40` seconds but at least this often:
/// a slide does not change more than a couple of times per minute.
pub const FRAME_INTERVAL_MIN_SECS: f64 = 150.0;
/// Images per request: enough to see a topic switch, small enough to stay cheap.
pub const FRAMES_PER_REQUEST: usize = 4;
/// Hard cap so a very long video cannot explode the token bill.
pub const MAX_FRAMES_PER_EPISODE: usize = 60;

/// Times (seconds) at which to grab a frame for a video of `duration_sec`.
pub fn sample_times(duration_sec: f64) -> Vec<f64> {
    if !duration_sec.is_finite() || duration_sec <= 1.0 {
        return vec![0.0];
    }
    let interval = (duration_sec / 40.0).max(FRAME_INTERVAL_MIN_SECS);
    let mut times: Vec<f64> = Vec::new();
    let mut at = 0.0;
    while at < duration_sec && times.len() < MAX_FRAMES_PER_EPISODE {
        times.push(at);
        at += interval;
    }
    if times.is_empty() {
        times.push(0.0);
    }
    times
}

/// Prompt for one batch of frames taken at `times` (ascending).
pub fn vision_prompt(times: &[f64]) -> String {
    let list: Vec<String> = times.iter().map(|t| format!("{t:.0}")).collect();
    format!(
        "下面是一个课程视频里按时间顺序截取的 {n} 个画面，对应视频的第 {list} 秒。\n         请判断哪些画面开始讲一个新的知识点，输出 JSON 数组，元素形如：\n         {{\"index\": <画面序号，从 0 开始>，\"chapter\": \"<所属章，如 第1章 线性空间>\", \"title\": \"<知识点/小节名，不超过 20 字>\"}}\n         要求：\n         - 只能使用 0 到 {max} 之间的画面序号；\n         - 只列真正换了主题的画面，同一主题连续多个画面只输出第一条；\n         - 第一个元素必须是序号 0；\n         - 章名确实看不出来就写“{fallback}”；\n         - 只输出 JSON 数组，不要解释。",
        n = times.len(),
        list = list.join("、"),
        max = times.len().saturating_sub(1),
        fallback = FALLBACK_CHAPTER,
    )
}

#[derive(serde::Deserialize)]
struct RawVisionDraft {
    index: usize,
    #[serde(default)]
    chapter: String,
    #[serde(default)]
    title: String,
}

/// Maps the model's frame indexes back to video seconds.
pub fn parse_vision_drafts(raw: &str, times: &[f64]) -> Result<Vec<SectionDraft>, String> {
    let body = match (raw.find('['), raw.rfind(']')) {
        (Some(start), Some(end)) if end > start => &raw[start..=end],
        _ => return Err("模型没有返回 JSON 数组".to_string()),
    };
    let drafts: Vec<RawVisionDraft> =
        serde_json::from_str(body).map_err(|e| format!("无法解析画面分章结果：{e}"))?;
    let mut out: Vec<SectionDraft> = Vec::new();
    for draft in drafts {
        let Some(start_sec) = times.get(draft.index).copied() else {
            continue;
        };
        let title = draft.title.trim().to_string();
        if title.is_empty() {
            continue;
        }
        let chapter = draft.chapter.trim();
        out.push(SectionDraft {
            chapter: if chapter.is_empty() {
                FALLBACK_CHAPTER.to_string()
            } else {
                chapter.to_string()
            },
            title,
            start_sec,
        });
    }
    if out.is_empty() {
        return Err("画面分章结果里没有可用的小节".to_string());
    }
    out.sort_by(|a, b| a.start_sec.total_cmp(&b.start_sec));
    out.dedup_by(|a, b| a.title == b.title && (a.start_sec - b.start_sec).abs() < MIN_SECTION_SECS);
    Ok(out)
}

/// `ffprobe` duration of a video, in seconds.
pub fn probe_duration(video: &std::path::Path) -> Result<f64, String> {
    let output = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(video)
        .output()
        .map_err(|e| format!("无法运行 ffprobe（需要先安装 ffmpeg）: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "ffprobe 失败：{}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.trim()
        .parse::<f64>()
        .map_err(|_| format!("无法解析视频时长：{}", text.trim()))
}

/// Grabs one JPEG per requested time into `out_dir`; returns (time, path).
pub fn extract_frames(
    video: &std::path::Path,
    times: &[f64],
    out_dir: &std::path::Path,
) -> Result<Vec<(f64, std::path::PathBuf)>, String> {
    std::fs::create_dir_all(out_dir).map_err(|e| format!("无法创建临时目录: {e}"))?;
    let mut out = Vec::new();
    for (i, at) in times.iter().enumerate() {
        let path = out_dir.join(format!("frame-{i:03}.jpg"));
        let status = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-ss", &format!("{at:.2}"), "-i"])
            .arg(video)
            .args([
                "-frames:v",
                "1",
                "-vf",
                "scale=-2:480",
                "-q:v",
                "5",
            ])
            .arg(&path)
            .status()
            .map_err(|e| format!("无法运行 ffmpeg（需要先安装 ffmpeg）: {e}"))?;
        if !status.success() {
            return Err(format!("截帧失败：{} 第 {at:.0} 秒", video.display()));
        }
        out.push((*at, path));
    }
    Ok(out)
}

/// Standard base64, dependency-free (frames are small).
pub fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let value = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(TABLE[(value >> 18) as usize & 63] as char);
        out.push(TABLE[(value >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(value >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[value as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Merges per-episode drafts into an index. Chapters are numbered in the order
/// they first appear; sections are numbered within their chapter; each segment
/// runs from its section start to the next section (or the episode's end).
pub fn build_index(textbook: TextbookInfo, drafts: &[EpisodeDraft], episodes: &[Episode]) -> Index {
    struct Slot {
        label: String,
        number: String,
        title: String,
        count: usize,
    }

    let mut slots: Vec<Slot> = Vec::new();
    // (episode id, slot index, section number, section title, start, end)
    let mut placements: Vec<(String, usize, String, String, f64, f64)> = Vec::new();

    for draft in drafts {
        let duration = episodes
            .iter()
            .find(|e| e.id == draft.episode_id)
            .map(|e| e.duration_sec)
            .unwrap_or(0.0)
            .max(draft.duration_sec);
        let mut sorted = draft.sections.clone();
        sorted.sort_by(|a, b| {
            a.start_sec
                .partial_cmp(&b.start_sec)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        // Drop sections that start too soon after the previous one: teachers
        // often repeat a heading and we do not want duplicate tree entries.
        let mut kept: Vec<SectionDraft> = Vec::new();
        for item in sorted {
            let start = if duration > 0.0 {
                item.start_sec.min(duration)
            } else {
                item.start_sec
            };
            if let Some(prev) = kept.last() {
                if start - prev.start_sec < MIN_SECTION_SECS {
                    continue;
                }
            }
            kept.push(SectionDraft {
                start_sec: start,
                ..item
            });
        }

        let count = kept.len();
        for (i, item) in kept.iter().enumerate() {
            let slot_index = match slots.iter().position(|s| s.label == item.chapter) {
                Some(index) => index,
                None => {
                    let (number, title) = split_chapter_name(&item.chapter);
                    slots.push(Slot {
                        label: item.chapter.clone(),
                        number,
                        title,
                        count: 0,
                    });
                    slots.len() - 1
                }
            };
            slots[slot_index].count += 1;
            let display_number = if slots[slot_index].number.is_empty() {
                (slot_index + 1).to_string()
            } else {
                slots[slot_index].number.clone()
            };
            let number = format!("{}.{}", display_number, slots[slot_index].count);
            let end = if i + 1 < count {
                kept[i + 1].start_sec
            } else if duration > 0.0 {
                duration
            } else {
                item.start_sec + 60.0
            };
            placements.push((
                draft.episode_id.clone(),
                slot_index,
                number,
                item.title.clone(),
                item.start_sec,
                end,
            ));
        }
    }

    let mut chapters: Vec<Chapter> = slots
        .iter()
        .enumerate()
        .map(|(i, slot)| Chapter {
            number: if slot.number.is_empty() {
                (i + 1).to_string()
            } else {
                slot.number.clone()
            },
            title: slot.title.clone(),
            sections: Vec::new(),
        })
        .collect();
    for (_, slot_index, number, title, _, _) in &placements {
        chapters[*slot_index].sections.push(Section {
            number: number.clone(),
            title: title.clone(),
            book_page: 0,
            pdf_page: 0,
            pages: Default::default(),
        });
    }

    let out_episodes: Vec<Episode> = episodes
        .iter()
        .map(|episode| {
            let mut segments: Vec<Segment> = placements
                .iter()
                .filter(|(episode_id, _, _, _, _, _)| episode_id == &episode.id)
                .map(|(_, _, number, _, start, end)| Segment {
                    section: number.clone(),
                    video_start: *start,
                    video_end: *end,
                    book_page: 0,
                    pdf_page: 0,
                    pages: Default::default(),
                    summary: String::new(),
                    confidence: "auto".to_string(),
                    evidence: String::new(),
                })
                .collect();
            segments.sort_by(|a, b| {
                a.video_start
                    .partial_cmp(&b.video_start)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let mut copy = episode.clone();
            copy.segments = segments;
            copy
        })
        .collect();

    Index {
        textbook,
        textbooks: Vec::new(),
        chapters,
        episodes: out_episodes,
        supplements: Vec::new(),
    }
}

/// Splits "第1章 线性空间" into ("1", "线性空间"). Unparseable labels keep the
/// whole text as the title and let the caller number by position.
fn split_chapter_name(name: &str) -> (String, String) {
    let trimmed = name.trim();
    if let Some(rest) = trimmed.strip_prefix('第') {
        if let Some(position) = rest.find('章') {
            let number = &rest[..position];
            let title = rest[position + '章'.len_utf8()..].trim();
            let title = title
                .trim_start_matches([':', '：', '、', '.', ' '])
                .trim();
            if let Some(number) = chinese_number(number) {
                if !title.is_empty() {
                    return (number, title.to_string());
                }
            }
        }
    }
    (String::new(), trimmed.to_string())
}

fn chinese_number(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if text.chars().all(|c| c.is_ascii_digit()) {
        return Some(text.to_string());
    }
    const DIGITS: [char; 10] = ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
    let mut total = 0u32;
    let mut current = 0u32;
    for c in text.chars() {
        if let Some(digit) = DIGITS.iter().position(|d| *d == c) {
            current = digit as u32;
        } else if c == '十' {
            let tens = if current == 0 { 1 } else { current };
            total += tens * 10;
            current = 0;
        } else if c == '百' {
            let hundreds = if current == 0 { 1 } else { current };
            total += hundreds * 100;
            current = 0;
        } else {
            return None;
        }
    }
    let value = total + current;
    if value == 0 {
        None
    } else {
        Some(value.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn textbook() -> TextbookInfo {
        TextbookInfo {
            title: "高等数学".to_string(),
            author: "".to_string(),
            pdf_file: "book.pdf".to_string(),
            page_offset: 0,
        }
    }

    fn episode(id: &str, duration: f64) -> Episode {
        Episode {
            id: id.to_string(),
            title: id.to_string(),
            video_file: format!("{id}.mp4"),
            transcript_file: String::new(),
            duration_sec: duration,
            segments: Vec::new(),
            kind: String::new(),
        }
    }

    fn transcript(pairs: &[(f64, &str)]) -> Transcript {
        serde_json::from_value(serde_json::json!({
            "segments": pairs
                .iter()
                .map(|(start, text)| serde_json::json!({"start": start, "end": start + 5.0, "text": text}))
                .collect::<Vec<_>>()
        }))
        .unwrap()
    }

    #[test]
    fn windows_split_by_time_and_cover_the_transcript() {
        let t = transcript(&[(0.0, "a"), (300.0, "b"), (900.0, "c"), (2100.0, "d")]);
        let ws = windows(&t);
        assert_eq!(ws.len(), 2);
        assert_eq!(ws[0].start, 0.0);
        assert!(ws[0].end > 300.0);
        assert!(ws[1].start > ws[0].start);
        assert!(ws[1].text.contains('d'));
        // Windows must not lose text.
        let all: String = ws.iter().map(|w| w.text.clone()).collect();
        assert!(all.contains('a') && all.contains('b') && all.contains('c') && all.contains('d'));
    }

    #[test]
    fn windows_respect_the_character_budget() {
        let long = "字".repeat(7000);
        let t = transcript(&[(0.0, &long), (10.0, &long)]);
        let ws = windows(&t);
        assert!(ws.len() >= 2);
        for w in &ws {
            assert!(w.text.chars().count() <= WINDOW_MAX_CHARS + 2000);
        }
    }

    #[test]
    fn parse_drafts_tolerates_code_fences_and_prose() {
        let raw = "好的，结果如下：\n```json\n[{\"start\": 0, \"chapter\": \"第0章 复习\", \"title\": \"矩阵的分块\"}, {\"start\": 620, \"chapter\": \"第0章 复习\", \"title\": \" 矩阵的秩 \"}]\n```";
        let drafts = parse_drafts(raw).unwrap();
        assert_eq!(drafts.len(), 2);
        assert_eq!(drafts[0].title, "矩阵的分块");
        assert_eq!(drafts[1].title, "矩阵的秩");
        assert_eq!(drafts[1].start_sec, 620.0);
    }

    #[test]
    fn parse_drafts_rejects_responses_without_sections() {
        assert!(parse_drafts("抱歉，我无法完成").is_err());
        assert!(parse_drafts("[]").is_err());
        assert!(parse_drafts("[{\"title\": \"\"}]").is_err());
    }

    #[test]
    fn build_index_numbers_chapters_and_sections_in_order() {
        let eps = vec![episode("p01", 600.0), episode("p02", 900.0)];
        let drafts = vec![
            EpisodeDraft {
                episode_id: "p01".to_string(),
                duration_sec: 600.0,
                sections: vec![
                    SectionDraft { chapter: "第0章 复习".into(), title: "矩阵的分块".into(), start_sec: 0.0 },
                    SectionDraft { chapter: "第0章 复习".into(), title: "矩阵的秩".into(), start_sec: 300.0 },
                    SectionDraft { chapter: "第1章 线性空间".into(), title: "线性空间的定义".into(), start_sec: 480.0 },
                ],
            },
            EpisodeDraft {
                episode_id: "p02".to_string(),
                duration_sec: 900.0,
                sections: vec![
                    SectionDraft { chapter: "第1章 线性空间".into(), title: "基与维数".into(), start_sec: 60.0 },
                ],
            },
        ];
        let index = build_index(textbook(), &drafts, &eps);
        assert_eq!(index.chapters.len(), 2);
        assert_eq!(index.chapters[0].number, "0");
        assert_eq!(index.chapters[0].title, "复习");
        assert_eq!(index.chapters[1].number, "1");
        assert_eq!(index.chapters[1].title, "线性空间");
        let numbers: Vec<&str> = index
            .chapters
            .iter()
            .flat_map(|c| c.sections.iter().map(|s| s.number.as_str()))
            .collect();
        assert_eq!(numbers, vec!["0.1", "0.2", "1.1", "1.2"]);
        let p01 = &index.episodes[0];
        assert_eq!(p01.segments.len(), 3);
        assert_eq!(p01.segments[0].section, "0.1");
        assert_eq!(p01.segments[0].video_start, 0.0);
        assert_eq!(p01.segments[0].video_end, 300.0);
        assert_eq!(p01.segments[2].video_end, 600.0);
        let p02 = &index.episodes[1];
        assert_eq!(p02.segments.len(), 1);
        assert_eq!(p02.segments[0].video_end, 900.0);
        assert_eq!(p02.segments[0].section, "1.2");
    }

    #[test]
    fn build_index_merges_duplicate_and_too_close_sections() {
        let eps = vec![episode("p01", 600.0)];
        let drafts = vec![EpisodeDraft {
            episode_id: "p01".to_string(),
            duration_sec: 600.0,
            sections: vec![
                SectionDraft { chapter: "第1章".into(), title: "定义".into(), start_sec: 10.0 },
                SectionDraft { chapter: "第1章".into(), title: "定义".into(), start_sec: 30.0 },
                SectionDraft { chapter: "第1章".into(), title: "例子".into(), start_sec: 62.0 },
            ],
        }];
        let index = build_index(textbook(), &drafts, &eps);
        assert_eq!(index.chapters[0].sections.len(), 2);
        assert_eq!(index.episodes[0].segments.len(), 2);
    }

    #[test]
    fn split_chapter_name_reads_arabic_and_chinese_numbers() {
        assert_eq!(
            split_chapter_name("第1章 线性空间"),
            ("1".to_string(), "线性空间".to_string())
        );
        assert_eq!(
            split_chapter_name("第十二章 特征值"),
            ("12".to_string(), "特征值".to_string())
        );
        assert_eq!(
            split_chapter_name("第0章：复习与引"),
            ("0".to_string(), "复习与引".to_string())
        );
        assert_eq!(
            split_chapter_name("线性空间"),
            (String::new(), "线性空间".to_string())
        );
    }

    #[test]
    fn sample_times_cover_the_video_without_exploding() {
        let times = sample_times(7200.0);
        assert_eq!(times.first().copied(), Some(0.0));
        assert!(times.len() <= MAX_FRAMES_PER_EPISODE);
        assert!(times.windows(2).all(|w| w[1] > w[0]));
        assert!(times.last().copied().unwrap() < 7200.0);

        // A ten minute video gets the minimum interval (150s) -> 0/150/300/450.
        assert_eq!(sample_times(600.0), vec![0.0, 150.0, 300.0, 450.0]);
        assert_eq!(sample_times(100.0), vec![0.0]);
    }

    #[test]
    fn vision_drafts_map_frame_indexes_back_to_seconds() {
        let raw = "```json\n[{\"index\":0,\"chapter\":\"第1章 线性空间\",\"title\":\"定义\"},{\"index\":2,\"chapter\":\"第1章 线性空间\",\"title\":\"例子\"}]\n```";
        let drafts = parse_vision_drafts(raw, &[0.0, 180.0, 360.0]).unwrap();
        assert_eq!(drafts.len(), 2);
        assert_eq!(drafts[0].start_sec, 0.0);
        assert_eq!(drafts[1].start_sec, 360.0);
        assert_eq!(drafts[1].title, "例子");
    }

    #[test]
    fn vision_drafts_ignore_out_of_range_indexes() {
        let raw = "[{\"index\":9,\"chapter\":\"第1章\",\"title\":\"越界\"}]";
        assert!(parse_vision_drafts(raw, &[0.0, 180.0]).is_err());
    }

    #[test]
    fn vision_prompt_lists_times_and_limits_indexes() {
        let prompt = vision_prompt(&[0.0, 180.0, 360.0]);
        assert!(prompt.contains("360"));
        assert!(prompt.contains("0 到 2"));
        assert!(prompt.contains("JSON"));
    }

    #[test]
    fn base64_encodes_known_bytes() {
        assert_eq!(base64_encode(b"a"), "YQ==");
        assert_eq!(base64_encode(b"ab"), "YWI=");
        assert_eq!(base64_encode(b"abc"), "YWJj");
        assert_eq!(base64_encode(b"hello world"), "aGVsbG8gd29ybGQ=");
    }
}
