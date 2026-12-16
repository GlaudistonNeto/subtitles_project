use whisper_runtime::config::AppConfig;

pub fn get_config() -> AppConfig {
    AppConfig::from_env().expect("Failed to load configuration")
}
