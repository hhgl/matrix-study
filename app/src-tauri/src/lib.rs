pub mod agent;
pub mod annotation;
mod asr;
mod autochapters;
pub mod card;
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
mod context;
mod history;
mod idea;
mod imagegen;
mod commands;
mod diary;
#[doc(hidden)]
pub use commands::{course_id_from, paper_base_dir};
mod config;
pub mod failover;
mod llm;
mod mcp;
mod media;
pub mod memory;
pub mod mine;
pub mod news;
mod openalex;
/// Public so the integration test in `tests/` can validate the shipped
/// index.json against the real serde model.
pub mod models;
pub mod ocw;
pub mod paper;
mod prompts;
mod paths;
pub mod pdf_outline;
pub mod reading;
pub mod reader;
mod paper_meta;
mod paper_notebooks;
mod notebooklm;
mod research;
mod research_history;
mod studio;
mod studio_export;
mod team;
mod retrieval;
pub mod skills;
pub mod service;
pub mod spec;
mod settings;
mod store;
mod transcript;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
/// True when a passage already reads as Chinese (more than 30% CJK characters),
/// so translation can be skipped for it. Mirrors `looksChinese` on the frontend.
pub fn text_is_chinese(text: &str) -> bool {
    let mut cjk = 0usize;
    let mut letters = 0usize;
    for ch in text.chars() {
        if ch.is_whitespace() || ch.is_ascii_punctuation() {
            continue;
        }
        letters += 1;
        let code = ch as u32;
        let is_cjk = (0x4E00..=0x9FFF).contains(&code)
            || (0x3400..=0x4DBF).contains(&code)
            || (0xF900..=0xFAFF).contains(&code)
            || (0x3000..=0x303F).contains(&code)
            || (0xFF00..=0xFFEF).contains(&code);
        if is_cjk {
            cjk += 1;
        }
    }
    letters > 0 && cjk * 10 >= letters * 3
}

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
            // PR6：重启后若队列里还有排队/重试任务，唤醒 worker 续跑。
            let jobs_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let state = jobs_handle.state::<service::AppState>();
                if state.preferences().candidate_extraction_enabled {
                    memory::spawn_extraction_worker(jobs_handle.clone());
                }
            });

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
            commands::diary_list_month,
            commands::diary_read,
            commands::diary_save,
            commands::diary_today_draft,
            commands::diary_save_image,
            commands::diary_assets_dir,
            commands::load_latest_session,
            commands::list_models,
            commands::list_prompts,
            commands::save_prompt,
            commands::select_model,
            commands::mcp_list_servers,
            commands::mcp_upsert_server,
            commands::mcp_remove_server,
            commands::mcp_list_tools,
            commands::mcp_call_tool,
            commands::save_generated_image,
            commands::get_image_gen_config,
            commands::save_image_gen_config,
            commands::get_user_preferences,
            commands::set_cross_session_recall,
            commands::set_candidate_extraction_enabled,
            commands::list_memory_jobs,
            commands::retry_memory_job,
            commands::test_llm_connection,
            commands::load_transcript_lines,
            commands::list_courses,
            commands::scan_course,
            commands::add_course,
            commands::switch_course,
            commands::remove_course,
            commands::set_course_group,
            commands::list_skills,
            commands::preview_skill,
            commands::set_skill_enabled,
            commands::set_skill_source,
            commands::sync_skills,
            commands::create_paper_group,
            commands::rename_paper_group,
            commands::delete_paper_group,
            commands::set_paper_group,
            commands::auto_chapters,
            commands::dub_episode,
            commands::list_dubbed,
            commands::rebuild_dub_subtitles,
            commands::cancel_analysis,
            commands::analyze_frame,
            commands::analyze_figure,
            commands::explain_formula,
            commands::list_formulas,
            commands::delete_formula,
            commands::paper_insights,
            commands::mine_sentences,
            commands::list_mined_sentences,
            commands::set_mined_status,
    commands::read_mined_sentence,
            commands::paper_card,
            commands::load_reader,
            commands::generate_reader,
            commands::export_reader,
            commands::list_highlights,
            commands::translate_text,
            commands::translate_many,
            commands::news_digest,
            commands::search_github,
            commands::search_hn,
            commands::search_hf_daily,
            commands::fetch_radar_rss,
            commands::translate_document,
            commands::annotate_text,
            commands::close_read_text,
            commands::list_readings,
            commands::delete_reading,
            commands::export_readings_obsidian,
            commands::save_highlight,
            commands::attach_annotation,
            commands::attach_close_reading,
            commands::update_highlight_note,
            commands::delete_highlight,
            commands::set_highlight_answer,
            commands::set_highlight_color,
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
            commands::import_local_paper,
            commands::probe_spec,
            commands::import_spec,
            commands::spec_html,
            commands::attach_textbook, commands::add_course_supplement, commands::remove_course_supplement, commands::open_course_supplement,
            research_history::ask_research,
            research_history::cancel_research,
            notebooklm::list_notebooklm_notebooks,
            notebooklm::list_notebooklm_sources,
            notebooklm::list_notebooklm_studio,
            notebooklm::create_notebooklm_slide_deck,
            notebooklm::get_notebooklm_studio_item,
            notebooklm::download_notebooklm_studio_item,
            notebooklm::login_notebooklm,
            research_history::load_research_history,
            research_history::save_research_note,
            team::plan_team,
            team::run_team,
            team::start_team,
            team::update_team_plan,
            team::get_team_run,
            team::list_team_runs,
            team::cancel_team,
            team::report_team,
            team::retry_team_task,
            studio::list_studio_artifacts,
            studio::list_studio_tasks,
            studio::delete_studio_task,
            studio::revise_studio_artifact,
            studio::save_studio_artifact,
            studio::delete_studio_artifact,
            studio::rename_studio_artifact,
            studio::export_studio_artifact,
            studio::open_studio_artifact_page,
            idea::list_idea_cards,
            idea::save_idea_card,
            idea::delete_idea_card,
            idea::list_business_problems,
            idea::add_business_problem,
            idea::delete_business_problem,
            idea::distill_idea,
            memory::list_agent_memories,
            memory::save_agent_memory,
            memory::delete_agent_memory,
            memory::set_agent_memory_state,
            memory::set_agent_memory_pinned,
            paper_notebooks::load_paper_notebooks,
            paper_notebooks::queue_notebook_papers,
            paper_notebooks::import_notebook_paper,
            paper_notebooks::save_paper_notebook,
            paper_notebooks::delete_paper_notebook,
            paper_notebooks::save_chat_note,
            commands::download_textbook
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}




