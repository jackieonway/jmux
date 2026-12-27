// SPDX-License-Identifier: MIT
//! `/api/providers/*`: external CLI spawn and working-directory suggestions.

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

use crate::util::json_response;

pub(crate) const TERMINAL_LIMIT: usize = 16;
const MAX_SPAWN_PROMPT_LENGTH: usize = 16_000;

fn valid_spawn_name(name: &str) -> bool {
    if name.is_empty() || name.chars().count() > 64 || name.eq_ignore_ascii_case("company") {
        return false;
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_alphanumeric() {
        return false;
    }
    chars.all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ' ' | '.'))
}

#[test]
fn unicode_project_names() {
    assert!(valid_spawn_name("项目 甲-测试_v1.0"));
    assert!(valid_spawn_name(&"甲".repeat(64)));
    for name in ["", "../目录", "a/b", "测试\n", "Company", &"甲".repeat(65)] {
        assert!(!valid_spawn_name(name));
    }
}

fn expand_cwd(input: &str, home: &Path) -> Option<PathBuf> {
    if input.is_empty() || input.len() > 4096 || input.chars().any(char::is_control) {
        return None;
    }
    if input == "~" {
        return Some(home.to_path_buf());
    }
    if let Some(rest) = input.strip_prefix("~/") {
        return Some(home.join(rest.trim_start_matches('/')));
    }
    let path = Path::new(input);
    path.is_absolute().then(|| path.to_path_buf())
}

fn validate_cwd(input: &str, home: &Path) -> Option<String> {
    let path: PathBuf = expand_cwd(input, home)?.components().collect();
    crate::workspace::open(&path, true).ok()?;
    Some(path.to_str()?.to_owned())
}

pub async fn list(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    #[cfg(target_os = "linux")]
    let mut sessions = crate::dedicated::list(&state, session.user.id);
    #[cfg(windows)]
    let mut sessions = {
        let terminals = state.terminals.clone();
        let user = session.user.id;
        if crate::capabilities::Capability::Terminal.enabled() {
            let Ok(rows) =
                tokio::task::spawn_blocking(move || terminals.transcript_rows(user)).await
            else {
                return AppError::bare(503, "Terminal list unavailable").into_response();
            };
            if require_auth(&state, &headers).is_err() {
                return AppError::bare(401, "Unauthorized").into_response();
            }
            rows
        } else {
            terminals.list(user)
        }
    };
    #[cfg(not(any(windows, target_os = "linux")))]
    let mut sessions = Vec::<serde_json::Value>::new();

    let active = sessions.len();
    // 绑定终端计入容量，只允许从所属任务页打开。
    #[cfg(windows)]
    sessions.retain(|v| v["codexThreadId"].is_null());
    if let Err(e) = super::phone::mark_archived(&state, session.user.id, "dedicated", &mut sessions)
    {
        return e.into_response();
    }
    json_response(
        StatusCode::OK,
        &json!({"sessions":sessions,"active":active,"limit":TERMINAL_LIMIT}),
    )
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
    #[cfg(windows)]
    {
        let terminals = state.terminals.clone();
        let user = session.user.id;
        let detail =
            tokio::task::spawn_blocking(move || terminals.history(user, &id, before.as_deref()))
                .await;
        if let Err(r) = require_auth(&state, &headers) {
            return r;
        }
        match detail {
            Ok(Some(data)) => json_response(StatusCode::OK, &data),
            _ => AppError::new(
                404,
                "TRANSCRIPT_UNAVAILABLE",
                "未找到可核验的 Claude 转录，请使用原终端。",
            )
            .into_response(),
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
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
    #[cfg(windows)]
    {
        let terminals = state.terminals.clone();
        let result = tokio::task::spawn_blocking(move || {
            terminals.message_image(
                session.user.id,
                &id,
                &message,
                index.parse().ok()?,
                kind == "tool-images",
            )
        })
        .await;
        if let Err(r) = require_auth(&state, &headers) {
            return r;
        }
        match result {
            Ok(Some((media, bytes))) => {
                super::phone::secure_image_response(&media, bytes, "private, no-store")
            }
            _ => AppError::bare(404, "Image unavailable").into_response(),
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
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
    #[cfg(windows)]
    let Some(_pin) = state.terminals.claude_workspace(session.user.id, &id) else {
        return AppError::bare(409, "Session unavailable").into_response();
    };
    #[cfg(not(any(windows, target_os = "linux")))]
    return AppError::bare(503, "Unsupported platform").into_response();
    let parsed = match parse_json_body(&body) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    #[cfg(windows)]
    if parsed.get("stageId").is_some() {
        return match state.transfers.finish(&session, &id, &parsed) {
            Ok(v) => json_response(StatusCode::OK, &v),
            Err(e) => e.into_response(),
        };
    }
    #[cfg(windows)]
    let scope = format!(
        "attachments/{}/{}/{}",
        session.user.id,
        session.version,
        session.credential_id.as_deref().unwrap_or_default()
    );
    let work = async {
        let terminal = id.clone();
        let raw_images = parsed.get("images").cloned().unwrap_or(json!([]));
        let raw_files = parsed.get("attachments").cloned().unwrap_or(json!([]));
        static LIMIT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
        let Ok(slot) = LIMIT.try_acquire() else {
            return Err(AppError::bare(503, "Busy"));
        };
        let result = tokio::task::spawn_blocking(move || -> Result<_, AppError> {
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
            let bucket = crate::uploads::bucket(&terminal);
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
            Ok((staged, json!({"images":image_paths,"attachments":files})))
        })
        .await
        .map_err(|_| AppError::bare(503, "Upload unavailable"))??;
        let (staged, manifest) = result;
        if require_auth(&state, &headers).is_err() {
            return Err(AppError::bare(401, "Session revoked"));
        }
        #[cfg(windows)]
        {
            if !state.terminals.chat_bound(session.user.id, &id) {
                return Err(AppError::bare(409, "Session unavailable"));
            }
            state.transfers.stage(&session, &id, staged, manifest)
        }
        #[cfg(not(windows))]
        {
            let mut staged = staged;
            staged.dispatched();
            Ok(manifest)
        }
    };
    #[cfg(windows)]
    let result = state.launches.run(&scope, &id, &parsed, work).await;
    #[cfg(not(windows))]
    let result = work.await;
    match result {
        Ok(value) => json_response(StatusCode::OK, &value),
        Err(e) => e.into_response(),
    }
}

pub async fn dedicated_goal(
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
    match crate::dedicated::mark_goal(&state, session.user.id, &id, &parsed) {
        Ok(v) => json_response(StatusCode::OK, &v),
        Err(e) => e.into_response(),
    }
    #[cfg(windows)]
    {
        let terminals = state.terminals.clone();
        let user = session.user.id;
        let result =
            tokio::task::spawn_blocking(move || terminals.mark_goal(user, &id, &parsed)).await;
        match result {
            Ok(Some(())) => json_response(StatusCode::OK, &json!({"ok":true})),
            _ => AppError::bare(409, "Goal changed").into_response(),
        }
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (session, id, parsed);
        AppError::bare(503, "Unsupported platform").into_response()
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
    #[cfg(windows)]
    {
        let terminals = state.terminals.clone();
        let user = session.user.id;
        let result = tokio::task::spawn_blocking(move || terminals.skills(user, &id)).await;
        if let Err(r) = require_auth(&state, &headers) {
            return r;
        }
        match result {
            Ok(Some(skills)) => json_response(StatusCode::OK, &json!({"skills":skills})),
            _ => AppError::bare(404, "Session unavailable").into_response(),
        }
    }
    #[cfg(not(any(target_os = "linux", windows)))]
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
    let parsed = match super::parse_file_body(&body) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    #[cfg(target_os = "linux")]
    {
        let detail = match crate::dedicated::claude_entry(&state, session.user.id, &id) {
            Ok(v) => v,
            Err(e) => return e.into_response(),
        };
        let Some(cwd) = detail["cwd"].as_str() else {
            return AppError::bare(409, "Workspace unavailable").into_response();
        };
        if parsed["expectedRoot"] != cwd {
            return AppError::bare(409, "Workspace changed").into_response();
        }
        let Some(path) = parsed["path"].as_str().and_then(|p| p.strip_prefix('/')) else {
            return AppError::bare(400, "Invalid path").into_response();
        };
        let result = if parsed["kind"] == "file" {
            let response = crate::workspace::file_response(cwd, path, parsed["download"] == true)
                .unwrap_or_else(|e| e.into_response());
            return state.downloads.prepare(&session, &parsed, response);
        } else if let Some(query) = parsed["query"].as_str().filter(|q| !q.is_empty()) {
            crate::transcript::search_files(path, query).await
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
    #[cfg(windows)]
    {
        let stale = || AppError::bare(409, "Workspace unavailable").into_response();
        let Some(dir) = state.terminals.claude_workspace(session.user.id, &id) else {
            return stale();
        };
        let Some(cwd) = dir
            .path
            .to_str()
            .filter(|cwd| parsed["expectedRoot"] == *cwd)
        else {
            return stale();
        };
        let Some(path) = parsed["path"].as_str() else {
            return stale();
        };
        let response = if parsed["kind"] == "file" {
            crate::workspace::file_response(cwd, path, parsed["download"] == true)
        } else {
            crate::workspace::windows::listing(cwd, path, &parsed)
                .await
                .map(|v| json_response(StatusCode::OK, &v))
        };
        if let Err(r) = require_auth(&state, &headers) {
            return r;
        }
        if !state.terminals.chat_bound(session.user.id, &id) {
            return stale();
        }
        match response {
            Ok(v) => state.downloads.prepare(&session, &parsed, v),
            Err(e) => e.into_response(),
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (id, parsed);
        AppError::bare(503, "Unsupported platform").into_response()
    }
}

pub async fn models(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    let result = state.codex.models().await;
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    match result {
        Ok(models) => json_response(StatusCode::OK, &json!({"models":models})),
        Err(e) => e.into_response(),
    }
}

fn wants_task(
    kind: Option<&serde_json::Value>,
    cli: &str,
    prompt: bool,
    infer_legacy: bool,
) -> Result<bool, AppError> {
    match kind {
        None => Ok(infer_legacy && cli == "codex" && prompt),
        Some(v) if v == "terminal" => Ok(false),
        Some(v) if v == "codex" && cli == "codex" => Ok(true),
        _ => Err(AppError::new(
            400,
            "INVALID_KIND",
            "当前平台或 CLI 不支持此类型。",
        )),
    }
}

#[test]
fn dispatch_matrix() {
    let terminal = json!("terminal");
    let task = json!("codex");
    for infer_legacy in [false, true] {
        for cli in ["codex", "claude"] {
            for prompt in [false, true] {
                assert!(!wants_task(Some(&terminal), cli, prompt, infer_legacy).unwrap());
                assert_eq!(
                    wants_task(None, cli, prompt, infer_legacy).unwrap(),
                    infer_legacy && cli == "codex" && prompt
                );
                assert_eq!(
                    wants_task(Some(&task), cli, prompt, infer_legacy).ok(),
                    (cli == "codex").then_some(true)
                );
                for invalid in [json!("unknown"), json!(null), json!(false)] {
                    assert!(wants_task(Some(&invalid), cli, prompt, infer_legacy).is_err());
                }
            }
        }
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
        Some(n) if valid_spawn_name(n.trim()) => n.trim().to_string(),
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
    if !model.is_empty() && !crate::tmux::is_claude_model_value(model) {
        return AppError::bare(400, "Invalid model").into_response();
    }
    if full_access != (permission == "full") {
        return AppError::bare(400, "Invalid permission").into_response();
    }
    let effort = body_obj.get("effort").map_or(Some(""), |v| v.as_str());
    let Some(effort @ ("" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "ultra")) =
        effort
    else {
        return AppError::bare(400, "Invalid effort").into_response();
    };
    if cli == "codex" && effort == "max" || cli == "claude" && effort == "minimal" {
        return AppError::bare(400, "Invalid effort").into_response();
    }
    let explicit_task = parsed["kind"] == "codex" && cli == "codex";
    #[cfg(windows)]
    if explicit_task
        && (!crate::capabilities::can_read_tasks(&state, session.user.id)
            || !crate::capabilities::Capability::Task.enabled())
    {
        return AppError::new(403, "CONTROL_DISABLED", "未获准创建任务。").into_response();
    }
    if effort == "ultra" && !explicit_task {
        let supported = if cli == "codex" {
            state
                .codex
                .models()
                .await
                .unwrap_or_default()
                .iter()
                .any(|m| {
                    (m["model"] == model || (model.is_empty() && m["default"] == true))
                        && m["efforts"]
                            .as_array()
                            .is_some_and(|a| a.contains(&json!("ultra")))
                })
        } else {
            super::phone::claude_catalog(&state)
                .await
                .unwrap_or_default()["models"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|m| {
                    (m["value"] == model || (model.is_empty() && m["value"] == "default"))
                        && m["efforts"]
                            .as_array()
                            .is_some_and(|a| a.contains(&json!("ultra")))
                })
        };
        if !supported {
            return AppError::bare(400, "Unsupported Ultra effort").into_response();
        }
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
    let task = match wants_task(
        parsed.get("kind"),
        &cli,
        prompt.is_some(),
        cfg!(target_os = "linux"),
    ) {
        Ok(t) => t,
        Err(e) => return e.into_response(),
    };
    if task
        && (!crate::capabilities::Capability::Task.enabled()
            || !crate::capabilities::can_read_tasks(&state, session.user.id))
    {
        return AppError::new(403, "CONTROL_DISABLED", "未启用任务写入。").into_response();
    }
    if task && prompt.as_deref() == Some("/goal") {
        return AppError::bare(400, "Goal requires an objective").into_response();
    }
    let cwd_input = body_obj.get("cwd").and_then(|v| v.as_str()).unwrap_or("");
    if cwd_input.trim().is_empty() {
        return AppError::new(400, "EMPTY_CWD", "cwd is required.").into_response();
    }
    #[cfg(windows)]
    let Some(roots) = crate::workspace::windows::workspaces() else {
        return AppError::new(403, "WORKSPACE_REQUIRED", "请配置本地工作区").into_response();
    };
    #[cfg(windows)]
    let home = {
        let id = match body_obj.get("rootId") {
            None => None,
            Some(serde_json::Value::String(id)) => Some(id.as_str()),
            _ => return AppError::bare(400, "Invalid workspace").into_response(),
        };
        if roots.mode() == "account"
            && !crate::capabilities::can_read_tasks(&state, session.user.id)
        {
            return AppError::bare(403, "Disabled").into_response();
        }
        let Some(root) = roots.launch_root(id) else {
            return AppError::new(409, "WORKSPACE_CHANGED", "工作区已改变，请重新选择。")
                .into_response();
        };
        root
    };
    #[cfg(windows)]
    let cwd = cwd_input.to_owned();
    #[cfg(not(windows))]
    let home = crate::config::workspace_home();
    #[cfg(not(windows))]
    let Some(cwd) = validate_cwd(cwd_input, &home) else {
        return AppError::new(
            400,
            "INVALID_CWD",
            "cwd must be an accessible directory (without symlinks).",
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
            if task {
                #[cfg(windows)]
                let _pin = crate::workspace::windows::recheck(
                    &home.path,
                    &cwd,
                    parsed["directoryId"].as_str().unwrap_or_default(),
                )
                .ok_or_else(|| AppError::new(409, "WORKSPACE_CHANGED", "请重新选择工作目录。"))?;
                if body_obj.get("skillIds").is_some_and(|v| !v.is_array()) {
                    return Err(AppError::bare(400, "Invalid skills"));
                }
                let skill_ids = parsed
                    .get("skillIds")
                    .and_then(|s| s.as_array())
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                if skill_ids.len() > 8 || skill_ids.iter().any(|v| !v.is_string()) {
                    return Err(AppError::bare(400, "Invalid skills"));
                }
                if !model.is_empty() || !effort.is_empty() {
                    let options = state.codex.models().await?;
                    if !options.iter().any(|m| {
                        (m["model"] == model || (model.is_empty() && m["default"] == true))
                            && (effort.is_empty()
                                || m["efforts"]
                                    .as_array()
                                    .is_some_and(|levels| levels.iter().any(|v| v == effort)))
                    }) {
                        return Err(AppError::new(
                            409,
                            "MODEL_UNAVAILABLE",
                            "所选模型或强度已不可用，请重新选择。",
                        ));
                    }
                }
                return state
                    .codex
                    .registry
                    .start_task(
                        &state,
                        &session,
                        crate::codex::runtime::StartTask {
                            #[cfg(windows)]
                            project: &_pin,
                            cwd: &cwd,
                            prompt: prompt.as_deref().unwrap_or_default(),
                            skill_ids,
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
                None,
            )
            .await;
            #[cfg(windows)]
            {
                let spec = crate::windows_sessions::Launch {
                    user: session.user.id,
                    name: name.clone(),
                    cli: cli.clone(),
                    root: home.path.clone(),
                    cwd,
                    directory_id: parsed["directoryId"].as_str().unwrap_or_default().into(),
                    prompt: prompt.unwrap_or_default(),
                    permission: permission.into(),
                    model: model.into(),
                    effort: effort.into(),
                };
                let state = state.clone();
                tokio::task::spawn_blocking(move || {
                    if require_auth(&state, &headers).is_err()
                        || !crate::capabilities::Capability::Terminal.enabled()
                    {
                        return Err(AppError::bare(403, "Disabled"));
                    }
                    state.terminals.launch(spec)
                })
                .await
                .map_err(|_| AppError::bare(503, "终端创建失败"))?
            }
            #[cfg(not(any(windows, target_os = "linux")))]
            Err(AppError::bare(503, "Unsupported platform"))
        })
        .await;
    match result {
        Ok(mut data) => {
            if !task {
                data["kind"] = json!("terminal");
            }
            json_response(StatusCode::CREATED, &json!({"data":data}))
        }
        Err(e) => e.into_response(),
    }
}

/// New sessions have no view token yet. Reopen the selected workspace for
/// each read and return only the same file names and skill metadata as chat.
pub async fn initial_suggestions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(kind): AxumPath<String>,
    body: Bytes,
) -> Response {
    let _session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let result: Result<serde_json::Value, AppError> = async {
        let data = parse_json_body(&body)?;
        let invalid = || AppError::bare(400, "Invalid suggestion request");
        #[cfg(windows)]
        let (_pin, cwd) = {
            let permitted = match (kind.as_str(), data["cli"].as_str()) {
                ("skills" | "files", Some("codex")) => {
                    crate::capabilities::Capability::Task.enabled()
                        && crate::capabilities::can_read_tasks(&state, _session.user.id)
                }
                ("files", Some("claude")) => true,
                _ => false,
            };
            if !permitted
                || (crate::workspace::windows::account_mode()
                    && !crate::capabilities::can_read_tasks(&state, _session.user.id))
            {
                return Err(AppError::new(403, "CONTROL_DISABLED", "该功能尚未开启。"));
            }
            let cwd = data["expectedRoot"].as_str().ok_or_else(invalid)?;
            let root = crate::workspace::windows::workspaces()
                .and_then(|v| {
                    v.launch_root(data.get("rootId").map(|v| v.as_str().unwrap_or_default()))
                })
                .ok_or_else(invalid)?;
            let dir = crate::workspace::windows::recheck(
                &root.path,
                cwd,
                data["directoryId"].as_str().ok_or_else(invalid)?,
            )
            .ok_or_else(|| AppError::new(409, "WORKSPACE_CHANGED", "请重新选择工作目录。"))?;
            (dir, cwd.to_owned())
        };
        #[cfg(not(windows))]
        let cwd = validate_cwd(
            data["expectedRoot"].as_str().ok_or_else(invalid)?,
            &crate::config::workspace_home(),
        )
        .ok_or_else(invalid)?;
        match (kind.as_str(), data["cli"].as_str()) {
            ("skills", Some("claude")) => {
                Ok(json!({"skills":crate::transcript::discover_session_skills(Some(&cwd))}))
            }
            ("skills", Some("codex")) if crate::capabilities::Capability::Task.enabled() => {
                state.codex.initial_skills(&cwd).await
            }
            ("files", Some("codex" | "claude")) => {
                let dir = data["directory"].as_str().ok_or_else(invalid)?;
                #[cfg(windows)]
                {
                    crate::workspace::windows::listing(&cwd, dir, &data).await
                }
                #[cfg(not(windows))]
                {
                    if !Path::new(dir).starts_with(&cwd)
                        || Path::new(dir)
                            .components()
                            .any(|part| part == std::path::Component::ParentDir)
                    {
                        return Err(invalid());
                    }
                    let relative = dir.strip_prefix('/').ok_or_else(invalid)?;
                    if let Some(q) = data["query"].as_str().filter(|v| !v.is_empty()) {
                        crate::transcript::search_files(relative, q).await
                    } else {
                        crate::transcript::list_workspace_files(
                            Some("/"),
                            Some("/"),
                            Some(relative),
                            data["page"].as_i64(),
                        )
                    }
                }
            }
            _ => Err(invalid()),
        }
    }
    .await;
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    match result {
        Ok(data) => json_response(StatusCode::OK, &data),
        Err(e) => e.into_response(),
    }
}

pub async fn dir_suggestions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let _session = match require_auth(&state, &headers) {
        Ok(session) => session,
        Err(resp) => return resp,
    };
    #[cfg(windows)]
    if crate::workspace::windows::account_mode()
        && !crate::capabilities::can_read_tasks(&state, _session.user.id)
    {
        return AppError::bare(403, "Disabled").into_response();
    }
    if !crate::capabilities::Capability::Terminal.enabled() {
        return AppError::bare(403, "Disabled").into_response();
    }
    let params = query_params(&uri);
    #[cfg(windows)]
    let Some(roots) = crate::workspace::windows::workspaces() else {
        return AppError::new(403, "WORKSPACE_REQUIRED", "请配置本地工作区").into_response();
    };
    #[cfg(not(windows))]
    let home = if params.get("scope").is_some_and(|v| v == "account") {
        crate::config::account_home()
    } else {
        crate::config::workspace_home()
    };
    let prefix = params.get("prefix").map(String::as_str).unwrap_or_default();
    let page = params.get("page").and_then(|v| v.parse().ok()).unwrap_or(0);
    let hidden = params.get("hidden").is_some_and(|v| v == "1");
    let query = params.get("q").map(String::as_str).unwrap_or("");
    #[cfg(windows)]
    if params.contains_key("drive") || params.contains_key("view") {
        return match roots.account_page(params).await {
            Ok(data) => match require_auth(&state, &headers) {
                Ok(_) => json_response(StatusCode::OK, &json!({"success":true,"data":data})),
                Err(resp) => resp,
            },
            Err(e) => e.into_response(),
        };
    }
    #[cfg(windows)]
    if roots.len() == 0 {
        return AppError::new(
            409,
            "WORKSPACE_CLIENT_UPDATE",
            "请刷新页面后重新选择工作目录。",
        )
        .into_response();
    }
    #[cfg(windows)]
    let result = roots.browse(
        params.get("rootId").map(String::as_str),
        prefix,
        page,
        hidden,
        query,
    );
    #[cfg(not(windows))]
    let result = directory_page_matching(&home, prefix, page, hidden, query);
    match result {
        Some(data) => json_response(StatusCode::OK, &json!({"success":true,"data":data})),
        None => AppError::bare(400, "Directory unavailable").into_response(),
    }
}

#[cfg(all(test, target_os = "linux"))]
fn directory_page(
    home: &Path,
    input: &str,
    page: usize,
    hidden: bool,
) -> Option<serde_json::Value> {
    directory_page_matching(home, input, page, hidden, "")
}

#[cfg(not(windows))]
fn directory_page_matching(
    home: &Path,
    input: &str,
    page: usize,
    hidden: bool,
    query: &str,
) -> Option<serde_json::Value> {
    if input.len() > 4096 || input.chars().any(char::is_control) {
        return None;
    }
    let path = if input.is_empty() {
        home.to_path_buf()
    } else {
        expand_cwd(input, home).unwrap_or_else(|| home.join(input))
    };
    // An exact directory shows its children; an unfinished path filters its siblings.
    let absolute = path.to_str()?;
    let (parent, fragment) = absolute.rsplit_once('/')?;
    let exact = (fragment != ".")
        .then(|| crate::workspace::open(&path, true).ok())
        .flatten();
    let exact_directory = exact.is_some();
    let (dir, parent, fragment) = if let Some(dir) = exact {
        (dir, path.as_path(), "")
    } else {
        if fragment.is_empty() || fragment == ".." || matches!(input, "" | "~") {
            return None;
        }
        let parent = Path::new(if parent.is_empty() { "/" } else { parent });
        (crate::workspace::open(parent, true).ok()?, parent, fragment)
    };
    let filter = fragment.to_lowercase();
    let query = query.trim().to_lowercase();
    let mut dirs: Vec<_> = crate::workspace::entries(&dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            if !e.file_type().ok()?.is_dir()
                || !crate::workspace::allowed(&name)
                || (!hidden && !fragment.starts_with('.') && name.starts_with('.'))
                || !name.to_lowercase().starts_with(&filter)
                || !name.to_lowercase().contains(&query)
            {
                return None;
            }
            Some(parent.join(name))
        })
        .collect();
    dirs.sort();
    let start = page.saturating_mul(50);
    Some(
        json!({"home":home, "exact":exact_directory, "suggestions":dirs.get(start..dirs.len().min(start.saturating_add(50))).unwrap_or_default(),"hasMore":dirs.len()>start.saturating_add(50),"fullAccessEnabled":true}),
    )
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn directory_picker_browses_home_and_pages() {
    use std::fs;
    let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let home = base.join("home/user");
    fs::create_dir_all(home.join("work/中文 项目")).unwrap();
    fs::create_dir_all(base.join("outside/.hidden")).unwrap();
    fs::create_dir(base.join("outside/.ssh")).unwrap();
    for i in 0..52 {
        fs::create_dir(home.join(format!("p{i:02}"))).unwrap();
    }
    std::os::unix::fs::symlink("/", home.join("link")).unwrap();
    assert_eq!(
        directory_page(&home, "~", 0, false).unwrap()["hasMore"],
        true
    );
    assert_eq!(
        directory_page(&home, "~/", 1, false).unwrap()["suggestions"],
        json!([home.join("p50"), home.join("p51"), home.join("work")])
    );
    for prefix in ["~/work/".to_owned(), format!("{}/work/中", home.display())] {
        assert_eq!(
            directory_page(&home, &prefix, 0, false).unwrap()["suggestions"],
            json!([home.join("work/中文 项目")])
        );
    }
    assert!(directory_page(&home, "/", 0, false).is_some());
    assert_eq!(
        directory_page(&home, base.to_str().unwrap(), 0, false).unwrap()["suggestions"],
        json!([base.join("home"), base.join("outside")])
    );
    assert_eq!(
        directory_page(&home, &format!("{}/outside/.", base.display()), 0, false).unwrap()
            ["suggestions"],
        json!([base.join("outside/.hidden")])
    );
    for prefix in ["../", "link/", "~/missing/"] {
        assert!(directory_page(&home, prefix, 0, false).is_none());
    }
    assert_eq!(validate_cwd("~", &home).as_deref(), home.to_str());
    assert_eq!(validate_cwd("/", &home).as_deref(), Some("/"));
    let outside = base.join("outside");
    assert_eq!(
        validate_cwd(outside.to_str().unwrap(), &home).as_deref(),
        outside.to_str()
    );
    for path in ["~/link", "~/..", "~/missing", "outside"] {
        assert!(validate_cwd(path, &home).is_none());
    }
    fs::remove_dir_all(base).unwrap();
}
