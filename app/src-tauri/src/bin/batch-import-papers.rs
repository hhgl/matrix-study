// One-off batch importer for a folder of paper PDFs.
//
// Reads a manifest with lines of "<pdf_path>\t<stem>" and imports each PDF as
// a paper course under the shared paper base dir, using the exact same on-disk
// layout as the in-app 本地导入 (import_local_paper): paper.pdf + data/
// index.json + text + meta.json + course.json. Folders that already exist with
// a built index are skipped, so the run is idempotent.
//
// Prints one JSON line per imported paper:
//   {"id","title","dir","pages"}
// so a follow-up script can register the courses and build a notebook.
//
// Usage: batch-import-papers <manifest.txt> [base_dir]

use std::path::{Path, PathBuf};

use app_lib::paper::{compose_local, local_paper_meta, pdf_page_texts, write_meta, write_text};
use app_lib::pdf_outline::pdf_outline;

/// Mirrors `commands::course_id_from` (private there, deterministic here).
fn course_id_from(title: &str, path: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    let slug: String = title.chars().filter(|c| c.is_alphanumeric()).take(12).collect();
    format!(
        "{}-{:04x}",
        if slug.is_empty() { "course" } else { &slug },
        hasher.finish() as u16
    )
}

fn unique_course_dir(base: &Path, stem: &str) -> PathBuf {
    let candidate = base.join(stem);
    if !candidate.exists() {
        return candidate;
    }
    (2..)
        .map(|n| base.join(format!("{stem} ({n})")))
        .find(|candidate| !candidate.exists())
        .unwrap_or(candidate)
}

fn import_one(pdf_src: &Path, stem: &str, title_override: Option<&str>, base: &Path) -> Result<String, String> {
    // Idempotency: an existing folder with a built index is already imported.
    let probe = base.join(stem);
    if probe.join("data").join("index.json").is_file() {
        let meta_path = probe.join("data").join("meta.json");
        let title = std::fs::read_to_string(&meta_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .and_then(|v| v.get("title").and_then(|t| t.as_str()).map(String::from))
            .unwrap_or_else(|| stem.to_string());
        let id = course_id_from(&title, &probe.to_string_lossy());
        return Ok(format!(
            "{}",
            serde_json::json!({"skipped": true, "id": id, "title": title, "dir": probe.to_string_lossy()})
        ));
    }

    let dir = unique_course_dir(base, stem);
    let data = dir.join("data");
    std::fs::create_dir_all(&data).map_err(|e| format!("无法创建论文目录：{e}"))?;

    let pdf_path = dir.join(app_lib::paper::PDF_FILE);
    std::fs::copy(pdf_src, &pdf_path).map_err(|e| format!("无法复制 PDF：{e}"))?;

    let pages = pdf_page_texts(&pdf_path)?;
    let outline = pdf_outline(&pdf_path, 64);
    let mut meta = local_paper_meta(&pages, stem);
    // Folder names in curated literature trees are the clean paper titles;
    // first-page extraction mangles journal headers and glued author names.
    if let Some(title) = title_override {
        meta.title = title.to_string();
    }
    let (index, sections) = compose_local(&meta, &pages, &outline);
    std::fs::write(
        data.join("index.json"),
        serde_json::to_string_pretty(&index).map_err(|e| format!("无法生成索引：{e}"))?,
    )
    .map_err(|e| format!("无法写入索引：{e}"))?;
    write_text(&data, &sections)?;
    write_meta(&data, &meta)?;
    std::fs::write(
        dir.join(app_lib::courses::COURSE_FILE),
        serde_json::to_string_pretty(&serde_json::json!({
            "title": meta.title,
            "instructor": meta.authors.join(", "),
            "source": meta.source_url,
            "kind": "paper",
        }))
        .map_err(|e| format!("无法生成论文信息：{e}"))?,
    )
    .map_err(|e| format!("无法写入论文信息：{e}"))?;

    let id = course_id_from(&meta.title, &dir.to_string_lossy());
    Ok(format!(
        "{}",
        serde_json::json!({
            "id": id,
            "title": meta.title,
            "dir": dir.to_string_lossy(),
            "pages": pages.len(),
        })
    ))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: batch-import-papers <manifest.txt> [base_dir]");
        std::process::exit(2);
    }
    let manifest = std::fs::read_to_string(&args[1]).expect("读取 manifest 失败");
    let base = args
        .get(2)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            dirs::document_dir()
                .or_else(dirs::home_dir)
                .unwrap_or_else(|| PathBuf::from("."))
                .join("MatrixStudy-Papers")
        });
    std::fs::create_dir_all(&base).expect("创建论文根目录失败");

    let mut ok = 0usize;
    let mut failed = 0usize;
    for line in manifest.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((pdf, stem)) = line.split_once('\t') else {
            eprintln!("坏行（需要 制表符 分隔）：{line}");
            failed += 1;
            continue;
        };
        let (stem, title_override) = match stem.trim().split_once('\t') {
            Some((stem, title)) => (stem, Some(title)),
            None => (stem.trim(), None),
        };
        match import_one(Path::new(pdf), stem, title_override, &base) {
            Ok(out) => {
                ok += 1;
                println!("{out}");
            }
            Err(err) => {
                failed += 1;
                eprintln!("FAIL\t{pdf}\t{err}");
            }
        }
    }
    eprintln!("done: {ok} ok, {failed} failed");
}
