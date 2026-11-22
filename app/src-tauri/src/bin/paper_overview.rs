//! Debug helper: generate (or reuse the cached) overview of the active paper
//! course. Uses the same library/selection files as the app.
//!
//! ```sh
//! cargo run --bin paper_overview [course-id]   # cached if available
//! FORCE=1 cargo run --bin paper_overview      # regenerate
//! ```

use std::path::PathBuf;

fn app_data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("com.matrixstudy.app")
}

fn main() {
    let data_dir = app_data_dir();
    let library_path = data_dir.join(app_lib::courses::LIBRARY_FILE);
    let library = app_lib::courses::Library::load(&library_path)
        .expect("read library")
        .expect("library.json exists");
    let wanted = std::env::args().nth(1);
    let course = match wanted {
        Some(id) => library
            .courses
            .iter()
            .find(|c| c.id == id)
            .cloned()
            .unwrap_or_else(|| panic!("unknown course: {id}")),
        None => library.active().cloned().expect("active course"),
    };
    let state = app_lib::service::AppState::with_course(
        course.clone(),
        library_path,
        data_dir,
        dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")),
    )
    .expect("app state");
    let force = std::env::var("FORCE").map(|v| v == "1").unwrap_or(false);
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    runtime.block_on(async move {
        match state.paper_insights(&course.id, force).await {
            Ok(summary) => {
                println!("TL;DR: {}", summary.tldr);
                println!("问题: {}", summary.problem);
                println!("方法: {}", summary.method);
                println!("结果: {:?}", summary.results);
                println!("局限: {:?}", summary.limitations);
                println!("术语: {}", summary.terms.len());
            }
            Err(error) => {
                eprintln!("生成失败: {error}");
                std::process::exit(1);
            }
        }
    });
}
