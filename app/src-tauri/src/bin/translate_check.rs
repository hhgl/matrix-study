//! Debug helper: translate one passage through the same path the PDF uses.
//! ```sh
//! cargo run --bin translate_check -- "Sliding window attention"
//! ```
use std::path::PathBuf;

fn app_data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("com.matrixstudy.app")
}

fn main() {
    let text = std::env::args().nth(1).expect("pass a passage to translate");
    let data_dir = app_data_dir();
    let library_path = data_dir.join(app_lib::courses::LIBRARY_FILE);
    let library = app_lib::courses::Library::load(&library_path)
        .expect("read library")
        .expect("library.json exists");
    let course = library.active().cloned().expect("active course");
    let state = app_lib::service::AppState::with_course(
        course,
        library_path,
        data_dir,
        dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")),
    )
    .expect("app state");
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let started = std::time::Instant::now();
    let annotate = std::env::var("ANNOTATE").map(|v| v == "1").unwrap_or(false);
    if annotate {
        match runtime.block_on(state.annotate_text(&text)) {
            Ok(out) => println!(
                "[{} ms] translation: {}\nexplanation: {}",
                started.elapsed().as_millis(),
                out.translation,
                out.explanation
            ),
            Err(err) => println!("[error] {err}"),
        }
    } else {
        match runtime.block_on(state.translate_text(&text)) {
            Ok(out) => println!("[{} ms] {out}", started.elapsed().as_millis()),
            Err(err) => println!("[error] {err}"),
        }
    }
}
