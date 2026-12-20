//! Registers the documentary course packages into the user's library.json.
//!
//! Run: cargo run --example register_docs  (from app/src-tauri)
//! Reuses the app's own `write_placeholder_index` and `Library` so the JSON
//! format is exactly what the running app reads. Takes no effect until the
//! app restarts (library.json is loaded at startup).

use std::path::PathBuf;

struct Spec {
    dir: &'static str,
    title: &'static str,
}

const SPECS: &[Spec] = &[
    Spec { dir: "积极心理学-哈佛幸福课", title: "积极心理学（哈佛幸福课）" },
    Spec { dir: "人生第一次", title: "人生第一次" },
    Spec { dir: "幸福实验室", title: "幸福实验室" },
    Spec { dir: "压力的真相-BBC", title: "压力的真相（BBC）" },
    Spec { dir: "我们如何对抗抑郁", title: "我们如何对抗抑郁" },
];

fn main() {
    let base = PathBuf::from("/Users/hangl/Videos/纪录片课程");
    let lib_path = dirs_home().join("Library/Application Support/com.matrixstudy.app/library.json");

    let mut library = match app_lib::courses::Library::load(&lib_path) {
        Ok(Some(lib)) => lib,
        Ok(None) => {
            eprintln!("library.json not found at {}", lib_path.display());
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("load library failed: {e}");
            std::process::exit(1);
        }
    };

    for spec in SPECS {
        let path = base.join(spec.dir);
        if !path.is_dir() {
            eprintln!("skip (missing dir): {}", path.display());
            continue;
        }
        let scan = match app_lib::courses::scan(&path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("skip (scan {}): {e}", path.display());
                continue;
            }
        };
        if !scan.is_usable() {
            eprintln!("skip (no videos yet): {}", path.display());
            continue;
        }
        let id = local_course_id(spec.title, &path.to_string_lossy());
        if library.courses.iter().any(|c| c.id == id) {
            // Already registered: make sure the placeholder index exists (a
            // re-run after finishing downloads must rebuild the video list).
            if !path.join("data/index.json").is_file() {
                if let Err(e) = app_lib::courses::write_placeholder_index(&path, spec.title, "") {
                    eprintln!("placeholder index failed for {}: {e}", path.display());
                } else {
                    println!("re-indexed: {id}");
                }
            } else {
                println!("exists: {id}");
            }
            continue;
        }
        if let Err(e) = app_lib::courses::write_placeholder_index(&path, spec.title, "") {
            eprintln!("placeholder index failed for {}: {e}", path.display());
            continue;
        }
        let mut course = app_lib::courses::Course::new(id.clone(), spec.title, path.to_string_lossy().to_string());
        course.kind = String::new();
        match library.add(course) {
            Ok(()) => println!("registered: {id} -> {}", path.display()),
            Err(e) => eprintln!("add failed {id}: {e}"),
        }
    }

    if let Err(e) = library.save(&lib_path) {
        eprintln!("save library failed: {e}");
        std::process::exit(1);
    }
    println!("library saved: {}", lib_path.display());
}

fn dirs_home() -> PathBuf {
    std::env::var("HOME").map(PathBuf::from).unwrap_or_default()
}

/// Same shape as the app's `course_id_from` (slug-hash); the exact hash value
/// only needs to be unique within the library, so a local copy is fine here.
fn local_course_id(title: &str, path: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    let slug: String = title.chars().filter(|c| c.is_alphanumeric()).take(12).collect();
    format!("{}-{:04x}", if slug.is_empty() { "course" } else { &slug }, hasher.finish() as u16)
}
