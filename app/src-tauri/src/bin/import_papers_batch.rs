//! Batch-import arXiv papers into the app library without the UI, then put
//! them into a paper group. Mirrors `commands::import_arxiv_paper` +
//! `register_course` artefact-for-artefact so the app cannot tell the
//! difference: same directory layout, same course id derivation, same
//! `library.json` mutation paths (`Library::add` / `create_group` /
//! `set_paper_group`).
//!
//! Papers already registered (matched by arXiv id, ignoring version) are
//! skipped, and a partially downloaded directory is reused instead of
//! re-fetching.
//!
//! ```sh
//! cargo run --bin import_papers_batch -- [--group 爱立信文献] 2504.02781 2506.22793 ...
//! ```

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
struct Args {
    group: Option<String>,
    library: Option<PathBuf>,
    base_dir: Option<PathBuf>,
    ids: Vec<String>,
}

fn parse_args() -> Args {
    let mut args = Args {
        group: None,
        library: None,
        base_dir: None,
        ids: Vec::new(),
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--group" => args.group = Some(it.next().expect("--group 需要 名称")),
            "--library" => args.library = Some(PathBuf::from(it.next().expect("--library 需要 路径"))),
            "--base-dir" => args.base_dir = Some(PathBuf::from(it.next().expect("--base-dir 需要 路径"))),
            _ => args.ids.push(arg),
        }
    }
    args
}

fn default_library_path() -> PathBuf {
    std::env::var("MATRIX_STUDY_LIBRARY")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            dirs::data_dir()
                .expect("app data dir")
                .join("com.matrixstudy.app")
                .join(app_lib::courses::LIBRARY_FILE)
        })
}

/// `2607.17747v1` -> `2607.17747` (case-insensitive, version stripped).
fn arxiv_base(id: &str) -> String {
    let lower = id.to_ascii_lowercase();
    match lower.rsplit_once('v') {
        Some((base, suffix)) if suffix.chars().all(|c| c.is_ascii_digit()) && !suffix.is_empty() => {
            base.to_string()
        }
        _ => lower,
    }
}

/// True when `library` already has a paper course whose `data/paper.json`
/// carries this arXiv id — the same match `paper::imported_course` performs.
fn already_registered(library: &app_lib::courses::Library, id: &str) -> bool {
    let wanted = arxiv_base(id);
    library.courses.iter().any(|course| {
        course.kind == "paper"
            && app_lib::paper::read_meta(&course.data_dir())
                .map(|meta| arxiv_base(&meta.arxiv_id) == wanted)
                .unwrap_or(false)
    })
}

fn download_paper(id: &str, base: &Path) -> Result<PathBuf, String> {
    let dir = base.join(format!("arXiv-{}", id.replace('/', "-")));
    let data = dir.join("data");
    std::fs::create_dir_all(&data).map_err(|e| format!("无法创建论文目录：{e}"))?;
    let pdf_path = dir.join(app_lib::paper::PDF_FILE);
    if data.join("index.json").is_file()
        && data.join(app_lib::paper::META_FILE).is_file()
        && pdf_path.is_file()
    {
        return Ok(dir); // previous run got everything; just (re)register.
    }

    let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let client = app_lib::paper::client()?;
        let abs = app_lib::paper::fetch_text(&client, &format!("{}{id}", app_lib::paper::ABS_URL))
            .await
            .map_err(|e| format!("读取 arXiv 元数据失败：{e}"))?;
        let mut meta = app_lib::paper::parse_abs_page(&abs, id)?;
        let html = app_lib::paper::fetch_html(&client, &id).await?;
        meta.has_html = html.is_some();

        println!("  ↓ 下载 PDF…");
        app_lib::paper::download_pdf(&client, id, &pdf_path).await?;
        let extract = pdf_path.clone();
        let pages =
            tokio::task::spawn_blocking(move || app_lib::paper::pdf_page_texts(&extract))
                .await
                .map_err(|e| format!("解析 PDF 失败：{e}"))??;
        println!("  {} 页，正在生成索引…", pages.len());
        let (index, sections) = app_lib::paper::compose(&mut meta, html.as_deref(), &pages);
        std::fs::write(
            data.join("index.json"),
            serde_json::to_string_pretty(&index).map_err(|e| format!("无法生成索引：{e}"))?,
        )
        .map_err(|e| format!("无法写入索引：{e}"))?;
        app_lib::paper::write_text(&data, &sections)?;
        app_lib::paper::write_meta(&data, &meta)?;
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
        Ok(dir)
    })
}

fn register(dir: &Path, library: &mut app_lib::courses::Library) -> Result<String, String> {
    let scan = app_lib::courses::scan(dir)?;
    if !scan.is_usable() {
        return Err("该目录里没有视频或 PDF，无法作为课程".to_string());
    }
    let id = app_lib::course_id_from(&scan.title, &dir.to_string_lossy());
    let title = std::fs::read_to_string(dir.join(app_lib::courses::COURSE_FILE))
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|v| v.get("title").and_then(|t| t.as_str()).map(String::from))
        .unwrap_or_else(|| scan.title.clone());
    let instructor = std::fs::read_to_string(dir.join(app_lib::courses::COURSE_FILE))
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|v| {
            v.get("instructor")
                .and_then(|t| t.as_str())
                .map(String::from)
        })
        .unwrap_or_default();
    let mut course =
        app_lib::courses::Course::new(id.clone(), title, dir.display().to_string());
    course.instructor = instructor;
    course.kind = "paper".to_string();
    library.add(course).map_err(|e| {
        if e.contains("already exists") || e.contains("已经作为课程") {
            e // registered before (e.g. by the app itself); harmless
        } else {
            e
        }
    })?;
    Ok(id)
}

fn main() {
    let args = parse_args();
    if args.ids.is_empty() {
        eprintln!("用法：import_papers_batch [--group 名称] [--library 路径] [--base-dir 路径] <arXiv id>…");
        std::process::exit(2);
    }
    let library_path = args.library.unwrap_or_else(default_library_path);
    let base = args
        .base_dir
        .unwrap_or_else(app_lib::paper_base_dir);
    let mut library = app_lib::courses::Library::load(&library_path)
        .ok()
        .flatten()
        .unwrap_or_else(|| {
            eprintln!("⚠ 未找到 {}，按空库处理", library_path.display());
            app_lib::courses::Library {
                active_course_id: String::new(),
                courses: Vec::new(),
                paper_groups: Vec::new(),
            }
        });

    let group_name = args
        .group
        .clone()
        .expect("--group 名称（避免误把论文放进未知分组）");
    let group_id = match library
        .paper_groups
        .iter()
        .find(|g| g.name.eq_ignore_ascii_case(&group_name))
    {
        Some(group) => {
            println!("分组「{group_name}」已存在（{}）", group.id);
            group.id.clone()
        }
        None => {
            let group = library
                .create_group(&group_name)
                .expect("创建分组失败");
            println!("已创建分组「{}」（{}）", group.name, group.id);
            group.id
        }
    };

    let mut imported = 0usize;
    let mut skipped = 0usize;
    let mut grouped = 0usize;
    for id in &args.ids {
        let Some(id) = app_lib::paper::arxiv_id(id) else {
            eprintln!("✗ 无法识别 arXiv 编号：{id}");
            continue;
        };
        if already_registered(&library, &id) {
            println!("= {id} 已在文献库，跳过下载");
            skipped += 1;
            // Still make sure it sits in the requested group.
            let course = library
                .courses
                .iter()
                .find(|course| {
                    course.kind == "paper"
                        && app_lib::paper::read_meta(&course.data_dir())
                            .map(|meta| arxiv_base(&meta.arxiv_id) == arxiv_base(&id))
                            .unwrap_or(false)
                })
                .cloned();
            if let Some(course) = course {
                library
                    .set_paper_group(&course.id, Some(&group_id))
                    .expect("设置分组失败");
                grouped += 1;
            }
            continue;
        }
        println!("# {id} 开始导入");
        let dir = match download_paper(&id, &base) {
            Ok(dir) => dir,
            Err(e) => {
                eprintln!("✗ {id} 导入失败：{e}");
                continue;
            }
        };
        match register(&dir, &mut library) {
            Ok(course_id) => {
                library
                    .set_paper_group(&course_id, Some(&group_id))
                    .expect("设置分组失败");
                imported += 1;
                grouped += 1;
                println!("  ✓ 已入库：{course_id}（{}）", dir.display());
            }
            Err(e) if e.contains("already exists") || e.contains("已经作为课程") => {
                println!("  = 目录已注册过，仅归入分组（{e}）");
                skipped += 1;
            }
            Err(e) => eprintln!("✗ {id} 注册失败：{e}"),
        }
        // Persist after every paper so a crash keeps what finished.
        library
            .save(&library_path)
            .unwrap_or_else(|e| eprintln!("⚠ 写入 {} 失败：{e}", library_path.display()));
    }

    library
        .save(&library_path)
        .unwrap_or_else(|e| eprintln!("⚠ 写入 {} 失败：{e}", library_path.display()));
    println!(
        "完成：新导入 {imported}，跳过 {skipped}，归入「{group_name}」{grouped}/{total}（库：{path}）",
        total = args.ids.len(),
        path = library_path.display()
    );
}
