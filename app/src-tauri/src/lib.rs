mod catalog;
mod ccs;
mod history;
mod commands;
mod config;
pub mod failover;
mod llm;
mod media;
/// Public so the integration test in `tests/` can validate the shipped
/// index.json against the real serde model.
pub mod models;
mod paths;
mod service;
mod settings;
mod store;
mod transcript;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let handle = app.handle().clone();
            let state = commands::build_state(&handle)?;
            app.manage(state);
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
            commands::select_model
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
