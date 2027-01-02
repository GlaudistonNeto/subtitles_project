mod db;
mod tests;
mod config;
pub mod commands;

use db::DbManager;
use tauri::Manager;

pub struct AppState {
    pub db: DbManager,
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            // O banco fica na pasta de dados do app (fora de `src-tauri`), para
            // o `cargo tauri dev` não reiniciar toda vez que um job grava nele.
            let data_dir = app.path().app_data_dir()?;
            let db = DbManager::new(data_dir.join("subtitles.db"));
            app.manage(AppState { db });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::start_job,
            commands::get_job_status,
            commands::get_job_details,
            commands::check_for_update,
            commands::install_update,
            commands::save_api_key,
            commands::get_openrouter_status
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
