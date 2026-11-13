//! Generates章节 for a course from its transcripts, outside the UI.
//!
//! Usage: `cargo run --bin auto_chapters -- [course-id]`
//!
//! The course must currently carry a placeholder index (`全部视频`), which is
//! exactly what the in-app button requires as well. Everything else (textbook,
//! episode metadata, transcripts) is preserved by `build_index`.

use app_lib::courses::{Library, LIBRARY_FILE};
use app_lib::service::AppState;

fn main() {
    let requested = std::env::args().nth(1);
    let home = dirs::home_dir().expect("home directory");
    let app_data = home.join("Library/Application Support/com.matrixstudy.app");
    let library_path = app_data.join(LIBRARY_FILE);
    let library = Library::load(&library_path)
        .expect("read library")
        .expect("library.json 不存在");
    let course = match requested {
        Some(id) => library.courses.iter().find(|c| c.id == id),
        None => library.active(),
    }
    .expect("找不到课程")
    .clone();
    eprintln!("[auto-chapters] 课程：{}（{}）", course.title, course.id);

    let state = AppState::with_course(
        course.clone(),
        library_path,
        app_data.clone(),
        home.clone(),
    )
    .expect("初始化失败");
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    let result = runtime.block_on(state.auto_chapters(&course.id, |done, total| {
        eprintln!("[auto-chapters] {done}/{total}");
    }));
    match result {
        Ok(chapters) => println!("chapters={chapters}"),
        Err(error) => {
            eprintln!("失败：{error}");
            std::process::exit(1);
        }
    }
}
