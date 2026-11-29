pub mod annotation;
mod asr;
mod autochapters;
mod bilibili;
mod textbook;
mod catalog;
mod ccs;
mod corrections;
pub mod courses;
mod derivation;
pub mod formula;
pub mod highlight;
mod dub;
mod compaction;
mod history;
mod commands;
mod config;
pub mod failover;
mod llm;
mod media;
mod meter;
/// Public so the integration test in `tests/` can validate the shipped
/// index.json against the real serde model.
pub mod models;
pub mod ocw;
pub mod paper;
mod paths;
mod retrieval;
pub mod service;
pub mod spec;
mod settings;
mod store;
mod transcript;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let handle = app.handle().clone();
            let state = commands::build_state(&handle)?;
            if let Ok(library) = state.library() {
                for course in library.courses.iter() {
                    commands::allow_course_assets(&handle, &course.path);
                }
            }
            app.manage(state);

            // Build the course search index off the main path: parsing ~35 MB of
            // transcripts must not delay the first question. Retrieval simply
            // returns nothing until the build finishes.
            let index_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let state = index_handle.state::<service::AppState>();
                match state.ensure_course_index() {
                    Ok(0) => eprintln!("[course-index] up to date"),
                    Ok(n) => eprintln!("[course-index] built {n} chunks"),
                    Err(e) => eprintln!("[course-index] failed: {e}"),
                }
            });
            Ok(())
        })

        .invoke_handler(tauri::generate_handler![
            commands::load_index,
            commands::resolve_asset,
            commands::get_transcript_window,
            commands::get_llm_config,
            commands::reload_llm_config,
            commands::save_manual_override,
            commands::log_frontend,
            commands::log_frontend_error,
            commands::chat,
            commands::load_latest_session,
            commands::list_models,
            commands::select_model,
            commands::test_llm_connection,
            commands::load_transcript_lines,
            commands::list_courses,
            commands::scan_course,
            commands::add_course,
            commands::switch_course,
            commands::remove_course,
            commands::auto_chapters,
            commands::dub_episode,
            commands::list_dubbed,
            commands::rebuild_dub_subtitles,
            commands::analyze_frame,
            commands::analyze_figure,
            commands::explain_formula,
            commands::list_formulas,
            commands::delete_formula,
            commands::paper_insights,
            commands::list_highlights,
            commands::translate_text,
            commands::annotate_text,
            commands::save_highlight,
            commands::attach_annotation,
            commands::update_highlight_note,
            commands::delete_highlight,
            commands::list_derivations,
            commands::delete_derivation,
            commands::cancel_task,
            commands::course_status,
            commands::course_statuses,
            commands::probe_bilibili,
            commands::search_bilibili,
            commands::bilibili_thumb,
            commands::probe_ocw,
            commands::import_ocw,
            commands::import_bilibili,
            commands::probe_paper,
            commands::discover_papers,
            commands::import_paper,
            commands::probe_spec,
            commands::import_spec,
            commands::spec_html,
            commands::attach_textbook,
            commands::download_textbook
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
