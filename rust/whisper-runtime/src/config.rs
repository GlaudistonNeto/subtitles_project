use crate::Result;
use std::env;
use std::path::PathBuf;
use crate::settings::Settings;

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub deepl_api_key: String,
    pub openrouter_api_key: String,
    pub openrouter_model: String,
    pub openrouter_base_url: String,
    pub openrouter_app_title: String,
    pub openrouter_app_url: String,
    pub whisper_model: String,
    pub model_root_path: PathBuf,
    pub host: String,
    pub port: u16,
    pub max_upload_mb: usize,
}

impl AppConfig {
    pub fn from_env(settings_path: Option<PathBuf>) -> Result<Self> {
        let _ = dotenvy::dotenv();
        let port = env::var("PORT").unwrap_or_else(|_| "3333".into()).parse()?;
        let max_upload_mb = env::var("MAX_UPLOAD_MB")
            .unwrap_or_else(|_| "500".into())
            .parse()?;
        
        let mut config = Self {
            deepl_api_key: env::var("DEEPL_API_KEY").unwrap_or_default(),
            openrouter_api_key: env::var("OPENROUTER_API_KEY").unwrap_or_default(),
            openrouter_model: env::var("OPENROUTER_MODEL").unwrap_or_else(|_| "openrouter/free".into()),
            openrouter_base_url: env::var("OPENROUTER_BASE_URL").unwrap_or_else(|_| "https://openrouter.ai/api/v1".into()),
            openrouter_app_title: env::var("OPENROUTER_APP_TITLE").unwrap_or_else(|_| "Subtitles App".into()),
            openrouter_app_url: env::var("OPENROUTER_APP_URL").unwrap_or_else(|_| "https://localhost".into()),
            whisper_model: env::var("WHISPER_MODEL").unwrap_or_else(|_| "large-v3".into()),
            model_root_path: env::var_os("WHISPER_MODEL_ROOT")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("tmp/whisper-models")),
            host: env::var("HOST").unwrap_or_else(|_| "localhost".into()),
            port,
            max_upload_mb,
        };

        if let Some(path) = settings_path {
            if let Ok(settings) = Settings::load(path) {
                config.openrouter_model = settings.openrouter_model;
            }
        }

        Ok(config)
    }
}