// SPDX-License-Identifier: MIT
//! `/api/jmux/status`: system metrics and quota windows.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::json;

use crate::auth::require_auth;
use crate::errors::AppError;
use crate::routes::parse_json_body;
use crate::state::AppState;
use crate::status::{disable_claude_quota, enable_claude_quota, read_claude_quota};
use crate::util::json_response;

pub async fn server_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    let value = state.metrics.read_all().await;
    if !value.is_object() {
        return AppError::new(500, "STATUS_UNAVAILABLE", "Server status is unavailable.")
            .into_response();
    }
    json_response(StatusCode::OK, &value)
}

pub async fn claude_quota(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    let quota = read_claude_quota();
    json_response(StatusCode::OK, &json!({ "claude": quota }))
}

pub async fn update_claude_quota(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    let parsed = match parse_json_body(&body) {
        Ok(v) => v,
        Err(err) => return err.into_response(),
    };
    let Some(enabled) = parsed.get("enabled").and_then(|v| v.as_bool()) else {
        return AppError::new(
            400,
            "INVALID_REQUEST",
            "Send { \"enabled\": true | false }.",
        )
        .into_response();
    };
    let outcome = if enabled {
        enable_claude_quota()
    } else {
        disable_claude_quota()
    };
    if let Err(err) = outcome {
        // Setting failures keep their own status (e.g. 422 for unreadable
        // Claude settings); only unexpected failures collapse to 500.
        return AppError::new(
            err.status,
            err.code.as_deref().unwrap_or("CLAUDE_QUOTA_FAILED"),
            err.message,
        )
        .into_response();
    }
    let quota = read_claude_quota();
    json_response(StatusCode::OK, &json!({ "claude": quota }))
}
