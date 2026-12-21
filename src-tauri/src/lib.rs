mod db;
mod tests;
mod config;
pub mod commands;

use db::DbManager;


pub struct AppState {
    pub db: DbManager,
}

pub fn run() {
    // Initialize DbManager with a local path
    let db_manager = DbManager::new(std::path::PathBuf::from("subtitles.db"));
    let state = AppState { db: db_manager };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::generate_subtitles,
            commands::get_job_status,
            commands::save_api_key,
            commands::get_openrouter_status
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
