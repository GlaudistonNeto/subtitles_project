mod db;
mod tests;
mod config;
mod commands;

use db::DbManager;
use std::sync::Arc;
use tauri::State;
use uuid::Uuid;
use whisper_runtime::{run_pipeline, PipelineConfig, PipelineOptions};
use config::get_config;

pub struct AppState {
    pub db: DbManager,
}

pub fn run() {
    // Initialize DbManager with a local path
    let db_manager = DbManager::new(std::path::PathBuf::from("subtitles.db"));
    let state = AppState { db: db_manager };

    tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::generate_subtitles,
            commands::get_job_status
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
