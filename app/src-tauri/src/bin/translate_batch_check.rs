//! Debug helper: translate listing lines the way the discover page does.
//! ```sh
//! cargo run --quiet --bin translate_batch_check -- "Title one" "Author A, Author B"
//! ```
use std::path::PathBuf;

fn main() {
    let texts: Vec<String> = std::env::args().skip(1).collect();
    let data_dir = dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("com.matrixstudy.app");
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
    let started = std::time::Instant::now();
    let out = tokio::runtime::Runtime::new()
        .expect("runtime")
        .block_on(state.translate_many(&texts));
    eprintln!("[{} ms] {:?}", started.elapsed().as_millis(), out);
}
