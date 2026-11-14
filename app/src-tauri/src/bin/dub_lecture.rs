//! 为一讲生成中文配音版 mp4（DeepSeek TTS）。
//!
//! Usage: `cargo run --bin dub_lecture -- [course-id] [episode-id] [voice]`
//! 默认课程 = 当前激活课程，默认讲次 = p01，默认音色 = stella。

use app_lib::courses::{Library, LIBRARY_FILE};
use app_lib::service::AppState;

fn main() {
    let mut args = std::env::args().skip(1);
    let requested_course = args.next();
    let requested_episode = args.next().unwrap_or_else(|| "p01".to_string());
    let voice = args.next().unwrap_or_else(|| "stella".to_string());

    let home = dirs::home_dir().expect("home directory");
    let app_data = home.join("Library/Application Support/com.matrixstudy.app");
    let library_path = app_data.join(LIBRARY_FILE);
    let library = Library::load(&library_path)
        .expect("read library")
        .expect("library.json 不存在");
    let course = match requested_course {
        Some(id) => library.courses.iter().find(|c| c.id == id),
        None => library.active(),
    }
    .expect("找不到课程")
    .clone();
    eprintln!("[dub] 课程：{}（{}），讲次：{requested_episode}，音色：{voice}", course.title, course.id);

    let state = AppState::with_course(course.clone(), library_path, app_data, home)
        .expect("初始化失败");
    let runtime = tokio::runtime::Runtime::new().expect("tokio runtime");
    if std::env::var("DUB_SUBS_ONLY").is_ok() {
        match runtime.block_on(state.rebuild_dub_subtitles(&course.id, &requested_episode)) {
            Ok(lines) => println!("{lines}"),
            Err(error) => {
                eprintln!("失败：{error}");
                std::process::exit(1);
            }
        }
        return;
    }
    let result = runtime.block_on(state.dub_episode(
        &course.id,
        &requested_episode,
        &voice,
        std::env::var("DUB_FORCE").is_ok(),
        Some(std::sync::Arc::new(|done, total| {
            eprintln!("[dub] 块 {done}/{total}");
        })),
    ));
    match result {
        Ok(path) => println!("{path}"),
        Err(error) => {
            eprintln!("失败：{error}");
            std::process::exit(1);
        }
    }
}
