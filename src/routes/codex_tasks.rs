// SPDX-License-Identifier: MIT
//! `/api/jmux/codex-tasks/*`: shared Codex task API.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::Response;
use serde_json::{json, Value};

use crate::auth::require_auth;
use crate::errors::AppError;
use crate::routes::{parse_json_body, query_params, query_string};
use crate::state::AppState;
use crate::util::{self, json_response, no_content};

/// Cursor validation failures in the original answer with a bare `400` status
/// (`res.sendStatus(400)`), not the JSON error envelope.
fn bare_bad_request() -> Response {
    util::text_response(
        StatusCode::BAD_REQUEST,
        "text/plain; charset=utf-8",
        "Bad Request".into(),
    )
}

fn validate_cursor(cursor: Option<&str>) -> Result<Option<String>, AppError> {
    match cursor {
        None => Ok(None),
        Some(value) => {
            if value.is_empty() || value.len() > 4096 {
                Err(AppError::bare(400, "Bad Request"))
            } else {
                Ok(Some(value.to_string()))
            }
        }
    }
}

/// Mirrors the original `router.param('id')` guard: a path that is not a
/// Codex thread id never reaches the task handlers.
fn require_thread_id(id: &str) -> Result<(), AppError> {
    if uuid::Uuid::parse_str(id).is_err() {
        return Err(AppError::new(404, "TASK_NOT_FOUND", "Unknown task."));
    }
    Ok(())
}

fn read_response(state: &AppState, headers: &HeaderMap, value: &Value) -> Response {
    if let Err(resp) = require_auth(state, headers) {
        return resp;
    }
    json_response(StatusCode::OK, value)
}

pub async fn list_tasks(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(session) => session,
        Err(resp) => return resp,
    };
    let params = query_params(&uri);
    let Ok(cursor) = validate_cursor(query_string(&params, "cursor").as_deref()) else {
        return bare_bad_request();
    };
    match state.codex.list_for(&session, cursor.as_deref(), 50).await {
        Ok(value) => read_response(&state, &headers, &value),
        Err(err) => err.into_response(),
    }
}

pub async fn catalog(State(state): State<Arc<AppState>>, headers: HeaderMap, uri: Uri) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    let params = query_params(&uri);
    let cursor = match validate_cursor(query_string(&params, "cursor").as_deref()) {
        Ok(c) => c,
        Err(_) => return bare_bad_request(),
    };
    match state
        .codex
        .catalog(
            cursor.as_deref(),
            query_string(&params, "archived").as_deref() == Some("true"),
        )
        .await
    {
        Ok(value) => read_response(&state, &headers, &value),
        Err(err) => err.into_response(),
    }
}

pub async fn manage_archived(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    if let Err(err) = require_thread_id(&id) {
        return err.into_response();
    }
    let parsed = match parse_json_body(&body) {
        Ok(v) => v,
        Err(err) => return err.into_response(),
    };
    let delete = match parsed["action"].as_str() {
        Some("restore") => false,
        Some("delete") if !cfg!(windows) || parsed["confirmed"] == true => true,
        _ => return bare_bad_request(),
    };
    // Serialize archive-management mutations so a concurrent restore cannot race a delete.
    static MANAGE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = MANAGE.lock().await;
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    #[cfg(windows)]
    let result = {
        let session = match require_auth(&state, &headers) {
            Ok(s) => s,
            Err(resp) => return resp,
        };
        let verify = || {
            if !crate::capabilities::Capability::Task.enabled()
                || !crate::capabilities::can_read_tasks(&state, session.user.id)
                || require_auth(&state, &headers).is_err()
            {
                return Err(crate::codex::runtime::stale());
            }
            Ok(())
        };
        state
            .launches
            .run(
                &session.user.id.to_string(),
                &format!("archived:{id}"),
                &parsed,
                state
                    .codex
                    .manage_windows_archive(&id, delete, &parsed, verify),
            )
            .await
    };
    #[cfg(not(windows))]
    let result = state.codex.manage_archived(&id, delete).await;
    match result {
        Ok(_) => json_response(StatusCode::OK, &json!({"ok":true})),
        Err(err) => err.into_response(),
    }
}

pub async fn task_terminal(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let parsed = match parse_json_body(&body) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    // 在操作去重命中之前验证视图，避免释放后的旧页面重取终端标识。
    if let Err(err) = require_thread_id(&id) {
        return err.into_response();
    }
    let stale = crate::codex::runtime::stale;
    let Some(view) = parsed["attachment"].as_str() else {
        return stale().into_response();
    };
    let rt = match state.codex.registry.bound(&session, &id, view) {
        Ok(rt) => rt,
        Err(err) => return err.into_response(),
    };
    let result = state
        .launches
        .run(
            &session.user.id.to_string(),
            &format!("terminal:{id}"),
            &parsed,
            async {
                let detail = rt.current().await?;
                let cwd = detail["cwd"]
                    .as_str()
                    .filter(|path| std::path::Path::new(path).is_absolute())
                    .ok_or_else(stale)?;
                if detail["externalRunning"] == true
                    || detail["id"] != id
                    || parsed["expectedRoot"] != cwd
                    || require_auth(&state, &headers).is_err()
                    || !crate::capabilities::Capability::Terminal.enabled()
                {
                    return Err(stale());
                }
                rt.verify(&session, view)?;
                #[cfg(target_os = "linux")]
                {
                    let meta = crate::dedicated::launch(
                        &state,
                        session.user.id,
                        &format!("Codex · {}", &id[..8]),
                        "codex",
                        cwd,
                        (None, "default", "", ""),
                        Some(&id),
                    )
                    .await?;
                    Ok(json!({"id":meta["id"],"threadId":meta["codexThreadId"]}))
                }
                #[cfg(windows)]
                {
                    let state = state.clone();
                    let user = session.user.id;
                    let thread = id.clone();
                    let attachment = view.to_owned();
                    let directory = rt.pin_workspace(cwd)?;
                    tokio::task::spawn_blocking(move || {
                        state
                            .terminals
                            .resume_codex(&state.codex, user, &thread, directory, || {
                                if !crate::capabilities::Capability::Terminal.enabled()
                                    || !crate::capabilities::can_read_tasks(&state, user)
                                    || require_auth(&state, &headers).is_err()
                                {
                                    return Err(stale());
                                }
                                rt.verify(&session, &attachment)
                            })
                    })
                    .await
                    .map_err(|_| stale())?
                }
                #[cfg(not(any(windows, target_os = "linux")))]
                Err(stale())
            },
        )
        .await;
    match result {
        Ok(v) => json_response(StatusCode::OK, &v),
        Err(e) => e.into_response(),
    }
}

pub async fn task_detail(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    if let Err(err) = require_thread_id(&id) {
        return err.into_response();
    }
    let result = match headers.get("x-jmux-view") {
        Some(view) => {
            state
                .codex
                .snapshot_for(&session, &id, Some(view.to_str().unwrap_or_default()))
                .await
        }
        None => state.codex.view(&session, &id).await,
    };
    let snapshot = match result {
        Ok(snapshot) => snapshot,
        Err(err) => return err.into_response(),
    };
    let Some(view) = snapshot["attachment"].as_str() else {
        return crate::codex::runtime::stale().into_response();
    };
    let rt = match state.codex.registry.bound(&session, &id, view) {
        Ok(rt) => rt,
        Err(err) => return err.into_response(),
    };
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    rt.watch_completion(&state, session.user.id, snapshot["activeTurnId"].as_str());
    json_response(StatusCode::OK, &snapshot)
}

pub async fn task_history(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    uri: Uri,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    if let Err(err) = require_thread_id(&id) {
        return err.into_response();
    }
    let params = query_params(&uri);
    let cursor = match query_string(&params, "cursor") {
        Some(cursor) if !cursor.is_empty() && cursor.len() <= 4096 => cursor,
        _ => return bare_bad_request(),
    };
    let query_view = query_string(&params, "attachment");
    let attachment = match headers.get("x-jmux-view") {
        Some(value) => match value.to_str() {
            Ok(view) if query_view.as_deref().is_none_or(|v| v == view) => view,
            _ => return bare_bad_request(),
        },
        None => query_view.as_deref().unwrap_or_default(),
    };
    match state
        .codex
        .history(&session, &id, &cursor, attachment)
        .await
    {
        Ok(value) => read_response(&state, &headers, &value),
        Err(err) => err.into_response(),
    }
}

pub async fn task_agent(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    uri: Uri,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(session) => session,
        Err(resp) => return resp,
    };
    if let Err(err) = require_thread_id(&id) {
        return err.into_response();
    }
    let params = query_params(&uri);
    let Some(child) = params.get("child") else {
        return bare_bad_request();
    };
    let Some(view) = headers.get("x-jmux-view").and_then(|v| v.to_str().ok()) else {
        return bare_bad_request();
    };
    match state.codex.resolve_agent(&session, &id, view, child).await {
        Ok(page) => read_response(&state, &headers, &page),
        Err(err) => err.into_response(),
    }
}

pub async fn task_skills(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let view = headers
        .get("X-JMux-View")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let rt = match state.codex.registry.bound(&session, &id, view) {
        Ok(rt) => rt,
        Err(e) => return e.into_response(),
    };
    match rt
        .options("skills")
        .await
        .and_then(|v| rt.verify(&session, view).map(|_| v))
    {
        Ok(value) => read_response(&state, &headers, &value),
        Err(err) => err.into_response(),
    }
}

pub async fn task_models(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let view = headers
        .get("X-JMux-View")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let rt = match state.codex.registry.bound(&session, &id, view) {
        Ok(rt) => rt,
        Err(e) => return e.into_response(),
    };
    match rt
        .options("models")
        .await
        .and_then(|v| rt.verify(&session, view).map(|_| v))
    {
        Ok(value) => read_response(&state, &headers, &value),
        Err(err) => err.into_response(),
    }
}

pub async fn task_goal(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let view = headers
        .get("X-JMux-View")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let rt = match state.codex.registry.bound(&session, &id, view) {
        Ok(rt) => rt,
        Err(e) => return e.into_response(),
    };
    match rt
        .goal()
        .await
        .and_then(|v| rt.verify(&session, view).map(|_| v))
    {
        Ok(v) => read_response(&state, &headers, &v),
        Err(e) => e.into_response(),
    }
}

const MAX_TASK_MESSAGE_CHARS: usize = 12_000;

pub async fn task_item_image(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    uri: Uri,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let view = headers
        .get("X-JMux-View")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let params = query_params(&uri);
    let kind = query_string(&params, "kind").unwrap_or_default();
    let item = query_string(&params, "item").unwrap_or_default();
    let index_raw = query_string(&params, "index").unwrap_or_default();
    let index_valid = if kind == "markdown" {
        index_raw.len() <= 5
            && index_raw.chars().all(|c| c.is_ascii_digit())
            && index_raw
                .parse::<usize>()
                .map(|v| v < MAX_TASK_MESSAGE_CHARS)
                .unwrap_or(false)
    } else {
        index_raw.len() <= 3 && index_raw.chars().all(|c| c.is_ascii_digit())
    };
    let valid = matches!(
        kind.as_str(),
        "user" | "user-recorded" | "tool" | "recorded" | "markdown"
    ) && !item.is_empty()
        && item.len() <= 400
        && index_valid;
    if !valid || uuid::Uuid::parse_str(&id).is_err() {
        return AppError::new(400, "INVALID_TASK_IMAGE", "Invalid image reference.")
            .into_response();
    }
    if let (Ok(rt), Some((turn, key)), Ok(index)) = (
        state.codex.registry.bound(&session, &id, view),
        item.split_once('/'),
        index_raw.parse::<usize>(),
    ) {
        if let Some((media, bytes)) = rt.image(turn, key, &kind, index).await {
            if let Err(resp) = require_auth(&state, &headers) {
                return resp;
            }
            if rt.verify(&session, view).is_ok() {
                return super::phone::secure_image_response(media, bytes, "private, no-store");
            }
        }
    }
    AppError::new(404, "TASK_IMAGE_UNAVAILABLE", "Image not found.").into_response()
}

fn parse_body(body: &Bytes) -> Result<Value, AppError> {
    if body.is_empty() {
        return Ok(json!({}));
    }
    parse_json_body(body)
}

pub async fn task_changes(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(session) => session,
        Err(response) => return response,
    };
    if !crate::capabilities::can_read_tasks(&state, session.user.id) {
        return AppError::new(403, "CONTROL_DISABLED", "Task reading is disabled.").into_response();
    }
    let result = async {
        require_thread_id(&id)?;
        let body = parse_body(&body)?;
        state.codex.git_changes(&session, &id, &body).await
    }
    .await;
    if let Err(response) = require_auth(&state, &headers) {
        return response;
    }
    match result {
        Ok(value) => json_response(StatusCode::OK, &value),
        Err(error) => error.into_response(),
    }
}

pub async fn task_file(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let parsed = match super::parse_file_body(&body) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let result = state.codex.file_text(&session, &id, &parsed).await;
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    match result {
        Ok(v) => state.downloads.prepare(&session, &parsed, v),
        Err(e) => e.into_response(),
    }
}

pub async fn task_files(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let parsed = match parse_body(&body) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let result = state.codex.files(&session, &id, &parsed).await;
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    match result {
        Ok(value) => json_response(StatusCode::OK, &value),
        Err(e) => e.into_response(),
    }
}

pub async fn task_message(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let parsed = match parse_body(&body) {
        Ok(p) => p,
        Err(e) => return e.into_response(),
    };
    let Some(view) = parsed["attachment"].as_str() else {
        return bare_bad_request();
    };
    let rt = match state.codex.registry.bound(&session, &id, view) {
        Ok(t) => t,
        Err(e) => return e.into_response(),
    };
    let rev = rt.revision();
    let result = rt
        .writes
        .run(
            session.credential_id.as_deref().unwrap_or("legacy"),
            "messages",
            &parsed,
            async {
                rt.verify(&session, view)?;
                rt.check(rev)?;
                if !crate::capabilities::Capability::Task.enabled() {
                    return Err(crate::codex::runtime::stale());
                }
                rt.send_message(
                    &parsed,
                    crate::codex::actions::Permit {
                        state: state.clone(),
                        session: session.clone(),
                        view: view.into(),
                        revision: rev,
                        cap: crate::capabilities::Capability::Task,
                    },
                )
                .await
            },
        )
        .await;
    match result {
        Ok(_) => no_content(),
        Err(e) => e.into_response(),
    }
}

pub async fn task_command(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(e) => return e,
    };
    let parsed = match parse_body(&body) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let Some(view) = parsed["attachment"].as_str() else {
        return bare_bad_request();
    };
    let rt = match state.codex.registry.bound(&session, &id, view) {
        Ok(rt) => rt,
        Err(e) => return e.into_response(),
    };
    let permit = crate::codex::actions::Permit {
        state: state.clone(),
        session: session.clone(),
        view: view.into(),
        revision: rt.revision(),
        cap: crate::capabilities::Capability::Task,
    };
    let result = rt
        .writes
        .run(
            session.credential_id.as_deref().unwrap_or("legacy"),
            "command",
            &parsed,
            rt.command(&parsed, permit),
        )
        .await;
    match result {
        Ok(value) => json_response(StatusCode::OK, &value),
        Err(e) => e.into_response(),
    }
}

pub async fn task_interrupt(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    control(state, headers, id, None, body).await
}
pub async fn task_prompt(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((id, prompt)): Path<(String, String)>,
    body: Bytes,
) -> Response {
    control(state, headers, id, Some(prompt), body).await
}
async fn control(
    state: Arc<AppState>,
    headers: HeaderMap,
    id: String,
    prompt: Option<String>,
    body: Bytes,
) -> Response {
    use crate::{capabilities::Capability, codex::actions::Permit};
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(e) => return e,
    };
    let parsed = match parse_body(&body) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let Some(view) = parsed["attachment"].as_str() else {
        return bare_bad_request();
    };
    let rt = match state.codex.registry.bound(&session, &id, view) {
        Ok(rt) => rt,
        Err(e) => return e.into_response(),
    };
    let cap = if prompt.is_some() {
        Capability::Approval
    } else {
        Capability::Task
    };
    let permit = Permit {
        state: state.clone(),
        session: session.clone(),
        view: view.into(),
        revision: rt.revision(),
        cap,
    };
    let kind = format!("control:{prompt:?}");
    let result = rt
        .writes
        .run(
            session.credential_id.as_deref().unwrap_or("legacy"),
            &kind,
            &parsed,
            async {
                match prompt {
                    Some(key) => rt.answer_for(&key, &parsed, permit).await,
                    None => rt.interrupt(&parsed, permit).await,
                }
            },
        )
        .await;
    match result {
        Ok(_) => no_content(),
        Err(e) => e.into_response(),
    }
}

/// Release this page only. The task and other devices remain attached.
pub async fn release_view(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let Ok(value) = serde_json::from_slice::<Value>(&body) else {
        return bare_bad_request();
    };
    let Some(view) = value["attachment"].as_str() else {
        return bare_bad_request();
    };
    match state.codex.registry.bound(&session, &id, view) {
        Ok(rt) => {
            rt.release(view);
            no_content()
        }
        Err(e) => e.into_response(),
    }
}
