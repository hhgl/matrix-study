//! Builds `data/index.json` for a course directory that already holds merged
//! handouts (`handouts/*.pdf` + `textbook.pdf`) and downloaded lectures
//! (`p01 - ….mp4`). Mirrors what the in-app OCW import produces, so a course
//! prepared from the command line opens with the same 讲义/影音 structure.

use std::path::{Path, PathBuf};
use std::process::Command;

use app_lib::ocw::{build_index_with_episodes, Handout, LectureVideo, OcwCourse};

fn main() -> Result<(), String> {
    let dir = std::env::args()
        .nth(1)
        .ok_or_else(|| "usage: build_ocw_index <course-dir>".to_string())?;
    let dir = PathBuf::from(dir);

    let meta = std::fs::read_to_string(dir.join("course.json")).unwrap_or_default();
    let meta: serde_json::Value = serde_json::from_str(&meta).unwrap_or(serde_json::json!({}));
    let title = meta
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("未命名課程")
        .to_string();
    let instructor = meta
        .get("instructor")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let source_url = meta
        .get("source")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let mut handout_files = pdf_files(&dir.join("handouts"))?;
    handout_files.sort();
    // `labels.json` holds the handout names shown on the course page, because
    // the downloaded files are just `01.pdf` … `17.pdf`.
    let labels: Vec<String> = std::fs::read_to_string(dir.join("labels.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let mut spans = Vec::new();
    let mut handouts = Vec::new();
    for path in &handout_files {
        let document = lopdf::Document::load(path)
            .map_err(|e| format!("无法读取 {}：{e}", path.display()))?;
        spans.push(document.get_pages().len());
        let label = labels
            .get(handouts.len())
            .cloned()
            .unwrap_or_else(|| handout_label(path));
        handouts.push(Handout {
            label,
            url: String::new(),
        });
    }

    let titles = std::fs::read_to_string(dir.join("titles.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .unwrap_or(serde_json::json!({}));

    let mut videos: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(|e| format!("无法读取课程目录：{e}"))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .map(|name| name.starts_with('p') && name.ends_with(".mp4"))
                .unwrap_or(false)
        })
        .collect();
    videos.sort();

    let mut lectures = Vec::new();
    for (position, path) in videos.iter().enumerate() {
        let id = format!("p{:02}", position + 1);
        let file = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        let fallback = file
            .split_once(" - ")
            .map(|(_, rest)| rest.trim_end_matches(".mp4").to_string())
            .unwrap_or_else(|| id.clone());
        let lecture_title = titles
            .get(&id)
            .and_then(|value| value.as_str())
            .map(|value| value.to_string())
            .unwrap_or(fallback);
        lectures.push(LectureVideo {
            title: lecture_title,
            file,
            duration_sec: probe_duration(path),
            // Point at the transcript even before Whisper has produced it: the
            // file is read per episode at playback time, so later transcriptions
            // light up without rebuilding the index.
            transcript_file: format!("{id}_result.json"),
        });
    }

    let course = OcwCourse {
        title: title.clone(),
        instructor,
        handouts,
        lectures: Vec::new(),
        source_url,
    };
    let index = build_index_with_episodes(&course, &spans, &lectures);
    let data_dir = dir.join("data");
    std::fs::create_dir_all(&data_dir).map_err(|e| format!("无法创建 data 目录：{e}"))?;
    let json = serde_json::to_string_pretty(&index).map_err(|e| e.to_string())?;
    std::fs::write(data_dir.join("index.json"), json).map_err(|e| format!("写入失败：{e}"))?;
    println!(
        "wrote {} ({} handouts, {} lectures)",
        data_dir.join("index.json").display(),
        spans.len(),
        lectures.len()
    );
    Ok(())
}

fn pdf_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("无法读取 {}：{e}", dir.display()))?;
    Ok(entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("pdf"))
        .collect())
}

fn handout_label(path: &Path) -> String {
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    if let Some((prefix, rest)) = name.split_once('-') {
        if prefix.chars().all(|c| c.is_ascii_digit()) {
            return rest.to_string();
        }
    }
    // Files named `NN.pdf` (as produced by the handout downloader) carry no
    // label, so rebuild the labels the OCW page used.
    if name.chars().all(|c| c.is_ascii_digit()) {
        return match name.parse::<usize>() {
            Ok(1) => "Syllabus".to_string(),
            Ok(n) => format!("Handout {}", n - 1),
            Err(_) => name.to_string(),
        };
    }
    name.to_string()
}

fn probe_duration(path: &Path) -> f64 {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output();
    match output {
        Ok(output) => String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse::<f64>()
            .unwrap_or(0.0),
        Err(_) => 0.0,
    }
}
