//! Minimal blocking OpenRouter client.
//!
//! Drop this file into `whisper-runtime/src/openrouter.rs`, add `pub mod openrouter;`
//! to `whisper-runtime/src/lib.rs`, and call `openrouter::chat(...)` wherever the
//! pipeline used to call Ollama.
//!
//! It is blocking on purpose: `run_pipeline` is already blocking and is always run
//! inside `spawn_blocking`, so no async runtime is needed here.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::Duration;

pub const DEFAULT_BASE_URL: &str = "https://openrouter.ai/api/v1";
pub const DEFAULT_MODEL: &str = "openrouter/free";

#[derive(Clone, Debug)]
pub struct OpenRouterConfig {
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    /// Sent as `X-Title` so the app is identifiable on OpenRouter (optional).
    pub app_title: String,
    /// Sent as `HTTP-Referer` (optional).
    pub app_url: String,
}

impl OpenRouterConfig {
    pub fn new(api_key: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            base_url: DEFAULT_BASE_URL.to_owned(),
            model: model.into(),
            app_title: "Subtitles App".to_owned(),
            app_url: "https://localhost".to_owned(),
        }
    }

    /// Development convenience only. Installed apps do not have your `.env` file.
    pub fn from_env() -> Option<Self> {
        let api_key = std::env::var("OPENROUTER_API_KEY").ok()?;
        if api_key.trim().is_empty() {
            return None;
        }
        let model = std::env::var("OPENROUTER_MODEL")
            .ok()
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_MODEL.to_owned());
        let mut cfg = Self::new(api_key, model);
        if let Ok(url) = std::env::var("OPENROUTER_BASE_URL") {
            if !url.trim().is_empty() {
                cfg.base_url = url.trim_end_matches('/').to_owned();
            }
        }
        Some(cfg)
    }
}

#[derive(Debug)]
pub enum OpenRouterError {
    MissingApiKey,
    Http(String),
    Status { code: u16, body: String },
    Api(String),
    EmptyResponse,
}

impl fmt::Display for OpenRouterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingApiKey => write!(f, "OpenRouter API key is not configured"),
            Self::Http(e) => write!(f, "OpenRouter request failed: {e}"),
            Self::Status { code, body } => write!(f, "OpenRouter returned HTTP {code}: {body}"),
            Self::Api(e) => write!(f, "OpenRouter API error: {e}"),
            Self::EmptyResponse => write!(f, "OpenRouter returned no content"),
        }
    }
}

impl std::error::Error for OpenRouterError {}

#[derive(Serialize)]
struct Message<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    messages: Vec<Message<'a>>,
    temperature: f32,
}

#[derive(Deserialize)]
struct ChatResponse {
    #[serde(default)]
    choices: Vec<Choice>,
    error: Option<ApiError>,
}

#[derive(Deserialize)]
struct Choice {
    message: ChoiceMessage,
}

#[derive(Deserialize)]
struct ChoiceMessage {
    content: Option<String>,
}

#[derive(Deserialize)]
struct ApiError {
    message: String,
}

/// Parses a chat-completions response body. Separate from `chat` so it is testable.
pub fn extract_content(body: &str) -> Result<String, OpenRouterError> {
    let parsed: ChatResponse =
        serde_json::from_str(body).map_err(|e| OpenRouterError::Http(format!("bad JSON: {e}")))?;
    // OpenRouter can return HTTP 200 with an `error` object (e.g. upstream provider failure).
    if let Some(err) = parsed.error {
        return Err(OpenRouterError::Api(err.message));
    }
    parsed
        .choices
        .into_iter()
        .next()
        .and_then(|c| c.message.content)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .ok_or(OpenRouterError::EmptyResponse)
}

/// Sends one system + user message and returns the assistant's text.
/// Retries on 429 and 5xx with exponential backoff (free models are often rate limited).
pub fn chat(
    cfg: &OpenRouterConfig,
    system: &str,
    user: &str,
) -> Result<String, OpenRouterError> {
    if cfg.api_key.trim().is_empty() {
        return Err(OpenRouterError::MissingApiKey);
    }

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| OpenRouterError::Http(e.to_string()))?;

    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
    let request = ChatRequest {
        model: &cfg.model,
        messages: vec![
            Message { role: "system", content: system },
            Message { role: "user", content: user },
        ],
        temperature: 0.2,
    };

    const MAX_ATTEMPTS: u32 = 4;
    let mut last_error = OpenRouterError::EmptyResponse;

    for attempt in 0..MAX_ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(Duration::from_secs(2u64.pow(attempt)));
        }

        let response = match client
            .post(&url)
            .bearer_auth(&cfg.api_key)
            .header("HTTP-Referer", &cfg.app_url)
            .header("X-Title", &cfg.app_title)
            .json(&request)
            .send()
        {
            Ok(r) => r,
            Err(e) => {
                last_error = OpenRouterError::Http(e.to_string());
                continue; // network hiccup: retry
            }
        };

        let status = response.status();
        let body = response
            .text()
            .map_err(|e| OpenRouterError::Http(e.to_string()))?;

        if status.is_success() {
            match extract_content(&body) {
                Ok(text) => return Ok(text),
                // Upstream provider errors and empty replies are worth one more try.
                Err(e @ (OpenRouterError::Api(_) | OpenRouterError::EmptyResponse)) => {
                    last_error = e;
                    continue;
                }
                Err(e) => return Err(e),
            }
        }

        let code = status.as_u16();
        last_error = OpenRouterError::Status { code, body };
        // Retry only on rate limit / server errors. 401, 402, 400 etc. will not fix themselves.
        if code != 429 && code < 500 {
            break;
        }
    }

    Err(last_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_message_content() {
        let body = r#"{"choices":[{"message":{"role":"assistant","content":"  Hello  "}}]}"#;
        assert_eq!(extract_content(body).unwrap(), "Hello");
    }

    #[test]
    fn surfaces_api_error_inside_200() {
        let body = r#"{"error":{"message":"Provider returned error","code":502}}"#;
        assert!(matches!(extract_content(body), Err(OpenRouterError::Api(_))));
    }

    #[test]
    fn empty_choices_is_an_error() {
        assert!(matches!(
            extract_content(r#"{"choices":[]}"#),
            Err(OpenRouterError::EmptyResponse)
        ));
    }

    #[test]
    fn missing_key_is_rejected_before_any_request() {
        let cfg = OpenRouterConfig::new("", DEFAULT_MODEL);
        assert!(matches!(chat(&cfg, "s", "u"), Err(OpenRouterError::MissingApiKey)));
    }
}
