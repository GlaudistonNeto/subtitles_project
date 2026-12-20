use tauri::State;
use uuid::Uuid;
use whisper_runtime::{run_pipeline, PipelineConfig, PipelineOptions, OpenRouterConfig};
use crate::config::get_config;
use keyring::Entry;

#[tauri::command]
pub async fn start_job(
    state: State<'_, crate::AppState>,
    file_path: String,
) -> Result<String, String> {
    let path = std::path::Path::new(&file_path);
    if !path.exists() {
        return Err("File does not exist".to_string());
    }
    if !path.is_file() {
        return Err("Path is not a file".to_string());
    }

    let supported_extensions = ["mp4", "mkv", "avi", "mov", "flv", "wmv", "webm", "mp3", "wav", "m4a", "aac", "ogg"];
    if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
        if !supported_extensions.contains(&ext.to_lowercase().as_str()) {
            return Err(format!("Unsupported file extension: .{}", ext));
        }
    } else {
        return Err("File has no extension".to_string());
    }
    if !path.is_file() {
        return Err("Path is not a file".to_string());
    }

    let supported_extensions = ["mp4", "mkv", "avi", "mov", "flv", "wmv", "webm", "mp3", "wav", "m4a", "aac", "ogg"];
    if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
        if !supported_extensions.contains(&ext.to_lowercase().as_str()) {
            return Err(format!("Unsupported file extension: .{}", ext));
        }
    } else {
        return Err("File has no extension".to_string());
    }

    let job_id = Uuid::new_v4().to_string();
    let db = state.db.clone();

    // Record the job in the database
    db.add_job(&job_id, &file_path).map_err(|e| e.to_string())?;

    // Spawn the background task
    let job_id_clone = job_id.clone();
    let file_path_clone = file_path.clone();
    let db_clone = db.clone();
    let job_id_for_spawn = job_id_clone.clone();

    tokio::spawn(async move {
        // Update status to processing
        let _ = db_clone.update_job_status(&job_id_for_spawn, "processing");

        // Configure the pipeline
        let cfg = get_config();
        let pipeline_config = PipelineConfig {
            deepl_api_key: cfg.deepl_api_key.clone(),
            openrouter: OpenRouterConfig {
                api_key: cfg.openrouter_api_key.clone(),
                base_url: cfg.openrouter_base_url.clone(),
                model: cfg.openrouter_model.clone(),
                app_title: cfg.openrouter_app_title.clone(),
                app_url: cfg.openrouter_app_url.clone(),
            },
            model_root_path: cfg.model_root_path.clone(),
        };
        let options = PipelineOptions {
            language: "en".to_string(),
            skip_refine: false,
            output_path: None,
            whisper_model: cfg.whisper_model.clone(),
            keep_audio: false,
            openrouter: pipeline_config.openrouter.clone(),
        };

        // Run the pipeline
        let db_for_blocking = db_clone.clone();
        let job_id_for_blocking = job_id_for_spawn.clone();
        let result = tokio::task::spawn_blocking(move || {
            let db_inner = db_for_blocking.clone();
            let job_id_inner = job_id_for_blocking.clone();
            run_pipeline(file_path_clone, &options, &cfg, move |status| {
                let _ = db_inner.update_job_status(&job_id_inner, status);
            })
        }).await;

        match result {
            Ok(Ok(path)) => {
                let _ = db_clone.update_job_status(&job_id_for_spawn, "completed");
                println!("Job {} completed. Output: {:?}", job_id_for_spawn, path);
            }
            Ok(Err(e)) => {
                let _ = db_clone.update_job_status(&job_id_for_spawn, "failed");
                eprintln!("Job {} failed: {:?}", job_id_for_spawn, e);
            }
            Err(error) => {
                let _ = db_clone.update_job_status(&job_id_for_spawn, "failed");
                eprintln!("Job {} worker failed: {:?}", job_id_for_spawn, error);
            }
        };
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
pub async fn save_api_key(
    key: String,
) -> Result<(), String> {
    let entry = Entry::new("subtitles_project", "openrouter_key")
        .map_err(|e| e.to_string())?;
    
    entry.set_password(&key).map_err(|e| e.to_string())?;
    
    Ok(())
}

#[tauri::command]
pub async fn get_openrouter_status() -> Result<bool, String> {
    let entry = Entry::new("subtitles_project", "openrouter_key")
        .map_err(|e| e.to_string())?;
    
    Ok(entry.get_password().map(|key| !key.is_empty()).unwrap_or(false))
}

#[tauri::command]
pub async fn generate_subtitles(
    _state: State<'_, crate::AppState>,
    __file_path: String,
) -> Result<String, String> {
    // TODO: Implement actual logic
    Ok("Job started".to_string())
}
