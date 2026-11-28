//! Debug helper: explain one cropped formula image with the real model and
//! the real library/selection files, writing through the same store the app
//! uses (so the card shows up in the「公式」tab afterwards).
//!
//! ```sh
//! cargo run --bin formula_check -- <course-id> <pdf-page> <image.png> [level] [context...]
//! FORCE=1 cargo run --bin formula_check -- ...   # skip the cache
//! ```

use std::path::PathBuf;

fn app_data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("com.matrixstudy.app")
}

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let course_id = args.next().expect("course id");
    let pdf_page: i64 = args.next().expect("pdf page").parse().expect("page number");
    let image = PathBuf::from(args.next().expect("image path"));
    let level = args.next().unwrap_or_else(|| "intuition".to_string());
    let context = args.collect::<Vec<_>>().join(" ");

    let data_dir = app_data_dir();
    let library_path = data_dir.join(app_lib::courses::LIBRARY_FILE);
    let library = app_lib::courses::Library::load(&library_path)
        .expect("read library")
        .expect("library.json exists");
    let course = library
        .courses
        .iter()
        .find(|c| c.id == course_id)
        .cloned()
        .unwrap_or_else(|| panic!("unknown course: {course_id}"));
    let state = app_lib::service::AppState::with_course(
        course,
        library_path,
        data_dir,
        dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")),
    )
    .expect("app state");
    let png = std::fs::read(&image).expect("read image");
    let force = std::env::var("FORCE").map(|v| v == "1").unwrap_or(false);
    let started = std::time::Instant::now();
    match state.explain_formula(&course_id, pdf_page, &png, &context, &level, force).await {
        Ok(record) => {
            println!("[{} ms] {}  ({}, {})", started.elapsed().as_millis(), record.title, record.level, record.confidence);
            println!("LaTeX: {}", record.latex);
            println!("直觉: {}", record.intuition);
            for s in &record.symbols {
                println!("  符号 {} = {} ({})", s.symbol, s.meaning, s.kind);
            }
            for (i, s) in record.steps.iter().enumerate() {
                println!("  步骤 {}. {} — {}  为什么：{}", i + 1, s.title, s.latex, s.why);
            }
            for p in &record.prerequisites {
                println!("  前置 {} : {} ({})", p.concept, p.one_liner, p.why_here);
            }
            for p in &record.pitfalls {
                println!("  易错 {p}");
            }
            println!("  自测 {} → {}", record.check.question, record.check.answer);
            println!("id={} image={}", record.id, record.image_path);
        }
        Err(error) => {
            eprintln!("解释失败: {error}");
            std::process::exit(1);
        }
    }
}
