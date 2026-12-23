// SPDX-License-Identifier: MIT
//! `/api/providers/*`: external CLI spawn and home-directory suggestions.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::Response;
use base64::Engine;
use serde_json::json;

use crate::auth::require_auth;

use crate::errors::AppError;
use crate::routes::{parse_json_body, query_params, query_string};
use crate::state::AppState;
use crate::tmux::home_dir_suggestions;
use crate::util::json_response;

const MAX_SPAWN_PROMPT_LENGTH: usize = 16_000;

fn valid_spawn_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 64 || name.eq_ignore_ascii_case("company") {
        return false;
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphanumeric() {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn expand_cwd(input: &str, home: &Path) -> Option<PathBuf> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed == "~" {
        return Some(home.to_path_buf());
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        return Some(home.join(rest));
    }
    let path = PathBuf::from(trimmed);
    if path.is_absolute() {
        Some(path)
    } else {
        None
    }
}

fn ensure_home_cwd(path: &Path, home: &Path) -> Option<String> {
    let home_real = fs::canonicalize(home).ok()?;
    let Ok(relative) = path.strip_prefix(home) else {
        return None;
    };
    let mut cursor = home.to_path_buf();
    for component in relative.components() {
        let name = component.as_os_str();
        if name.is_empty() {
            continue;
        }
        cursor.push(name);
        let meta = fs::symlink_metadata(&cursor).ok()?;
        if meta.file_type().is_symlink() {
            return None;
        }
    }
    if !cursor.is_dir() {
        return None;
    }
    let real = fs::canonicalize(&cursor).ok()?;
    if !real.starts_with(&home_real) || !real.is_dir() {
        return None;
    }
    Some(real.to_string_lossy().to_string())
}

pub async fn list(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    #[cfg(target_os = "linux")]
    let sessions = crate::dedicated::list(&state, session.user.id);
    #[cfg(not(target_os = "linux"))]
    let sessions = Vec::<serde_json::Value>::new();
    json_response(StatusCode::OK, &json!({"sessions":sessions}))
}

pub async fn dedicated_history(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    uri: Uri,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let params = query_params(&uri);
    let before = query_string(&params, "before");
    #[cfg(target_os = "linux")]
    match crate::dedicated::claude_history(&state, session.user.id, &id, before.as_deref()) {
        Ok(value) => json_response(StatusCode::OK, &value),
        Err(e) => e.into_response(),
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (id, before);
        AppError::bare(503, "Unsupported platform").into_response()
    }
}

pub async fn dedicated_image(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath((id, kind, message, index)): AxumPath<(String, String, String, String)>,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    if !matches!(kind.as_str(), "tool-images" | "message-images")
        || message.is_empty()
        || message.len() > 200
        || !message
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
        || index.is_empty()
        || index.len() > 3
        || !index.bytes().all(|b| b.is_ascii_digit())
    {
        return AppError::bare(400, "Invalid image").into_response();
    }
    #[cfg(target_os = "linux")]
    match crate::dedicated::claude_image(
        &state,
        session.user.id,
        &id,
        &message,
        index.parse().unwrap_or(usize::MAX),
        kind == "tool-images",
    ) {
        Ok((media, bytes)) => {
            super::phone::secure_image_response(&media, bytes, "private, max-age=86400")
        }
        Err(e) => e.into_response(),
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (id, kind, message, index);
        AppError::bare(503, "Unsupported platform").into_response()
    }
}

pub async fn dedicated_attachments(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    body: Bytes,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    if !crate::capabilities::Capability::Terminal.enabled()
        || !crate::capabilities::Capability::Upload.enabled()
    {
        return AppError::bare(403, "Uploads disabled").into_response();
    }
    #[cfg(target_os = "linux")]
    if let Err(e) = crate::dedicated::claude_history(&state, session.user.id, &id, None) {
        return e.into_response();
    }
    #[cfg(not(target_os = "linux"))]
    return AppError::bare(503, "Unsupported platform").into_response();
    let parsed = match parse_json_body(&body) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let raw_images = parsed.get("images").cloned().unwrap_or(json!([]));
    let raw_files = parsed.get("attachments").cloned().unwrap_or(json!([]));
    static LIMIT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let Ok(slot) = LIMIT.try_acquire() else {
        return AppError::bare(503, "Busy").into_response();
    };
    let result = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, AppError> {
        let _slot = slot;
        let images = crate::transcript::validate_incoming_images(Some(&raw_images))?;
        if images.iter().any(|i| !crate::uploads::decodable(&i.bytes)) {
            return Err(AppError::bare(400, "Invalid image"));
        }
        let values = raw_files
            .as_array()
            .filter(|v| v.len() + images.len() <= 4)
            .ok_or_else(|| AppError::bare(400, "Invalid attachments"))?;
        let mut attachments = Vec::new();
        for value in values {
            let name = value["name"]
                .as_str()
                .filter(|n| {
                    !n.is_empty()
                        && n.len() <= 255
                        && !n.chars().any(|c| c.is_control() || c == '/' || c == '\\')
                })
                .ok_or_else(|| AppError::bare(400, "Invalid name"))?;
            let data = value["data"]
                .as_str()
                .filter(|s| s.len() <= 14_000_000)
                .ok_or_else(|| AppError::bare(400, "Invalid attachment"))?;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(data)
                .map_err(|_| AppError::bare(400, "Invalid attachment"))?;
            if bytes.is_empty() || bytes.len() > 10 * 1024 * 1024 {
                return Err(AppError::bare(400, "Invalid attachment"));
            }
            attachments.push((name.to_owned(), bytes));
        }
        let bucket = crate::uploads::bucket(&id);
        let mut staged = crate::uploads::Staged::create(&bucket, &images)?;
        let image_paths = staged
            .0
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect::<Vec<_>>();
        let files = staged
            .add_files(&bucket, &attachments)?
            .into_iter()
            .map(|(name, path)| json!({"name":name,"path":path.to_string_lossy()}))
            .collect::<Vec<_>>();
        staged.dispatched();
        Ok(json!({"images":image_paths,"attachments":files}))
    })
    .await;
    match result {
        Ok(Ok(value)) => json_response(StatusCode::OK, &value),
        Ok(Err(e)) => e.into_response(),
        Err(_) => AppError::bare(503, "Upload failed").into_response(),
    }
}

pub async fn dedicated_skills(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    #[cfg(target_os = "linux")]
    {
        let detail = match crate::dedicated::claude_history(&state, session.user.id, &id, None) {
            Ok(v) => v,
            Err(e) => return e.into_response(),
        };
        let skills = crate::transcript::discover_session_skills(detail["session"]["cwd"].as_str());
        json_response(StatusCode::OK, &json!({"skills":skills}))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = id;
        AppError::bare(503, "Unsupported platform").into_response()
    }
}

pub async fn dedicated_files(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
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
    #[cfg(target_os = "linux")]
    {
        let detail = match crate::dedicated::claude_history(&state, session.user.id, &id, None) {
            Ok(v) => v,
            Err(e) => return e.into_response(),
        };
        let Some(cwd) = detail["session"]["cwd"].as_str() else {
            return AppError::bare(409, "Workspace unavailable").into_response();
        };
        if parsed["expectedRoot"] != cwd {
            return AppError::bare(409, "Workspace changed").into_response();
        }
        let Some(path) = parsed["path"].as_str().and_then(|p| p.strip_prefix('/')) else {
            return AppError::bare(400, "Invalid path").into_response();
        };
        let result = if parsed["kind"] == "file" {
            crate::workspace::read_text("/", "/", path).map(|content| json!({"content":content}))
        } else {
            crate::transcript::list_workspace_files(
                Some("/"),
                Some("/"),
                Some(path),
                parsed["page"].as_i64(),
            )
        };
        match result {
            Ok(v) => json_response(StatusCode::OK, &v),
            Err(e) => e.into_response(),
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (id, parsed);
        AppError::bare(503, "Unsupported platform").into_response()
    }
}

pub async fn models(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    match state
        .codex
        .rpc("model/list", json!({"includeHidden":false,"limit":100}))
        .await
    {
        Ok(result) => {
            let models: Vec<_> = result["data"].as_array().into_iter().flatten()
                .filter(|m| m["hidden"] != true && m["model"].is_string())
                .map(|m| json!({"model":m["model"],"default":m["isDefault"],"defaultEffort":m["defaultReasoningEffort"],"efforts":m["supportedReasoningEfforts"].as_array().into_iter().flatten().filter_map(|e|e["reasoningEffort"].as_str()).collect::<Vec<_>>() }))
                .collect();
            json_response(StatusCode::OK, &json!({"models":models}))
        }
        Err(e) => e.into_response(),
    }
}

pub async fn spawn_external(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let parsed = match parse_json_body(&body) {
        Ok(v) => v,
        Err(err) => return err.into_response(),
    };
    let body_obj = parsed.as_object().cloned().unwrap_or_default();
    let name = match body_obj.get("name").and_then(|v| v.as_str()) {
        Some(n) if valid_spawn_name(n) => n.to_string(),
        _ => {
            return AppError::new(
                400,
                "INVALID_SPAWN_NAME",
                "A valid session name is required (alphanumeric, not \"company\").",
            )
            .into_response();
        }
    };
    let supported = ["claude", "codex"];
    if let Some(cli_value) = body_obj.get("cli") {
        if cli_value.is_null() {
            // Treated like an omitted value below.
        } else if !cli_value
            .as_str()
            .map(|c| supported.contains(&c))
            .unwrap_or(false)
        {
            return AppError::new(400, "INVALID_CLI", "cli must be one of: claude, codex.")
                .into_response();
        }
    }
    let cli = body_obj
        .get("cli")
        .and_then(|v| v.as_str())
        .unwrap_or("codex")
        .to_string();
    match body_obj.get("fullAccess") {
        None | Some(serde_json::Value::Null) => {}
        Some(serde_json::Value::Bool(_)) => {}
        Some(_) => {
            return AppError::new(400, "INVALID_FULL_ACCESS", "fullAccess must be a boolean.")
                .into_response();
        }
    }
    let full_access = body_obj
        .get("fullAccess")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let permission = body_obj
        .get("permission")
        .map_or(Some("default"), |v| v.as_str());
    let model = body_obj.get("model").map_or(Some(""), |v| v.as_str());
    let (Some(permission @ ("default" | "restricted" | "full")), Some(model)) = (permission, model)
    else {
        return AppError::bare(400, "Invalid startup options").into_response();
    };
    if model.len() > 100
        || model.starts_with('-')
        || !model
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_:.".contains(c))
    {
        return AppError::bare(400, "Invalid model").into_response();
    }
    if full_access != (permission == "full") {
        return AppError::bare(400, "Invalid permission").into_response();
    }
    let effort = body_obj.get("effort").map_or(Some(""), |v| v.as_str());
    let Some(effort @ ("" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max")) = effort
    else {
        return AppError::bare(400, "Invalid effort").into_response();
    };
    if cli == "codex" && effort == "max" || cli == "claude" && effort == "minimal" {
        return AppError::bare(400, "Invalid effort").into_response();
    }
    let mut prompt: Option<String> = None;
    if let Some(raw) = body_obj.get("prompt") {
        if !raw.is_null() {
            let Some(text) = raw.as_str() else {
                return AppError::new(
                    400,
                    "INVALID_PROMPT",
                    "Initial prompt must be a plain string without null bytes.",
                )
                .into_response();
            };
            if text.contains('\0') {
                return AppError::new(
                    400,
                    "INVALID_PROMPT",
                    "Initial prompt must be a plain string without null bytes.",
                )
                .into_response();
            }
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                if trimmed.chars().count() > MAX_SPAWN_PROMPT_LENGTH {
                    return AppError::new(
                        400,
                        "INVALID_PROMPT",
                        format!(
                            "Initial prompt must not exceed {MAX_SPAWN_PROMPT_LENGTH} characters."
                        ),
                    )
                    .into_response();
                }
                prompt = Some(trimmed.to_string());
            }
        }
    }
    let cwd_input = body_obj
        .get("cwd")
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .unwrap_or("");
    if cwd_input.is_empty() {
        return AppError::new(400, "EMPTY_CWD", "cwd is required.").into_response();
    }
    let home = crate::config::workspace_home();
    let Some(expanded) = expand_cwd(cwd_input, &home) else {
        return AppError::new(
            400,
            "INVALID_CWD",
            "cwd must be an existing directory under HOME (without symlinks).",
        )
        .into_response();
    };
    let Some(cwd) = ensure_home_cwd(&expanded, &home) else {
        return AppError::new(
            400,
            "INVALID_CWD",
            "cwd must be an existing directory under HOME (without symlinks).",
        )
        .into_response();
    };
    let result = state
        .launches
        .run(&session.user.id.to_string(), "create", &parsed, async {
            if require_auth(&state, &headers).is_err()
                || !crate::capabilities::Capability::Terminal.enabled()
            {
                return Err(AppError::bare(403, "Disabled"));
            }
            if cli == "codex" && prompt.is_some() {
                return state
                    .codex
                    .registry
                    .start_task(
                        &state,
                        &session,
                        crate::codex::runtime::StartTask {
                            cwd: &cwd,
                            prompt: prompt.as_deref().unwrap_or_default(),
                            name: &name,
                            permission,
                            model,
                            effort,
                        },
                    )
                    .await;
            }
            #[cfg(target_os = "linux")]
            return crate::dedicated::launch(
                &state,
                session.user.id,
                &name,
                &cli,
                &cwd,
                (prompt.as_deref(), permission, model, effort),
            )
            .await;
            #[cfg(not(target_os = "linux"))]
            Err(AppError::bare(503, "Unsupported platform"))
        })
        .await;
    match result {
        Ok(data) => json_response(StatusCode::CREATED, &json!({"data":data})),
        Err(e) => e.into_response(),
    }
}

pub async fn dir_suggestions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    let params = query_params(&uri);
    let prefix = query_string(&params, "prefix").unwrap_or_default();
    let (home, suggestions) = home_dir_suggestions(&prefix);
    json_response(
        StatusCode::OK,
        &json!({
            "success": true,
            "data": {
                "home": home,
                "suggestions": suggestions,
                "fullAccessEnabled": true
            }
        }),
    )
}
