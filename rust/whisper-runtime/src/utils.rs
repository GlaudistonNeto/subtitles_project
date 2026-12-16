use std::path::Path;
use axum::http::HeaderMap;
use axum::response::IntoResponse;

pub const COOKIE: &str = "cookie";
pub const CSRF_COOKIE: &str = "subtitle_csrf";
pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "mov", "webm", "avi", "mp3", "wav", "m4a", "flac", "ogg",
];

pub fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .filter_map(|cookie| cookie.trim().split_once('='))
        .find_map(|(key, value)| (key == name).then(|| value.to_owned()))
}

pub fn supported_extension(filename: &str) -> Option<String> {
    let filename = filename.replace('\\', "/");
    let extension = Path::new(filename.rsplit('/').next()?)
        .extension()?
        .to_str()?
        .to_ascii_lowercase();
    SUPPORTED_EXTENSIONS
        .contains(&extension.as_str())
        .then_some(extension)
}

pub fn download_stem(filename: &str) -> String {
    let filename = filename.replace('\\', "/");
    let base = filename.rsplit('/').next().unwrap_or_default();
    Path::new(base)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("subtitle")
        .chars()
        .filter(|character| !character.is_control() && *character != '/' && *character != '\\')
        .collect::<String>()
        .trim()
        .to_owned()
}

pub fn bad_request(message: &'static str) -> axum::response::Response {
    (axum::http::StatusCode::BAD_REQUEST, message).into_response()
}
