use keyring::Entry;
use tauri::State;
use uuid::Uuid;
use whisper_runtime::{run_pipeline, OpenRouterConfig, PipelineOptions};

use crate::config::get_config;
use crate::db::JobDetails;
use tauri_plugin_updater::UpdaterExt;

const KEYRING_SERVICE: &str = "subtitles_project";
const KEYRING_USER: &str = "openrouter_key";
const KEYRING_UNAVAILABLE: &str =
    "The system keyring is not available. Set the OpenRouter key in the .env file instead.";

const SUPPORTED_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "avi", "mov", "flv", "wmv", "webm", "mp3", "wav", "m4a", "aac", "ogg",
];

fn validate_media_path(file_path: &str) -> Result<(), String> {
    let path = std::path::Path::new(file_path);
    if !path.exists() {
        return Err("File does not exist".to_string());
    }
    if !path.is_file() {
        return Err("Path is not a file".to_string());
    }
    match path.extension().and_then(|ext| ext.to_str()) {
        Some(ext) if SUPPORTED_EXTENSIONS.contains(&ext.to_lowercase().as_str()) => Ok(()),
        Some(ext) => Err(format!("Unsupported file extension: .{ext}")),
        None => Err("File has no extension".to_string()),
    }
}

/// Chave salva pelo botão "Save Key" (cofre do sistema), se existir.
fn stored_openrouter_key() -> Option<String> {
    Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .ok()?
        .get_password()
        .ok()
        .filter(|key| !key.is_empty())
}

#[tauri::command]
pub async fn start_job(
    state: State<'_, crate::AppState>,
    file_path: String,
) -> Result<String, String> {
    validate_media_path(&file_path)?;

    let job_id = Uuid::new_v4().to_string();
    let db = state.db.clone();
    db.add_job(&job_id, &file_path).map_err(|e| e.to_string())?;

    let task_job_id = job_id.clone();
    tokio::spawn(async move {
        let _ = db.update_job_status(&task_job_id, "processing");

        let blocking_db = db.clone();
        let blocking_job_id = task_job_id.clone();
        let result = tokio::task::spawn_blocking(move || {
            // A configuração e a leitura do cofre ficam aqui dentro porque
            // o acesso ao keyring é síncrono e pode demorar.
            let mut cfg = get_config().clone();
            if let Some(key) = stored_openrouter_key() {
                cfg.openrouter_api_key = key;
            }
            let options = PipelineOptions {
                language: "auto".to_string(),
                skip_refine: false,
                output_path: None,
                whisper_model: cfg.whisper_model.clone(),
                keep_audio: false,
                openrouter: OpenRouterConfig {
                    api_key: cfg.openrouter_api_key.clone(),
                    base_url: cfg.openrouter_base_url.clone(),
                    model: cfg.openrouter_model.clone(),
                    app_title: cfg.openrouter_app_title.clone(),
                    app_url: cfg.openrouter_app_url.clone(),
                },
            };
            run_pipeline(file_path, &options, &cfg, move |status| {
                let _ = blocking_db.update_job_status(&blocking_job_id, status);
            })
        })
        .await;

        match result {
            Ok(Ok(path)) => {
                let _ = db.complete_job(&task_job_id, &path.to_string_lossy());
                println!("Job {task_job_id} completed. Output: {path:?}");
            }
            Ok(Err(error)) => {
                let message = error.to_string();
                let _ = db.fail_job(&task_job_id, &message);
                eprintln!("Job {task_job_id} failed: {message}");
            }
            Err(error) => {
                let _ = db.fail_job(&task_job_id, "The processing task stopped unexpectedly.");
                eprintln!("Job {task_job_id} worker failed: {error}");
            }
        }
    });

    Ok(job_id)
}

#[tauri::command]
pub async fn get_job_status(
    state: State<'_, crate::AppState>,
    id: String,
) -> Result<String, String> {
    let db = state.db.clone();
    match db.get_job_status(&id) {
        Ok(Some(status)) => Ok(status),
        Ok(None) => Ok("not_found".to_string()),
        Err(e) => Err(e.to_string()),
    }
}

#[tauri::command]
pub async fn get_job_details(
    state: State<'_, crate::AppState>,
    id: String,
) -> Result<JobDetails, String> {
    let db = state.db.clone();
    match db.get_job_details(&id) {
        Ok(Some(details)) => Ok(details),
        Ok(None) => Ok(JobDetails {
            status: "not_found".to_string(),
            output_path: None,
            error_message: None,
        }),
        Err(e) => Err(e.to_string()),
    }
}

#[tauri::command]
pub async fn save_api_key(key: String) -> Result<(), String> {
    let entry = Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|error| {
        eprintln!("Keyring unavailable: {error}");
        KEYRING_UNAVAILABLE.to_string()
    })?;
    entry.set_password(&key).map_err(|error| {
        eprintln!("Could not store the key: {error}");
        KEYRING_UNAVAILABLE.to_string()
    })?;
    Ok(())
}

#[tauri::command]
pub async fn get_openrouter_status() -> Result<bool, String> {
    let entry = Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|e| e.to_string())?;
    Ok(entry
        .get_password()
        .map(|key| !key.is_empty())
        .unwrap_or(false))
}

#[derive(serde::Serialize)]
pub struct UpdateInfo {
    pub current_version: String,
    pub available: bool,
    pub version: Option<String>,
    pub notes: Option<String>,
}

#[tauri::command]
pub async fn check_for_update(app: tauri::AppHandle) -> Result<UpdateInfo, String> {
    let current_version = app.package_info().version.to_string();
    let updater = app.updater().map_err(|e| e.to_string())?;
    match updater.check().await.map_err(|e| e.to_string())? {
        Some(update) => Ok(UpdateInfo {
            current_version,
            available: true,
            version: Some(update.version.clone()),
            notes: update.body.clone(),
        }),
        None => Ok(UpdateInfo {
            current_version,
            available: false,
            version: None,
            notes: None,
        }),
    }
}

#[tauri::command]
pub async fn install_update(app: tauri::AppHandle) -> Result<(), String> {
    let updater = app.updater().map_err(|e| e.to_string())?;
    let Some(update) = updater.check().await.map_err(|e| e.to_string())? else {
        return Err("No update is available.".to_string());
    };
    update
        .download_and_install(|_chunk_length, _content_length| {}, || {})
        .await
        .map_err(|e| e.to_string())?;
    // No Windows o instalador encerra o app sozinho; no Linux é preciso reiniciar.
    app.restart()
}
