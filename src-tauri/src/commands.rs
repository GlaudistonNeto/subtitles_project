use tauri::State;
use uuid::Uuid;
use whisper_runtime::{run_pipeline, PipelineConfig, PipelineOptions, OpenRouterConfig};
use crate::config::get_config;

#[tauri::command]
pub async fn generate_subtitles(
    state: State<'_, crate::AppState>,
    file_path: String,
) -> Result<String, String> {
    let job_id = Uuid::new_v4().to_string();
    let db = state.db.clone();

    // Record the job in the database
    db.add_job(&job_id, &file_path).map_err(|e| e.to_string())?;

    println!("Received request to generate subtitles for: {} (Job ID: {})", file_path, job_id);
    
    // Spawn the background task
    let job_id_clone = job_id.clone();
    tokio::spawn(async move {
        // Update status to processing
        let _ = db.update_job_status(&job_id_clone, "processing");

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
        let result = tokio::task::spawn_blocking(move || {
            run_pipeline(file_path.clone(), &options, &cfg)
        }).await;


        match result {
            Ok(Ok(path)) => {
                let _ = db.update_job_status(&job_id_clone, "completed");
                println!("Job {} completed. Output: {:?}", job_id_clone, path);
            }
            Ok(Err(e)) => {
                let _ = db.update_job_status(&job_id_clone, "failed");
                eprintln!("Job {} failed: {:?}", job_id_clone, e);
            }
            Err(error) => {
                let _ = db.update_job_status(&job_id_clone, "failed");
                eprintln!("Job {} worker failed: {:?}", job_id_clone, error);
            }
        };
    });

    Ok(format!("Job {} started", job_id))
}

use keyring::Entry;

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
pub async fn set_openrouter_key(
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
    
    match entry.get_password() {
        Ok(_) => Ok(true),
        Err(_) => Ok(false),
    }
}
