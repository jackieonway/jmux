// SPDX-License-Identifier: MIT
//! `/api/jmux/*`: tmux pane takeover endpoints for Claude/Codex sessions.
//!
//! tmux is the only source of truth: sessions are discovered from live panes,
//! and every action revalidates the exact pane identity and process generation
//! before a key reaches the pane. When tmux is missing the API says so instead
//! of inventing sessions.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, State};
#[cfg(not(windows))]
use axum::http::Uri;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::{json, Map, Value};

use crate::auth::require_auth;
use crate::errors::AppError;
use crate::routes::parse_json_object;
#[cfg(not(windows))]
use crate::routes::{query_params, query_string};
use crate::state::AppState;
use crate::tmux::{
    allowed_model_values, assert_fresh_external_tmux_target, background_wait_count,
    capture_tmux_pane, discover_sessions, is_claude_model_value, is_tmux_available,
    jmux_session_id, kill_tmux_pane, kill_tmux_session, looks_like_unrecognized_prompt,
    map_session_status, parse_interactive_prompt, probe_claude_models, raw_key_token,
    resolve_session_activity, send_tmux_raw_input, send_to_tmux_pane, send_turn_to_tmux_pane,
    session_title, set_tmux_pane_alias, stop_agent_process_in_pane, ExternalCliSession,
    SessionActivity, TmuxProcessGeneration, VerifiedTmuxTarget, MAX_RAW_KEYS, MAX_RAW_TEXT,
};
use crate::transcript::{
    decode_tool_image, discover_session_skills, list_workspace_files, load_session_messages,
    message_attachments, parse_iso_ms, persist_validated_images, read_user_turn_image,
    tool_result_images, validate_incoming_images, NormalizedMessage,
};
#[cfg(not(windows))]
use crate::transcript::{history_page_json, slice_history_page};
use crate::util::{bytes_response, iso_from_ms, json_response, now_ms};

const MAX_PAGE_SIZE: usize = 300;
const DEFAULT_PAGE_SIZE: usize = 100;
const MAX_SWITCHED_MODELS: usize = 64;

fn tmux_unavailable() -> AppError {
    AppError::new(
        503,
        "TMUX_UNAVAILABLE",
        "tmux is not installed on this host, so there are no agent sessions to take over.",
    )
}

fn discovery_unavailable() -> AppError {
    AppError::new(
        503,
        "DISCOVERY_UNAVAILABLE",
        "The tmux sessions could not be read just now; their state is unknown.",
    )
}

fn session_not_found() -> AppError {
    AppError::new(404, "SESSION_NOT_FOUND", "tmux pane session not found.")
}

fn pane_is_terminal_only() -> AppError {
    AppError::new(
        409,
        "PANE_IS_TERMINAL_ONLY",
        "This pane is a terminal. Use the terminal, or the Codex tab for Codex tasks.",
    )
}

fn broadcast_session_updated(state: &AppState, session_id: &str) {
    state.broadcast_event(json!({
        "kind": "jmux_event",
        "timestamp": iso_from_ms(now_ms()),
        "event": "session_updated",
        "sessionId": session_id
    }));
}

struct HostSessionEntry {
    summary: Value,
    raw_screen: String,
    app_session_id: Option<String>,
    /// Host-side transcript path of the verified binding. Kept out of the JSON
    /// summary: host filesystem paths must never reach clients.
    transcript_path: Option<String>,
}

/// Mirrors the original `scanHostSessions`: verify the pane, capture its
/// screen, parse the pending prompt and resolve the transcript binding. With
/// `only_id`, only that pane is verified and captured.
async fn scan_host_sessions(
    only_id: Option<&str>,
) -> Result<(Vec<Value>, HashMap<String, HostSessionEntry>), AppError> {
    let discovery = discover_sessions().await;
    if !discovery.ok {
        return Err(discovery_unavailable());
    }
    let mut sessions: Vec<Value> = Vec::new();
    let mut by_id: HashMap<String, HostSessionEntry> = HashMap::new();
    for ext in &discovery.sessions {
        if ext.kind != "claude" && ext.kind != "codex" {
            continue;
        }
        if ext.connection_issue || ext.agent_pid.is_none() || ext.started_at_ms.is_none() {
            continue;
        }
        let id = jmux_session_id(&ext.tmux);
        if let Some(only) = only_id {
            if id != only {
                continue;
            }
        }
        let provider = ext.kind.as_str();

        let mut raw_screen = String::new();
        let mut pending_prompt: Option<Value> = None;
        let mut screen_has_prompt = false;
        let mut window_size: Option<Value> = None;
        let target = target_from_session(ext);
        if let Some(target) = &target {
            // Fall back cleanly if the pane changed mid-scan.
            if let Ok(screen) = capture_tmux_pane(target).await {
                window_size = crate::tmux::read_window_size(&target.tmux).await;
                pending_prompt = parse_interactive_prompt(&screen);
                screen_has_prompt = pending_prompt.is_some();
                raw_screen = screen;
            }
        }

        let attention: Option<&'static str> = if !screen_has_prompt
            && !raw_screen.is_empty()
            && looks_like_unrecognized_prompt(&raw_screen)
        {
            Some("unrecognized-prompt")
        } else {
            None
        };

        // Activity and the app session come from the transcript the pane's own
        // process names. A pane without one stays `unavailable`.
        let mut transcript_state = "unavailable";
        let mut app_session_id: Option<String> = None;
        let mut activity = SessionActivity::default();
        if provider == "claude" && ext.binding_verified {
            if let Some(target) = &target {
                let (resolved_app, resolved_activity) = resolve_session_activity(target);
                app_session_id = resolved_app;
                activity = resolved_activity;
            }
            if app_session_id.is_some() {
                transcript_state = "verified";
            }
        }

        let pane_alias = ext
            .alias
            .as_deref()
            .map(|a| a.trim())
            .filter(|a| !a.is_empty())
            .map(|a| a.to_string());
        let branch = crate::tmux::read_git_branch(ext.cwd.as_deref());
        let pending_for_status = screen_has_prompt || attention.is_some();
        let background_tasks = background_wait_count(pending_for_status, &activity);
        let status = map_session_status(pending_for_status, &activity, background_tasks);
        let generation = json!({
            "pid": ext.agent_pid.unwrap_or(0),
            "startedAtMs": ext.started_at_ms.unwrap_or(0),
        });
        let prompt_summary = pending_prompt
            .as_ref()
            .and_then(|p| {
                p.get("title")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
            })
            .unwrap_or_else(|| crate::screen::summarize_screen_tail(&raw_screen));

        let mut tmux_value = json!(ext.tmux);
        if let Some(obj) = tmux_value.as_object_mut() {
            obj.insert(
                "sessionName".into(),
                json!(ext
                    .tmux_name
                    .clone()
                    .unwrap_or_else(|| ext.tmux.pane_id.clone())),
            );
        }
        let summary = json!({
            "id": id,
            "provider": provider,
            "title": session_title(ext.tmux_name.as_deref(), ext.cwd.as_deref(), provider, &ext.tmux.pane_id, pane_alias.as_deref()),
            "alias": pane_alias,
            "projectPath": ext.cwd.clone().unwrap_or_else(|| "~".into()),
            "branch": branch,
            "status": status,
            "backgroundTasks": background_tasks,
            "tmux": tmux_value,
            "generation": generation,
            "activeForegroundProcess": provider,
            "lineageVerified": true,
            "transcriptAvailable": transcript_state == "verified",
            "transcript": transcript_state,
            "pendingPrompt": pending_prompt.clone().unwrap_or(Value::Null),
            "attention": attention,
            "windowSize": window_size.unwrap_or(Value::Null),
            "updatedAt": iso_from_ms(now_ms()),
            "latestSeq": 0,
            "summary": prompt_summary,
        });

        sessions.push(summary.clone());
        by_id.insert(
            id,
            HostSessionEntry {
                summary,
                raw_screen,
                app_session_id,
                transcript_path: ext.transcript_path.clone(),
            },
        );
    }
    Ok((sessions, by_id))
}

fn target_from_session(session: &ExternalCliSession) -> Option<VerifiedTmuxTarget> {
    let pid = session.agent_pid?;
    let started_at_ms = session.started_at_ms?;
    Some(VerifiedTmuxTarget {
        tmux: session.tmux.clone(),
        process: TmuxProcessGeneration { pid, started_at_ms },
        kind: session.kind.clone(),
        cwd: session.cwd.clone(),
        transcript_path: session.transcript_path.clone(),
    })
}

/// The freshly verified pane an action is for. The session in the URL, the
/// pane in the body and the agent's process generation must all name the same
/// target, or nothing is sent.
async fn resolve_target(
    id: &str,
    body: &Map<String, Value>,
) -> Result<VerifiedTmuxTarget, AppError> {
    let target =
        assert_fresh_external_tmux_target(body.get("tmux"), body.get("generation")).await?;
    if jmux_session_id(&target.tmux) != id {
        return Err(AppError::new(
            409,
            "SESSION_TARGET_MISMATCH",
            "The request names a different tmux pane than the session it was sent to.",
        ));
    }
    Ok(target)
}

/// Messages and prompt answers are typed for the agent whose screens JMux
/// reads. A Codex pane takes raw terminal input only.
async fn verify_conversation(
    id: &str,
    body: &Map<String, Value>,
) -> Result<VerifiedTmuxTarget, AppError> {
    let target = resolve_target(id, body).await?;
    if target.kind != "claude" {
        return Err(pane_is_terminal_only());
    }
    Ok(target)
}

fn generation_model_key(id: &str, process: &TmuxProcessGeneration) -> String {
    format!("{id}:{}:{}", process.pid, process.started_at_ms)
}

/// Walks the transcript backwards for the newest model evidence: a `/model`
/// local command argument, or a non-empty assistant model value.
fn extract_latest_claude_model(messages: &[NormalizedMessage]) -> Option<(String, i64)> {
    for msg in messages.iter().rev() {
        let timestamp_ms = parse_iso_ms(&msg.timestamp).unwrap_or(0);
        if msg.is_local_command && msg.command_name.as_deref() == Some("/model") {
            if let Some(args) = &msg.command_args {
                let arg = args.trim();
                if !arg.is_empty() {
                    return Some((arg.to_string(), timestamp_ms));
                }
            }
        }
        if let Some(model) = &msg.model {
            let trimmed = model.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('<') {
                return Some((trimmed.to_string(), timestamp_ms));
            }
        }
    }
    None
}

fn archive_key(user: i64, kind: &str, id: &str) -> String {
    format!("claude-archive:{user}:{kind}:{id}")
}

fn archive_prefix(user: i64, kind: &str) -> String {
    format!("claude-library:{user}:{kind}:")
}

pub(super) fn mark_archived(
    state: &AppState,
    user: i64,
    kind: &str,
    rows: &mut Vec<Value>,
) -> Result<(), AppError> {
    let records: Vec<Value> = state
        .db
        .config_values_with_prefix(&archive_prefix(user, kind))
        .map_err(|_| AppError::bare(500, "Archive lookup failed"))?
        .into_iter()
        .filter_map(|raw| serde_json::from_str(&raw).ok())
        .collect();
    rows.retain_mut(|row| {
        if row["provider"] != "claude" {
            return true;
        }
        let Some(id) = row["id"].as_str() else {
            return true;
        };
        if let Some(record) = records
            .iter()
            .find(|v| v["id"] == id && v["generation"] == row["generation"])
        {
            row["archived"] = record["archived"].clone();
            return record["deleted"] != true;
        }
        let legacy = state
            .db
            .get_config(&archive_key(user, kind, id))
            .and_then(|v| serde_json::from_str::<Value>(&v).ok())
            .is_some_and(|v| v == row["generation"]);
        row["archived"] = json!(legacy);
        true
    });
    for mut record in records {
        if record["archived"] == true
            && !rows
                .iter()
                .any(|row| row["id"] == record["id"] && row["generation"] == record["generation"])
        {
            record["archiveOnly"] = json!(true);
            rows.push(record);
        }
    }
    Ok(())
}

/// Per-account visibility only. Never send an input or close a pane on archive.
pub async fn archive_claude(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let args = match parse_json_object(&body) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let (Some(id), Some(kind), Some(archived)) = (
        args.get("id").and_then(Value::as_str),
        args.get("kind").and_then(Value::as_str),
        args.get("archived").and_then(Value::as_bool),
    ) else {
        return AppError::bare(400, "Invalid archive request").into_response();
    };
    if !matches!(kind, "session" | "dedicated") || id.is_empty() || id.len() > 256 {
        return session_not_found().into_response();
    }
    #[cfg(windows)]
    if (kind == "dedicated" && !crate::capabilities::Capability::Terminal.enabled())
        || (kind == "session" && !crate::windows_mirror::enabled())
    {
        return session_not_found().into_response();
    }
    let deleting = args.get("delete").and_then(Value::as_bool) == Some(true);
    let user = session.user.id;
    static MANAGE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = MANAGE.lock().await;
    let key = format!("{}{id}", archive_prefix(user, kind));
    #[cfg(windows)]
    let key = if kind == "session" {
        let Some(epoch) = args
            .get("generation")
            .and_then(|g| g["epoch"].as_str())
            .and_then(|s| s.parse::<uuid::Uuid>().ok())
        else {
            return session_not_found().into_response();
        };
        if id.parse::<uuid::Uuid>().is_err() {
            return session_not_found().into_response();
        }
        format!("{key}:{epoch}")
    } else {
        key
    };
    let previous = state
        .db
        .get_config(&key)
        .and_then(|v| serde_json::from_str::<Value>(&v).ok());
    let stored = previous.filter(|r| {
        args.get("generation") == Some(&r["generation"])
            || (kind == "dedicated" && r["generation"].is_null())
    });
    let row = if !archived && stored.as_ref().is_some_and(|r| r["archived"] == true) {
        stored
    } else {
        match kind {
            #[cfg(windows)]
            "session" => crate::windows_mirror::row(&state.db, user, id),
            #[cfg(not(windows))]
            "session" => match scan_host_sessions(Some(id)).await {
                Ok((_, mut map)) => map.remove(id).map(|v| v.summary),
                Err(e) => return e.into_response(),
            },
            #[cfg(windows)]
            "dedicated" => state
                .terminals
                .list(user)
                .into_iter()
                .find(|v| v["id"] == id),
            #[cfg(target_os = "linux")]
            "dedicated" => crate::dedicated::list(&state, user)
                .into_iter()
                .find(|v| v["id"] == id),
            _ => None,
        }
    };
    let Some(mut row) = row.filter(|r| {
        r["provider"] == "claude"
            && (kind == "dedicated" || args.get("generation") == Some(&r["generation"]))
    }) else {
        return session_not_found().into_response();
    };
    if !archived
        && row["archived"] != true
        && !state
            .db
            .get_config(&archive_key(user, kind, id))
            .and_then(|v| serde_json::from_str::<Value>(&v).ok())
            .is_some_and(|v| v == row["generation"])
    {
        return session_not_found().into_response();
    }
    if (deleting && archived) || require_auth(&state, &headers).is_err() {
        return AppError::bare(400, "Invalid archive request").into_response();
    }
    // A delete is a per-account tombstone, not a tmux kill or transcript unlink.
    row["archived"] = json!(archived);
    row["deleted"] = json!(deleting);
    let value = if archived {
        row.to_string()
    } else if deleting {
        json!({"id":id,"generation":row["generation"],"deleted":true,"archived":false}).to_string()
    } else {
        String::new()
    };
    state.db.set_config(&key, &value);
    if state.db.get_config(&key) != Some(value) {
        return AppError::bare(500, "Archive failed").into_response();
    }
    state.db.set_config(&archive_key(user, kind, id), "");
    json_response(StatusCode::OK, &json!({"archived":archived}))
}

#[cfg(windows)]
pub async fn list_sessions(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let user = match require_auth(&state, &headers) {
        Ok(s) => s.user.id,
        Err(r) => return r,
    };
    let Ok(mut sessions) = crate::windows_mirror::list(&state.db, user) else {
        return discovery_unavailable().into_response();
    };
    if let Err(e) = mark_archived(&state, user, "session", &mut sessions) {
        return e.into_response();
    }
    json_response(
        StatusCode::OK,
        &json!({"discovery":"ok","sessions":sessions,"serverTime":iso_from_ms(now_ms())}),
    )
}

#[cfg(not(windows))]
pub async fn list_sessions(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    if !is_tmux_available().await {
        let mut sessions = vec![];
        if let Err(e) = mark_archived(&state, session.user.id, "session", &mut sessions) {
            return e.into_response();
        }
        return json_response(
            StatusCode::OK,
            &json!({
                "tmuxRuntime": "unavailable",
                "discovery": "ok",
                "sessions": sessions,
                "serverTime": iso_from_ms(now_ms())
            }),
        );
    }
    let (mut sessions, _by_id) = match scan_host_sessions(None).await {
        Ok(result) => result,
        Err(err) => return err.into_response(),
    };
    if let Err(e) = mark_archived(&state, session.user.id, "session", &mut sessions) {
        return e.into_response();
    }
    json_response(
        StatusCode::OK,
        &json!({
            "tmuxRuntime": "host",
            "discovery": "ok",
            "sessions": sessions,
            "serverTime": iso_from_ms(now_ms())
        }),
    )
}

#[cfg(windows)]
pub async fn session_detail(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let user = match require_auth(&state, &headers) {
        Ok(s) => s.user.id,
        Err(r) => return r,
    };
    let Some(row) = crate::windows_mirror::row(&state.db, user, &id) else {
        return session_not_found().into_response();
    };
    json_response(
        StatusCode::OK,
        &json!({"session":row,"messages":[],"hasMore":false,"cursorLost":false,"total":0}),
    )
}

#[cfg(not(windows))]
pub async fn session_detail(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    uri: Uri,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    if !is_tmux_available().await {
        return tmux_unavailable().into_response();
    }
    let (_sessions, by_id) = match scan_host_sessions(Some(&id)).await {
        Ok(result) => result,
        Err(err) => return err.into_response(),
    };
    let Some(entry) = by_id.get(&id) else {
        return session_not_found().into_response();
    };

    let params = query_params(&uri);
    let limit = query_string(&params, "limit")
        .filter(|v| v.chars().all(|c| c.is_ascii_digit()))
        .and_then(|v| v.parse::<usize>().ok())
        .map(|v| v.clamp(1, MAX_PAGE_SIZE))
        .unwrap_or(DEFAULT_PAGE_SIZE);
    let before = query_string(&params, "before");

    let mut page_messages: Vec<Value> = Vec::new();
    let mut has_more = false;
    let mut total = 0usize;
    let mut cursor_lost = false;
    let mut detected_model: Option<(String, i64)> = None;

    // Load the bound transcript for the verified pane.
    if entry.summary.get("transcript").and_then(|v| v.as_str()) == Some("verified") {
        if let Some(transcript_path) = &entry.transcript_path {
            let messages = load_session_messages(transcript_path);
            let page = slice_history_page(&messages, limit, before.as_deref());
            if before.is_none() {
                detected_model = extract_latest_claude_model(&page.messages);
                if let Some((model, _at)) = &detected_model {
                    state
                        .claude_models
                        .lock()
                        .unwrap()
                        .note_observed_model(model);
                }
            }
            let (turns, more, count, lost) = history_page_json(&page);
            page_messages = turns;
            has_more = more;
            total = count;
            cursor_lost = lost;
        }
    }

    // The phone's last switch stands until the transcript shows a later model
    // other than the one that switch runs (`opus` and `default` can run the
    // same id; keep the one chosen).
    let generation = entry
        .summary
        .get("generation")
        .cloned()
        .unwrap_or(Value::Null);
    let key = format!(
        "{id}:{}:{}",
        generation.get("pid").and_then(|v| v.as_i64()).unwrap_or(0),
        generation
            .get("startedAtMs")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
    );
    let cached_switch = state.switched_models.lock().unwrap().get(&key).cloned();
    let mut active_model = detected_model.as_ref().map(|(m, _)| m.clone());
    if let Some((switched_model, switched_at)) = &cached_switch {
        let catalog = state.claude_models.lock().unwrap().snapshot();
        let switch_stands = match &detected_model {
            None => true,
            Some((detected, detected_at)) => {
                switched_at >= detected_at
                    || catalog
                        .get("models")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter().any(|m| {
                                m.get("value").and_then(|v| v.as_str())
                                    == Some(switched_model.as_str())
                                    && m.get("resolvedModel").and_then(|v| v.as_str())
                                        == Some(detected.as_str())
                            })
                        })
                        .unwrap_or(false)
            }
        };
        if switch_stands {
            active_model = Some(switched_model.clone());
        }
    }

    let mut session_value = entry.summary.clone();
    state.approvals.present(
        &mut session_value,
        entry.transcript_path.as_deref(),
        &entry.raw_screen,
    );
    if let (Some(obj), Some(model)) = (session_value.as_object_mut(), &active_model) {
        obj.insert("model".into(), json!(model));
    }

    let mut response = Map::new();
    response.insert("session".into(), session_value);
    response.insert("messages".into(), Value::Array(page_messages));
    response.insert("hasMore".into(), json!(has_more));
    response.insert("total".into(), json!(total));
    response.insert("cursorLost".into(), json!(cursor_lost));
    // The live screen only belongs to the newest page.
    if before.is_none() {
        response.insert("cliOutput".into(), json!(entry.raw_screen));
    }
    json_response(StatusCode::OK, &Value::Object(response))
}

pub(crate) fn secure_image_response(media: &str, bytes: Vec<u8>, cache_control: &str) -> Response {
    let mut response = bytes_response(StatusCode::OK, media, bytes);
    let headers = response.headers_mut();
    if let Ok(value) = "inline".parse() {
        headers.insert(axum::http::header::CONTENT_DISPOSITION, value);
    }
    if let Ok(value) = "nosniff".parse() {
        headers.insert("x-content-type-options", value);
    }
    if let Ok(value) = "default-src 'none'".parse() {
        headers.insert("content-security-policy", value);
    }
    if let Ok(value) = cache_control.parse() {
        headers.insert(axum::http::header::CACHE_CONTROL, value);
    }
    response
}

fn valid_image_key(value: &str, max: usize) -> bool {
    let count = value.chars().count();
    count >= 1
        && count <= max
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'))
}

fn valid_image_index(value: &str) -> bool {
    !value.is_empty() && value.len() <= 3 && value.chars().all(|c| c.is_ascii_digit())
}

pub async fn tool_image(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((id, tool_id, index)): Path<(String, String, String)>,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    if !valid_image_key(&tool_id, 200) || !valid_image_index(&index) {
        return AppError::new(400, "INVALID_TOOL_IMAGE", "Invalid image reference.")
            .into_response();
    }
    if !is_tmux_available().await {
        return tmux_unavailable().into_response();
    }
    let (_sessions, by_id) = match scan_host_sessions(Some(&id)).await {
        Ok(result) => result,
        Err(err) => return err.into_response(),
    };
    let Some(entry) = by_id.get(&id) else {
        return AppError::new(
            404,
            "TOOL_IMAGE_UNAVAILABLE",
            "No verified transcript for this pane.",
        )
        .into_response();
    };
    if entry.summary.get("transcript").and_then(|v| v.as_str()) != Some("verified")
        || entry.app_session_id.is_none()
    {
        return AppError::new(
            404,
            "TOOL_IMAGE_UNAVAILABLE",
            "No verified transcript for this pane.",
        )
        .into_response();
    }
    let messages = load_session_messages(entry.transcript_path.as_deref().unwrap_or(""));
    let images = tool_result_images(&messages, &tool_id);
    let index = index.parse::<usize>().unwrap_or(usize::MAX);
    let Some(image) = images.get(index) else {
        return AppError::new(404, "TOOL_IMAGE_UNAVAILABLE", "Image not found.").into_response();
    };
    let Some(bytes) = decode_tool_image(&image.media_type, &image.data) else {
        return AppError::new(404, "TOOL_IMAGE_UNAVAILABLE", "Image not found.").into_response();
    };
    secure_image_response(&image.media_type, bytes, "private, max-age=86400")
}

pub async fn message_image(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((id, message_id, index)): Path<(String, String, String)>,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    if !valid_image_key(&message_id, 200) || !valid_image_index(&index) {
        return AppError::new(400, "INVALID_MESSAGE_IMAGE", "Invalid image reference.")
            .into_response();
    }
    if !is_tmux_available().await {
        return tmux_unavailable().into_response();
    }
    let (_sessions, by_id) = match scan_host_sessions(Some(&id)).await {
        Ok(result) => result,
        Err(err) => return err.into_response(),
    };
    let Some(entry) = by_id.get(&id) else {
        return AppError::new(
            404,
            "MESSAGE_IMAGE_UNAVAILABLE",
            "No verified transcript for this pane.",
        )
        .into_response();
    };
    if entry.summary.get("transcript").and_then(|v| v.as_str()) != Some("verified")
        || entry.app_session_id.is_none()
    {
        return AppError::new(
            404,
            "MESSAGE_IMAGE_UNAVAILABLE",
            "No verified transcript for this pane.",
        )
        .into_response();
    }
    let messages = load_session_messages(entry.transcript_path.as_deref().unwrap_or(""));
    let attachments = message_attachments(&messages, &message_id);
    let index = index.parse::<usize>().unwrap_or(usize::MAX);
    let Some(attachment) = attachments.get(index) else {
        return AppError::new(404, "MESSAGE_IMAGE_UNAVAILABLE", "Image not found.").into_response();
    };
    let Some((media, bytes)) = read_user_turn_image(Some(attachment)) else {
        return AppError::new(404, "MESSAGE_IMAGE_UNAVAILABLE", "Image not found.").into_response();
    };
    secure_image_response(&media, bytes, "private, max-age=86400")
}

pub async fn workspace_files(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    let parsed = match parse_json_object(&body) {
        Ok(m) => m,
        Err(err) => return err.into_response(),
    };
    let target = match verify_conversation(&id, &parsed).await {
        Ok(t) => t,
        Err(err) => return err.into_response(),
    };
    let expected_root = parsed.get("expectedRoot").and_then(|v| v.as_str());
    let directory = parsed.get("directory").and_then(|v| v.as_str());
    let page = parsed.get("page").and_then(|v| v.as_i64());
    match list_workspace_files(target.cwd.as_deref(), expected_root, directory, page) {
        Ok(value) => json_response(StatusCode::OK, &value),
        Err(err) => err.into_response(),
    }
}

pub async fn session_skills(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    if !is_tmux_available().await {
        return tmux_unavailable().into_response();
    }
    let (_sessions, by_id) = match scan_host_sessions(Some(&id)).await {
        Ok(result) => result,
        Err(err) => return err.into_response(),
    };
    let Some(entry) = by_id.get(&id) else {
        return session_not_found().into_response();
    };
    // The catalog feeds the conversation composer, which only Claude panes have.
    if entry.summary.get("provider").and_then(|v| v.as_str()) != Some("claude") {
        return json_response(StatusCode::OK, &json!({ "skills": [] }));
    }
    let project_path = entry
        .summary
        .get("projectPath")
        .and_then(|v| v.as_str())
        .unwrap_or("~");
    let project = if project_path == "~" {
        None
    } else {
        Some(project_path)
    };
    let skills = discover_session_skills(project);
    json_response(StatusCode::OK, &json!({ "skills": skills }))
}

pub async fn session_send(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    let parsed = match parse_json_object(&body) {
        Ok(m) => m,
        Err(err) => return err.into_response(),
    };
    let message = parsed
        .get("message")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let images = match validate_incoming_images(parsed.get("images")) {
        Ok(i) => i,
        Err(err) => return err.into_response(),
    };
    if message.is_empty() && images.is_empty() {
        return AppError::new(400, "EMPTY_MESSAGE", "Instruction message cannot be empty.")
            .into_response();
    }
    let identity = match crate::tmux::read_tmux_pane_identity(parsed.get("tmux")) {
        Ok(t) => t,
        Err(e) => return e.into_response(),
    };
    let _lease = match crate::tmux::coordinate(&identity).await {
        Ok(g) => g,
        Err(e) => return e.into_response(),
    };
    let target = match verify_conversation(&id, &parsed).await {
        Ok(t) => t,
        Err(err) => return err.into_response(),
    };
    let paths = match persist_validated_images(&id, &images) {
        Ok(p) => p,
        Err(err) => return err.into_response(),
    };
    let outcome = if paths.is_empty() {
        send_to_tmux_pane(&target, &message).await
    } else {
        send_turn_to_tmux_pane(&target, &message, &paths).await
    };
    if let Err(err) = outcome {
        return err.into_response();
    }
    let fresh_screen = capture_tmux_pane(&target).await.unwrap_or_default();
    broadcast_session_updated(&state, &id);
    json_response(
        StatusCode::OK,
        &json!({ "ok": true, "cliOutput": fresh_screen }),
    )
}

pub(super) async fn claude_catalog(state: &AppState) -> Option<Value> {
    let _guard = state.claude_refresh.lock().await;
    if state.claude_models.lock().unwrap().is_stale() {
        let catalog = probe_claude_models().await?;
        state.claude_models.lock().unwrap().store(catalog);
    }
    Some(state.claude_models.lock().unwrap().snapshot())
}

pub async fn claude_models(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    let Some(snapshot) = claude_catalog(&state).await else {
        return AppError::bare(503, "Claude model list unavailable").into_response();
    };
    json_response(StatusCode::OK, &snapshot)
}

pub async fn session_model(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    let parsed = match parse_json_object(&body) {
        Ok(m) => m,
        Err(err) => return err.into_response(),
    };
    let raw_model = parsed
        .get("model")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let Some(catalog) = claude_catalog(&state).await else {
        return AppError::bare(503, "Claude model list unavailable").into_response();
    };
    let allowed = allowed_model_values(&catalog);
    if !is_claude_model_value(&raw_model) || !allowed.contains(&raw_model) {
        return AppError::new(400, "INVALID_MODEL", "Unsupported Claude model.").into_response();
    }
    let identity = match crate::tmux::read_tmux_pane_identity(parsed.get("tmux")) {
        Ok(t) => t,
        Err(e) => return e.into_response(),
    };
    let _lease = match crate::tmux::coordinate(&identity).await {
        Ok(g) => g,
        Err(e) => return e.into_response(),
    };
    let target = match verify_conversation(&id, &parsed).await {
        Ok(t) => t,
        Err(err) => return err.into_response(),
    };
    let (_sessions, by_id) = match scan_host_sessions(Some(&id)).await {
        Ok(result) => result,
        Err(err) => return err.into_response(),
    };
    let Some(entry) = by_id.get(&id) else {
        return session_not_found().into_response();
    };
    // While the agent only waits on background tasks its prompt is idle.
    let status = entry
        .summary
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let background_tasks = entry
        .summary
        .get("backgroundTasks")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let pending_prompt = entry
        .summary
        .get("pendingPrompt")
        .map(|v| !v.is_null())
        .unwrap_or(false);
    let attention = entry
        .summary
        .get("attention")
        .map(|v| !v.is_null())
        .unwrap_or(false);
    let idle = status == "READY" || background_tasks > 0;
    if !idle || pending_prompt || attention {
        return AppError::new(
            409,
            "MODEL_SWITCH_BUSY",
            "Model can only be changed while the session is idle.",
        )
        .into_response();
    }
    if let Err(err) = send_to_tmux_pane(&target, &format!("/model {raw_model}")).await {
        return err.into_response();
    }
    let key = generation_model_key(&id, &target.process);
    {
        let mut switched = state.switched_models.lock().unwrap();
        switched.insert(key, (raw_model.clone(), now_ms()));
        while switched.len() > MAX_SWITCHED_MODELS {
            // Drop the oldest recorded switch (insertion-order eviction in the
            // original; the recorded timestamp is the insertion time here).
            if let Some(oldest) = switched
                .iter()
                .min_by_key(|(_, (_, at))| *at)
                .map(|(k, _)| k.clone())
            {
                switched.remove(&oldest);
            } else {
                break;
            }
        }
    }
    let fresh_screen = capture_tmux_pane(&target).await.unwrap_or_default();
    broadcast_session_updated(&state, &id);
    json_response(
        StatusCode::OK,
        &json!({ "ok": true, "model": raw_model, "cliOutput": fresh_screen }),
    )
}

fn validation_error() -> AppError {
    AppError::new(
        400,
        "INVALID_PROMPT_INPUT",
        "promptId and choices (option numbers, 0 = cancel) are required.",
    )
}

/// Option numbers chosen on the phone: 1-based, 0 alone means cancel.
fn parse_choices(value: Option<&Value>) -> Option<Vec<i64>> {
    let items = value?.as_array()?;
    if items.is_empty() || items.len() > 32 {
        return None;
    }
    let mut choices = Vec::with_capacity(items.len());
    for item in items {
        let n = item.as_i64()?;
        if !(0..=64).contains(&n) {
            return None;
        }
        choices.push(n);
    }
    if choices.contains(&0) && choices.len() > 1 {
        return None;
    }
    choices.sort_unstable();
    choices.dedup();
    Some(choices)
}

pub async fn session_prompt(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    let parsed = match parse_json_object(&body) {
        Ok(m) => m,
        Err(err) => return err.into_response(),
    };
    let prompt_id = parsed
        .get("promptId")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let choices = match parse_choices(parsed.get("choices")) {
        Some(c) if !prompt_id.is_empty() => c,
        _ => return validation_error().into_response(),
    };
    let identity = match crate::tmux::read_tmux_pane_identity(parsed.get("tmux")) {
        Ok(t) => t,
        Err(e) => return e.into_response(),
    };
    let _lease = match crate::tmux::coordinate(&identity).await {
        Ok(g) => g,
        Err(e) => return e.into_response(),
    };
    let target = match verify_conversation(&id, &parsed).await {
        Ok(t) => t,
        Err(err) => return err.into_response(),
    };
    let outcome = match state
        .approvals
        .submit(&target, &prompt_id, &choices, || {
            crate::capabilities::Capability::Approval.enabled()
                && require_auth(&state, &headers).is_ok()
        })
        .await
    {
        Ok(v) => v,
        Err(err) => return err.into_response(),
    };
    let fresh_screen = capture_tmux_pane(&target).await.unwrap_or_default();
    broadcast_session_updated(&state, &id);
    json_response(
        StatusCode::OK,
        &json!({
            "ok": true,
            "action": outcome.get("action").cloned().unwrap_or(Value::Null),
            "cliOutput": fresh_screen
        }),
    )
}

pub async fn session_prompt_custom(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    let parsed = match parse_json_object(&body) {
        Ok(m) => m,
        Err(err) => return err.into_response(),
    };
    let prompt_id = parsed
        .get("promptId")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let message = parsed
        .get("message")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if prompt_id.is_empty() || message.trim().is_empty() {
        return AppError::new(
            400,
            "INVALID_PROMPT_INPUT",
            "promptId and message are required.",
        )
        .into_response();
    }
    // A text field cannot be proven to remain focused after selecting a custom option.
    let _ = id;
    AppError::new(
        409,
        "MANUAL_INPUT_REQUIRED",
        "Confirm custom text in the original terminal.",
    )
    .into_response()
}

pub async fn session_input(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    let parsed = match parse_json_object(&body) {
        Ok(m) => m,
        Err(err) => return err.into_response(),
    };
    let invalid = || {
        AppError::new(
            400,
            "INVALID_TMUX_RAW_INPUT",
            "Send text and/or up to 32 known keys.",
        )
    };
    let text = match parsed.get("text") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            if s.chars().count() > MAX_RAW_TEXT {
                return invalid().into_response();
            }
            if s.is_empty() {
                None
            } else {
                Some(s.clone())
            }
        }
        Some(_) => return invalid().into_response(),
    };
    let mut keys = Vec::new();
    if let Some(raw_keys) = parsed.get("keys") {
        match raw_keys {
            Value::Null => {}
            Value::Array(items) => {
                if items.len() > MAX_RAW_KEYS {
                    return invalid().into_response();
                }
                for item in items {
                    let Some(name) = item.as_str() else {
                        return invalid().into_response();
                    };
                    if raw_key_token(name).is_none() {
                        return invalid().into_response();
                    }
                    keys.push(name.to_string());
                }
            }
            _ => return invalid().into_response(),
        }
    }
    if text.is_none() && keys.is_empty() {
        return invalid().into_response();
    }
    let identity = match crate::tmux::read_tmux_pane_identity(parsed.get("tmux")) {
        Ok(t) => t,
        Err(e) => return e.into_response(),
    };
    let _lease = match crate::tmux::coordinate(&identity).await {
        Ok(g) => g,
        Err(e) => return e.into_response(),
    };
    let target = match resolve_target(&id, &parsed).await {
        Ok(t) => t,
        Err(err) => return err.into_response(),
    };
    if let Err(err) = send_tmux_raw_input(&target, text.as_deref(), &keys).await {
        return err.into_response();
    }
    json_response(StatusCode::OK, &json!({ "ok": true }))
}

pub async fn session_alias(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    let parsed = match parse_json_object(&body) {
        Ok(m) => m,
        Err(err) => return err.into_response(),
    };
    let identity = match crate::tmux::read_tmux_pane_identity(parsed.get("tmux")) {
        Ok(t) => t,
        Err(e) => return e.into_response(),
    };
    let _lease = match crate::tmux::coordinate(&identity).await {
        Ok(g) => g,
        Err(e) => return e.into_response(),
    };
    let target = match resolve_target(&id, &parsed).await {
        Ok(t) => t,
        Err(err) => return err.into_response(),
    };
    let sync = parsed
        .get("syncTmuxSessionName")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    match set_tmux_pane_alias(&target, parsed.get("alias"), sync).await {
        Ok(value) => {
            broadcast_session_updated(&state, &id);
            let mut response = Map::new();
            response.insert("ok".into(), json!(true));
            if let Some(obj) = value.as_object() {
                for (k, v) in obj {
                    response.insert(k.clone(), v.clone());
                }
            }
            json_response(StatusCode::OK, &Value::Object(response))
        }
        Err(err) => err.into_response(),
    }
}

pub async fn session_close(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    let parsed = match parse_json_object(&body) {
        Ok(m) => m,
        Err(err) => return err.into_response(),
    };
    let mode = parsed.get("mode").and_then(|v| v.as_str()).unwrap_or("");
    if !matches!(mode, "stop-agent" | "kill-pane" | "kill-session") {
        return AppError::new(
            400,
            "INVALID_CLOSE_MODE",
            "mode must be one of stop-agent, kill-pane, or kill-session.",
        )
        .into_response();
    }
    let identity = match crate::tmux::read_tmux_pane_identity(parsed.get("tmux")) {
        Ok(t) => t,
        Err(e) => return e.into_response(),
    };
    let _lease = match crate::tmux::coordinate(&identity).await {
        Ok(g) => g,
        Err(e) => return e.into_response(),
    };
    let target = match resolve_target(&id, &parsed).await {
        Ok(t) => t,
        Err(err) => return err.into_response(),
    };
    if parsed.get("confirmedMode").and_then(Value::as_str) != Some(mode) {
        return validation_error().into_response();
    }
    let allow_other_panes = false;
    let result = match mode {
        "stop-agent" => stop_agent_process_in_pane(&target).await,
        "kill-pane" => kill_tmux_pane(&target).await,
        _ => kill_tmux_session(&target, allow_other_panes).await,
    };
    if let Err(err) = result {
        return err.into_response();
    }
    broadcast_session_updated(&state, &id);
    json_response(StatusCode::OK, &json!({ "ok": true, "mode": mode }))
}
