use crate::config::AppConfig;
use crate::openrouter::OpenRouterConfig;
use crate::pipeline::{run_pipeline, PipelineOptions};
use crate::utils::{bad_request, cookie_value, download_stem, supported_extension, CSRF_COOKIE};
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Multipart, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use tower_http::limit::RequestBodyLimitLayer;
use uuid::Uuid;

pub const HOME_PAGE: &str = r#"
<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>Subtitle Generator</title>
    <style>
        body { font-family: sans-serif; max-width: 800px; margin: 2em auto; padding: 0 1em; }
        form { border: 1px solid #ccc; padding: 1em; border-radius: 8px; }
        p { margin: 0.75em 0; }
    </style>
</head>
<body>
    <h1>Subtitle Generator</h1>
    <form action="/subtitles" method="post" enctype="multipart/form-data">
        <input type="hidden" name="_csrf" value="__CSRF_TOKEN__">
        <p>Select a file to generate subtitles:</p>
        <p><input type="file" name="video" required></p>
        <p>
            <label>Source language:
                <select name="language">
                    <option value="auto" selected>Auto-detect</option>
                    <option value="ja">Japanese</option>
                    <option value="zh">Chinese</option>
                    <option value="en">English</option>
                    <option value="es">Spanish</option>
                    <option value="pt">Portuguese</option>
                    <option value="de">German</option>
                    <option value="ru">Russian</option>
                </select>
            </label>
        </p>
        <p>
            <label><input type="checkbox" name="skipRefine" value="on"> Skip refinement</label>
        </p>
        <button type="submit">Generate</button>
    </form>
</body>
</html>
"#;

pub const RFC5987_ENCODE_SET: &AsciiSet = &NON_ALPHANUMERIC;

const UPLOAD_DIRECTORY: &str = "tmp/uploads";
const PROCESSING_FAILED: &str = "Subtitle processing failed. Please try again.";

#[derive(Clone)]
struct AppState {
    config: AppConfig,
    processing: Arc<AtomicBool>,
}

struct ProcessingGuard(Arc<AtomicBool>);

impl Drop for ProcessingGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[derive(Default)]
struct TemporaryFiles(Vec<PathBuf>);

impl Drop for TemporaryFiles {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

struct Upload {
    path: PathBuf,
    client_name: String,
}

fn server_error(message: &'static str) -> Response {
    (StatusCode::INTERNAL_SERVER_ERROR, message).into_response()
}

pub async fn serve(config: AppConfig) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let body_limit = config
        .max_upload_mb
        .saturating_mul(1024 * 1024)
        .saturating_add(1024 * 1024);
    let state = AppState {
        config: config.clone(),
        processing: Arc::new(AtomicBool::new(false)),
    };
    let app = Router::new()
        .route("/", get(home))
        .route("/subtitles", post(subtitles))
        .with_state(state)
        .layer(DefaultBodyLimit::disable())
        .layer(RequestBodyLimitLayer::new(body_limit));
    let listener = tokio::net::TcpListener::bind((config.host.as_str(), config.port)).await?;
    eprintln!("Subtitle server listening on http://{}:{}", config.host, config.port);
    axum::serve(listener, app).await?;
    Ok(())
}

async fn home() -> Response {
    let token = Uuid::new_v4().to_string();
    let page = HOME_PAGE.replace("__CSRF_TOKEN__", &token);
    let mut response = (StatusCode::OK, [(CONTENT_TYPE, "text/html; charset=utf-8")], page).into_response();
    if let Ok(cookie) = HeaderValue::from_str(&format!(
        "{CSRF_COOKIE}={token}; Path=/; SameSite=Strict; HttpOnly"
    )) {
        response.headers_mut().insert(SET_COOKIE, cookie);
    }
    response
}

async fn subtitles(
    State(state): State<AppState>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Response {
    if state
        .processing
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "A subtitle is already being processed. Please try again shortly.",
        )
            .into_response();
    }
    let _processing = ProcessingGuard(state.processing.clone());
    let max_upload_bytes = state.config.max_upload_mb.saturating_mul(1024 * 1024) as u64;
    let mut temporary_files = TemporaryFiles::default();
    let mut upload: Option<Upload> = None;
    let mut csrf = None;
    let mut language = "auto".to_owned();
    let mut skip_refine = false;

    loop {
        let field = match multipart.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => break,
            Err(_) => return bad_request("Invalid multipart request."),
        };
        let name = field.name().unwrap_or_default().to_owned();
        match name.as_str() {
            "video" => {
                if upload.is_some() {
                    return bad_request("Only one video file is allowed.");
                }
                let Some(client_name) = field.file_name().map(str::to_owned) else {
                    return bad_request("The video field is required.");
                };
                let Some(extension) = supported_extension(&client_name) else {
                    return bad_request("Unsupported file extension.");
                };
                let directory = PathBuf::from(UPLOAD_DIRECTORY);
                if tokio::fs::create_dir_all(&directory).await.is_err() {
                    return server_error("Could not store upload.");
                }
                let path = directory.join(format!("{}.{}", Uuid::new_v4(), extension.to_ascii_lowercase()));
                let mut file = match tokio::fs::File::create(&path).await {
                    Ok(file) => file,
                    Err(_) => return server_error("Could not store upload."),
                };
                // Registrado antes de gravar, para que um upload interrompido também seja apagado.
                temporary_files.0.push(path.clone());
                let mut size = 0_u64;
                let mut field = field;
                loop {
                    let chunk = match field.chunk().await {
                        Ok(Some(chunk)) => chunk,
                        Ok(None) => break,
                        Err(_) => return bad_request("Invalid multipart file data."),
                    };
                    size = size.saturating_add(chunk.len() as u64);
                    if size > max_upload_bytes {
                        return (
                            StatusCode::PAYLOAD_TOO_LARGE,
                            "Uploaded file exceeds the configured size limit.",
                        )
                            .into_response();
                    }
                    if file.write_all(&chunk).await.is_err() {
                        return server_error("Could not store upload.");
                    }
                }
                if file.flush().await.is_err() {
                    return server_error("Could not store upload.");
                }
                drop(file);
                upload = Some(Upload { path, client_name });
            }
            "_csrf" => match field.text().await {
                Ok(value) => csrf = Some(value),
                Err(_) => return bad_request("Invalid CSRF token."),
            },
            "language" => match field.text().await {
                Ok(value) => language = value,
                Err(_) => return bad_request("Invalid language."),
            },
            "skipRefine" => match field.text().await {
                Ok(value) if ["", "true", "false", "1", "0", "on", "off"].contains(&value.as_str()) => {
                    skip_refine = matches!(value.as_str(), "true" | "1" | "on");
                }
                _ => return bad_request("Invalid skipRefine value."),
            },
            _ => {
                if field.bytes().await.is_err() {
                    return bad_request("Invalid multipart field.");
                }
            }
        }
    }

    let Some(cookie) = cookie_value(&headers, CSRF_COOKIE) else {
        return bad_request("Invalid CSRF token.");
    };
    if csrf.as_deref() != Some(cookie.as_str()) {
        return bad_request("Invalid CSRF token.");
    }
    if !matches!(language.as_str(), "ja" | "zh" | "en" | "es" | "pt" | "de" | "ru" | "auto") {
        return bad_request("Invalid language.");
    }
    let Some(upload) = upload else {
        return bad_request("The video field is required.");
    };

    let output_path = PathBuf::from(UPLOAD_DIRECTORY).join(format!("{}.srt", Uuid::new_v4()));
    temporary_files.0.push(output_path.clone());
    let options = PipelineOptions {
        language,
        skip_refine,
        output_path: Some(output_path),
        openrouter: OpenRouterConfig {
            api_key: state.config.openrouter_api_key.clone(),
            base_url: state.config.openrouter_base_url.clone(),
            model: state.config.openrouter_model.clone(),
            app_title: state.config.openrouter_app_title.clone(),
            app_url: state.config.openrouter_app_url.clone(),
        },
        whisper_model: state.config.whisper_model.clone(),
        keep_audio: false,
    };

    let input_path = upload.path.clone();
    let config = state.config.clone();
    let generated = match tokio::task::spawn_blocking(move || {
        run_pipeline(input_path, &options, &config, |_| {})
    })
    .await
    {
        Ok(Ok(path)) => path,
        Ok(Err(error)) => {
            eprintln!("Subtitle generation failed: {error}");
            return server_error(PROCESSING_FAILED);
        }
        Err(error) => {
            eprintln!("Subtitle worker failed: {error}");
            return server_error(PROCESSING_FAILED);
        }
    };
    let body = match tokio::fs::read(generated).await {
        Ok(body) => body,
        Err(_) => return server_error(PROCESSING_FAILED),
    };
    let stem = download_stem(&upload.client_name);
    let filename = format!("{stem}.en.srt");
    let encoded = utf8_percent_encode(&filename, RFC5987_ENCODE_SET);
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/x-subrip; charset=utf-8"),
    );
    if let Ok(value) = HeaderValue::from_str(&format!(
        "attachment; filename=\"subtitles.en.srt\"; filename*=UTF-8''{encoded}"
    )) {
        response.headers_mut().insert(CONTENT_DISPOSITION, value);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::{cookie_value, download_stem, supported_extension, CSRF_COOKIE, HOME_PAGE};
    use axum::http::{header::COOKIE, HeaderMap, HeaderValue};

    #[test]
    fn validates_upload_extensions_case_insensitively() {
        assert_eq!(supported_extension("clip.MP4").as_deref(), Some("mp4"));
        assert_eq!(supported_extension("clip.exe"), None);
    }

    #[test]
    fn sanitizes_download_name_without_losing_unicode() {
        assert_eq!(download_stem("../動画 clip.mp4"), "動画 clip");
        assert_eq!(download_stem("C:\\folder\\clip.mov"), "clip");
    }

    #[test]
    fn reads_csrf_cookie_from_cookie_header() {
        let mut headers = HeaderMap::new();
        headers.insert(COOKIE, HeaderValue::from_static("other=value; subtitle_csrf=token"));
        assert_eq!(cookie_value(&headers, CSRF_COOKIE).as_deref(), Some("token"));
    }

    #[test]
    fn home_page_field_names_match_the_handler() {
        assert!(HOME_PAGE.contains("name=\"video\""));
        assert!(HOME_PAGE.contains("name=\"_csrf\""));
        assert!(HOME_PAGE.contains("name=\"language\""));
        assert!(HOME_PAGE.contains("name=\"skipRefine\""));
        assert!(HOME_PAGE.contains("__CSRF_TOKEN__"));
    }
}
