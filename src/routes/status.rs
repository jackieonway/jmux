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
    let session = match require_auth(&state, &headers) {
        Ok(session) => session,
        Err(resp) => return resp,
    };
    let mut value = state.metrics.read_all().await;
    if !value.is_object() {
        return AppError::new(500, "STATUS_UNAVAILABLE", "Server status is unavailable.")
            .into_response();
    }
    let host = state.clone();
    let Ok(capacity) = tokio::task::spawn_blocking(move || {
        super::status_metrics::terminals(crate::dedicated::occupied(&host, session.user.id))
    })
    .await
    else {
        return AppError::new(503, "STATUS_UNAVAILABLE", "无法读取终端状态").into_response();
    };
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    value["terminals"] = capacity;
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

#[tokio::test]
async fn linux_status_capacity_is_account_scoped() {
    use std::{env, fs, os::unix::net::UnixListener, process::Command};

    if env::var_os("JMUX_TEST_STATUS_CHILD").is_none() {
        let home = env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&home).unwrap();
        let result = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "routes::status::linux_status_capacity_is_account_scoped",
            ])
            .env_clear()
            .env("JMUX_TEST_STATUS_CHILD", "1")
            .env("HOME", &home)
            .env("JMUX_DATA_DIR", &home)
            .env("PATH", &home)
            .status()
            .unwrap();
        fs::remove_dir_all(home).unwrap();
        assert!(result.success());
        return;
    }
    let (state, dir) = crate::tests::test_state();
    let user = state.db.ensure_owner_user();
    let token = crate::auth::generate_token(&state, &user, None);
    let mut headers = HeaderMap::new();
    headers.insert("cookie", format!("jmux_auth={token}").parse().unwrap());
    let sample = || async {
        let response = server_status(State(state.clone()), headers.clone()).await;
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .unwrap();
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()
    };
    let first = sample().await;
    assert_eq!(
        first["terminals"],
        json!({"active":0,"limit":16,"codex":false,"claude":false})
    );
    assert!(first["system"]["network"].is_null());
    assert!(first["quotas"].is_object());
    let mut listeners = Vec::new();
    for i in 0..17 {
        let id = uuid::Uuid::new_v4();
        let sock = crate::config::data_dir()
            .join("pty")
            .join(format!("{id}.sock"));
        listeners.push(UnixListener::bind(sock).unwrap());
        let owner = if i == 0 { user.id + 1 } else { user.id };
        let meta = json!({"owner":owner,"archived":i==1,"codexThreadId":if i==2 {Some(id.to_string())} else {None}});
        state.db.set_config(&format!("pty:{id}"), &meta.to_string());
        if i == 2 || i == 16 {
            assert_eq!(sample().await["terminals"]["active"], i);
        }
    }
    drop(listeners);
    assert_eq!(sample().await["terminals"]["active"], 0);
    drop(state);
    fs::remove_dir_all(dir).unwrap();
}
