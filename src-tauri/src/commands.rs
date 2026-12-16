use std::sync::Arc;
use tauri::State;
use uuid::Uuid;
use whisper_runtime::{run_pipeline, PipelineConfig, PipelineOptions};
use crate::config::get_config;
use crate::db::DbManager;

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
    tokio::spawn(async move {
        // Update status to processing
        let _ = db.update_job_status(&job_id, "processing");

        // Configure the pipeline
        let cfg = get_config();
        let pipeline_config = PipelineConfig {
            deepl_api_key: cfg.deepl_api_key.clone(),
            ollama_host: cfg.ollama_host.clone(),
            model_root_path: cfg.model_root_path.clone(),
        };
        let options = PipelineOptions {
            language: "en".to_string(),
            skip_refine: false,
            output_path: None,
            ollama_model: cfg.ollama_model.clone(),
            whisper_model: cfg.whisper_model.clone(),
            keep_audio: false,
        };

        // Run the pipeline
        match run_pipeline(file_path.clone().into(), &options, &pipeline_config) {
            Ok(path) => {
                let _ = db.update_job_status(&job_id, "completed");
                println!("Job {} completed. Output: {:?}", job_id, path);
            }
            Err(e) => {
                let _ = db.update_job_status(&job_id, "failed");
                eprintln!("Job {} failed: {:?}", job_id, e);
            }
        }
    });

    Ok(format!("Job {} started", job_id))
}

#[tauri::command]
pub async fn get_job_status(
    state: State<'_, crate::AppState>,
    job_id: String,
) -> Result<String, String> {
    let conn = state.db.conn.lock().unwrap();
    let mut stmt = conn.prepare("SELECT status FROM jobs WHERE id = ?").unwrap();
    let status: String = stmt.query_row([job_id], |row| row.get(0)).map_err(|e| e.to_string())?;
    Ok(status)
}
