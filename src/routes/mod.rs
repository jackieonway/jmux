// SPDX-License-Identifier: MIT
//! HTTP route modules and shared handler helpers.

pub mod auth;
pub mod codex_tasks;
pub mod diagnostics;
pub mod phone;
pub mod providers;
pub mod settings;
#[cfg(target_os = "linux")]
pub mod status;
#[cfg(windows)]
#[path = "windows_status.rs"]
pub mod status;
#[cfg(any(windows, target_os = "linux"))]
pub(crate) mod status_metrics;
#[cfg(not(any(windows, target_os = "linux")))]
pub mod status {
    use crate::{auth, errors::AppError, state::AppState};
    use axum::{extract::State, http::HeaderMap, response::Response};
    use std::sync::Arc;
    pub async fn server_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
        if let Err(resp) = auth::require_auth(&state, &headers) {
            return resp;
        }
        AppError::new(
            501,
            "PLATFORM_UNSUPPORTED",
            "当前平台不支持 Linux 状态采集或 Claude 额度配置。",
        )
        .into_response()
    }
    pub use server_status as claude_quota;
    pub use server_status as update_claude_quota;
}

use std::collections::HashMap;

use axum::body::Bytes;
use axum::response::Response;
use serde_json::Value;

use crate::errors::AppError;
use crate::util::url_decode;

#[derive(Debug, Clone, Default)]
pub struct ClientMeta {
    pub remote_address: Option<String>,
}

pub fn parse_json_body(bytes: &Bytes) -> Result<Value, AppError> {
    if bytes.is_empty() {
        return Err(AppError::new(400, "INVALID_REQUEST", "Invalid JSON body."));
    }
    serde_json::from_slice::<Value>(bytes)
        .map_err(|_| AppError::new(400, "INVALID_REQUEST", "Invalid JSON body."))
}

// Browser-native downloads submit one URL-encoded JSON field, keeping paths
// and attachment credentials out of URLs and access logs.
fn parse_file_body(bytes: &Bytes) -> Result<Value, AppError> {
    if let Some(encoded) = bytes.strip_prefix(b"download=") {
        let invalid = || AppError::new(400, "INVALID_REQUEST", "Invalid download.");
        let payload = std::str::from_utf8(encoded)
            .ok()
            .and_then(url_decode)
            .ok_or_else(invalid)?;
        let parsed = parse_json_body(&Bytes::from(payload))?;
        if parsed["download"] != true || parsed["kind"] != "file" {
            return Err(invalid());
        }
        return Ok(parsed);
    }
    parse_json_body(bytes)
}

pub fn parse_json_object(bytes: &Bytes) -> Result<serde_json::Map<String, Value>, AppError> {
    match parse_json_body(bytes)? {
        Value::Object(map) => Ok(map),
        _ => Err(AppError::new(400, "INVALID_REQUEST", "Invalid JSON body.")),
    }
}

pub fn query_params(uri: &axum::http::Uri) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Some(query) = uri.query() else {
        return out;
    };
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        if let (Some(k), Some(v)) = (url_decode(key), url_decode(value)) {
            out.entry(k).or_insert(v);
        }
    }
    out
}

pub fn query_string(params: &HashMap<String, String>, key: &str) -> Option<String> {
    params
        .get(key)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

pub fn json_with_cookie(mut response: Response, cookie: Option<String>) -> Response {
    if let Some(cookie) = cookie {
        if let Ok(value) = cookie.parse() {
            response
                .headers_mut()
                .insert(axum::http::header::SET_COOKIE, value);
        }
    }
    response
}
