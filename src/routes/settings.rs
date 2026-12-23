// SPDX-License-Identifier: MIT
//! `/api/settings/*`: access identity, locale, notification preferences,
//! completion-notification targets and Web Push subscriptions.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::auth::require_auth;
use crate::errors::AppError;
use crate::routes::{parse_json_body, parse_json_object};
use crate::state::AppState;
use crate::tmux::{discover_sessions, ExternalCliSession};
use crate::util::{b64url_decode, b64url_encode, json_response};

const TEST_PUSH_COOLDOWN_MS: i64 = 3000;

fn bounded_string(value: Option<&Value>, max: usize) -> Option<String> {
    let s = value?.as_str()?;
    if s.is_empty() || s.chars().count() > max {
        None
    } else {
        Some(s.to_string())
    }
}

fn valid_push_endpoint(endpoint: &str) -> bool {
    if endpoint.is_empty() || endpoint.len() > 2048 {
        return false;
    }
    let Some((scheme, rest)) = endpoint.split_once("://") else {
        return false;
    };
    if rest.contains('@') || rest.is_empty() {
        return false;
    }
    match scheme {
        "https" => true,
        "http" => rest
            .split('/')
            .next()
            .map(|h| h == "localhost" || h.starts_with("localhost:"))
            .unwrap_or(false),
        _ => false,
    }
}

fn valid_base64url_key(key: &str) -> bool {
    if key.is_empty()
        || key.len() > 512
        || !key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return false;
    }
    match b64url_decode(key) {
        Ok(bytes) => !bytes.is_empty() && b64url_encode(&bytes) == key,
        Err(_) => false,
    }
}

fn parse_push_subscription(body: &Map<String, Value>) -> Option<(String, String, String)> {
    let endpoint = body.get("endpoint")?.as_str()?;
    if !valid_push_endpoint(endpoint) {
        return None;
    }
    let keys = body.get("keys")?.as_object()?;
    let p256dh = keys.get("p256dh")?.as_str()?;
    let auth = keys.get("auth")?.as_str()?;
    if !valid_base64url_key(p256dh) || !valid_base64url_key(auth) {
        return None;
    }
    Some((endpoint.to_string(), p256dh.to_string(), auth.to_string()))
}

fn device_state(state: &AppState, user_id: i64, endpoint: Option<&str>) -> Value {
    let endpoint = endpoint.unwrap_or("");
    let registered = !endpoint.is_empty()
        && state
            .db
            .push_subscription_endpoints(user_id)
            .iter()
            .any(|e| e == endpoint);
    let setup_required = state.db.is_completion_web_push_setup_required(user_id);
    let reason = if registered {
        Value::Null
    } else if !endpoint.is_empty() {
        json!("endpoint_not_registered")
    } else {
        json!("device_endpoint_missing")
    };
    json!({
        "supported": true,
        "registered": registered,
        "setupRequired": setup_required,
        "reason": reason
    })
}

pub async fn access(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let username = session.user.username;
    json_response(
        StatusCode::OK,
        &json!({
            "authMode": "passkey",
            "canManage": true,
            "currentIdentity": username,
            "role": "owner",
            "owner": username,
            "users": []
        }),
    )
}

pub async fn get_locale(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let stored = state.db.get_stored_locale(session.user.id);
    json_response(
        StatusCode::OK,
        &json!({
            "locale": state.db.get_locale(session.user.id),
            "configured": stored.is_some()
        }),
    )
}

pub async fn put_locale(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let parsed = match parse_json_body(&body) {
        Ok(v) => v,
        Err(err) => return err.into_response(),
    };
    let locale = parsed.get("locale").and_then(|v| v.as_str()).unwrap_or("");
    if !matches!(locale, "en" | "zh") {
        return AppError::new(400, "INVALID_LOCALE", "Invalid locale").into_response();
    }
    state.db.update_locale(session.user.id, locale);
    json_response(
        StatusCode::OK,
        &json!({ "success": true, "locale": locale }),
    )
}

pub async fn get_notification_preferences(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let preferences = state.db.get_preferences(session.user.id);
    json_response(
        StatusCode::OK,
        &json!({ "success": true, "preferences": preferences, "delivery":{"enabled":false,"sent":0} }),
    )
}

pub async fn put_notification_preferences(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let parsed = match parse_json_body(&body) {
        Ok(v) => v,
        Err(err) => return err.into_response(),
    };
    let preferences = state.db.merge_preferences(session.user.id, &parsed);
    if let Some(web_push) = parsed
        .pointer("/channels/webPush")
        .and_then(|v| v.as_bool())
    {
        state
            .db
            .set_web_push_consent(session.user.id, web_push, web_push);
    }
    json_response(
        StatusCode::OK,
        &json!({ "success": true, "preferences": preferences, "delivery":{"enabled":false,"sent":0} }),
    )
}

fn app_alias(provider: &str, session_id: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"app");
    hasher.update([0]);
    hasher.update(provider.as_bytes());
    hasher.update([0]);
    hasher.update(session_id.as_bytes());
    let hex: String = hasher
        .finalize()
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("app_{hex}")
}

fn external_alias(
    kind: &str,
    socket_path: &str,
    session_id: &str,
    window_id: &str,
    pane_id: &str,
    pid: i64,
    started: i64,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"external_generation");
    for part in [kind, socket_path, session_id, window_id, pane_id] {
        hasher.update([0]);
        hasher.update(part.as_bytes());
    }
    hasher.update([0]);
    hasher.update(pid.to_string());
    hasher.update([0]);
    hasher.update(started.to_string());
    let hex: String = hasher
        .finalize()
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("ext_{hex}")
}

fn external_descriptor_valid(session: &Value) -> bool {
    let Some(obj) = session.as_object() else {
        return false;
    };
    let kind_ok = bounded_string(obj.get("kind"), 32).is_some();
    let tmux = obj.get("tmux").and_then(|v| v.as_object());
    let tmux_ok = tmux
        .map(|t| {
            bounded_string(t.get("socketPath"), 1024).is_some()
                && bounded_string(t.get("sessionId"), 512).is_some()
                && bounded_string(t.get("windowId"), 128).is_some()
                && bounded_string(t.get("paneId"), 128).is_some()
        })
        .unwrap_or(false);
    let pid_ok = obj
        .get("agentPid")
        .and_then(|v| v.as_i64())
        .map(|v| v > 0)
        .unwrap_or(false);
    let started_ok = obj
        .get("startedAtMs")
        .and_then(|v| v.as_f64())
        .map(|v| v.is_finite() && v > 0.0)
        .unwrap_or(false);
    kind_ok && tmux_ok && pid_ok && started_ok
}

fn descriptor_alias_for_session(session: &ExternalCliSession) -> String {
    external_alias(
        &session.kind,
        &session.tmux.socket_path,
        &session.tmux.session_id,
        &session.tmux.window_id,
        &session.tmux.pane_id,
        session.agent_pid.unwrap_or(0),
        session.started_at_ms.unwrap_or(0),
    )
}

fn descriptor_alias_from_value(session: &Value) -> String {
    let kind = session.get("kind").and_then(|v| v.as_str()).unwrap_or("");
    let tmux = session.get("tmux").cloned().unwrap_or(Value::Null);
    external_alias(
        kind,
        tmux.get("socketPath")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
        tmux.get("sessionId").and_then(|v| v.as_str()).unwrap_or(""),
        tmux.get("windowId").and_then(|v| v.as_str()).unwrap_or(""),
        tmux.get("paneId").and_then(|v| v.as_str()).unwrap_or(""),
        session
            .get("agentPid")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        session
            .get("startedAtMs")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
    )
}

fn session_matches_descriptor(session: &ExternalCliSession, descriptor: &Value) -> bool {
    let Some(tmux) = descriptor.get("tmux") else {
        return false;
    };
    session.kind
        == descriptor
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or("")
        && session.tmux.socket_path
            == tmux
                .get("socketPath")
                .and_then(|v| v.as_str())
                .unwrap_or("")
        && session.tmux.session_id == tmux.get("sessionId").and_then(|v| v.as_str()).unwrap_or("")
        && session.tmux.window_id == tmux.get("windowId").and_then(|v| v.as_str()).unwrap_or("")
        && session.tmux.pane_id == tmux.get("paneId").and_then(|v| v.as_str()).unwrap_or("")
        && session.agent_pid == descriptor.get("agentPid").and_then(|v| v.as_i64())
        && session.started_at_ms == descriptor.get("startedAtMs").and_then(|v| v.as_i64())
}

pub async fn completion_notification_status(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let parsed = match parse_json_body(&body) {
        Ok(v) => v,
        Err(err) => return err.into_response(),
    };
    let body_obj = parsed.as_object().cloned().unwrap_or_default();
    let descriptors = match body_obj.get("descriptors") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) if items.len() <= 200 => items.clone(),
        Some(_) => {
            return AppError::bare(400, "descriptors must be an array of at most 200 items")
                .into_response();
        }
    };
    enum Requested {
        App {
            alias: String,
            provider: String,
            session_id: String,
        },
        External {
            alias: String,
            descriptor: Value,
        },
    }
    let mut requested: Vec<Requested> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut needs_external = false;
    for descriptor in &descriptors {
        let Some(obj) = descriptor.as_object() else {
            return AppError::bare(400, "Each descriptor must be an object").into_response();
        };
        let kind = obj.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        if kind == "app" {
            let provider = bounded_string(obj.get("provider"), 128);
            let session_id = bounded_string(obj.get("sessionId"), 512);
            if let (Some(provider), Some(session_id)) = (provider, session_id) {
                let alias = app_alias(&provider, &session_id);
                if seen.insert(alias.clone()) {
                    requested.push(Requested::App {
                        alias,
                        provider,
                        session_id,
                    });
                }
                continue;
            }
            return AppError::bare(400, "Invalid completion notification descriptor")
                .into_response();
        }
        if kind == "external_generation" {
            let session_value = obj.get("session").cloned().unwrap_or(Value::Null);
            if external_descriptor_valid(&session_value) {
                let alias = descriptor_alias_from_value(&session_value);
                needs_external = true;
                if seen.insert(alias.clone()) {
                    requested.push(Requested::External {
                        alias,
                        descriptor: session_value,
                    });
                }
                continue;
            }
            return AppError::bare(400, "Invalid completion notification descriptor")
                .into_response();
        }
        return AppError::bare(400, "Invalid completion notification descriptor").into_response();
    }

    let mut discovered: Vec<ExternalCliSession> = Vec::new();
    if needs_external {
        let discovery = discover_sessions().await;
        if !discovery.ok {
            return AppError::bare(503, "discovery_unavailable").into_response();
        }
        discovered = discovery.sessions;
    }

    let mut targets = Vec::new();
    for item in requested {
        match item {
            Requested::App {
                alias,
                provider,
                session_id,
            } => {
                let mut target = state
                    .db
                    .ensure_completion_target(session.user.id, &alias, false);
                if let Some(obj) = target.as_object_mut() {
                    obj.insert("kind".into(), json!("app"));
                    obj.insert("provider".into(), json!(provider));
                    obj.insert("sessionId".into(), json!(session_id));
                    obj.insert("mappingState".into(), json!("mapped"));
                }
                targets.push(target);
            }
            Requested::External { alias, descriptor } => {
                if let Some(found) = discovered
                    .iter()
                    .find(|s| session_matches_descriptor(s, &descriptor))
                {
                    let alias = descriptor_alias_for_session(found);
                    let mut target =
                        state
                            .db
                            .ensure_completion_target(session.user.id, &alias, false);
                    if let Some(obj) = target.as_object_mut() {
                        obj.insert("kind".into(), json!("external_generation"));
                        obj.insert("provider".into(), json!(found.kind));
                        obj.insert("mappingState".into(), json!("mapped"));
                        obj.insert(
                            "title".into(),
                            json!(crate::tmux::session_title(
                                found.tmux_name.as_deref(),
                                found.cwd.as_deref(),
                                &found.kind,
                                &found.tmux.pane_id,
                                found.alias.as_deref(),
                            )),
                        );
                    }
                    targets.push(target);
                } else {
                    targets.push(json!({
                        "alias": alias,
                        "mappingState": "none",
                        "reason": "not_found"
                    }));
                }
            }
        }
    }
    let device_endpoint = body_obj.get("deviceEndpoint").and_then(|v| v.as_str());
    json_response(
        StatusCode::OK,
        &json!({
            "globalPaused": state.db.completion_global_paused(session.user.id),
            "targets": targets,
            "device": device_state(&state, session.user.id, device_endpoint)
        }),
    )
}

pub async fn put_completion_notification(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let parsed = match parse_json_object(&body) {
        Ok(m) => m,
        Err(_) => {
            return AppError::bare(400, "Invalid completion notification mutation").into_response()
        }
    };
    let alias = match bounded_string(parsed.get("alias"), 1024) {
        Some(v) => v,
        None => {
            return AppError::bare(400, "Invalid completion notification mutation").into_response()
        }
    };
    let expected_revision = match parsed.get("expectedRevision").and_then(|v| v.as_i64()) {
        Some(v) if v >= 0 => v,
        _ => {
            return AppError::bare(400, "Invalid completion notification mutation").into_response()
        }
    };
    let mutation_id = match bounded_string(parsed.get("mutationId"), 128) {
        Some(v) => v,
        None => {
            return AppError::bare(400, "Invalid completion notification mutation").into_response()
        }
    };
    let watched = match parsed.get("watched").and_then(|v| v.as_bool()) {
        Some(v) => v,
        None => {
            return AppError::bare(400, "Invalid completion notification mutation").into_response()
        }
    };
    let device_endpoint = parsed
        .get("deviceEndpoint")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let global_paused = state.db.completion_global_paused(session.user.id);
    let device = device_state(&state, session.user.id, device_endpoint.as_deref());
    match state.db.set_completion_watch(
        session.user.id,
        &alias,
        watched,
        expected_revision,
        &mutation_id,
    ) {
        Err("not_found") => json_response(
            StatusCode::NOT_FOUND,
            &json!({ "error": "not_found", "target": Value::Null, "globalPaused": global_paused, "device": device }),
        ),
        Err(reason) => AppError::bare(400, reason).into_response(),
        Ok((conflict, new_revision, current)) => {
            if conflict {
                let current_target = state
                    .db
                    .get_completion_target(session.user.id, &alias)
                    .unwrap_or_else(
                        || json!({ "alias": alias, "watched": watched, "revision": new_revision }),
                    );
                return json_response(
                    StatusCode::CONFLICT,
                    &json!({
                        "error": "revision_conflict",
                        "target": current_target,
                        "globalPaused": state.db.completion_global_paused(session.user.id),
                        "device": device
                    }),
                );
            }
            let mut target = state
                .db
                .get_completion_target(session.user.id, &alias)
                .unwrap_or_else(
                    || json!({ "alias": alias, "watched": watched, "revision": new_revision }),
                );
            if let Some(obj) = target.as_object_mut() {
                obj.insert("revision".into(), json!(current.unwrap_or(new_revision)));
                obj.insert("watched".into(), json!(watched));
            }
            json_response(
                StatusCode::OK,
                &json!({
                    "target": target,
                    "globalPaused": state.db.completion_global_paused(session.user.id),
                    "device": device
                }),
            )
        }
    }
}

pub async fn vapid_public_key(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    let (public_key, _) = state.db.get_vapid_keys();
    json_response(StatusCode::OK, &json!({ "publicKey": public_key }))
}

fn push_subscribe_body(body: &Bytes) -> Result<Map<String, Value>, Response> {
    match parse_json_object(body) {
        Ok(map) => Ok(map),
        Err(_) => Err(AppError::new(
            400,
            "INVALID_PUSH_SUBSCRIPTION",
            "Invalid push subscription",
        )
        .into_response()),
    }
}

fn invalid_subscription() -> Response {
    AppError::new(
        400,
        "INVALID_PUSH_SUBSCRIPTION",
        "Invalid push subscription",
    )
    .into_response()
}

pub async fn push_subscribe(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let parsed = match push_subscribe_body(&body) {
        Ok(m) => m,
        Err(resp) => return resp,
    };
    let Some((endpoint, p256dh, auth)) = parse_push_subscription(&parsed) else {
        return invalid_subscription();
    };
    match state
        .db
        .create_push_subscription(session.user.id, &endpoint, &p256dh, &auth)
    {
        Ok(()) => {}
        Err("endpoint_owned_by_another_user") => {
            return AppError::bare(409, "endpoint_owned_by_another_user").into_response();
        }
        Err(_) => return AppError::bare(500, "Failed to save push subscription").into_response(),
    }
    let preferences = state.db.get_preferences(session.user.id);
    state.db.save_preferences(session.user.id, &{
        let mut prefs = preferences.clone();
        if let Some(channels) = prefs.get_mut("channels").and_then(|v| v.as_object_mut()) {
            channels.insert("webPush".into(), json!(true));
        }
        prefs
    });
    state.db.set_web_push_consent(session.user.id, true, true);
    json_response(
        StatusCode::OK,
        &json!({ "success": true, "device": device_state(&state, session.user.id, Some(&endpoint)) }),
    )
}

pub async fn push_register(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let parsed = match push_subscribe_body(&body) {
        Ok(m) => m,
        Err(resp) => return resp,
    };
    let Some((endpoint, p256dh, auth)) = parse_push_subscription(&parsed) else {
        return invalid_subscription();
    };
    match state
        .db
        .create_push_subscription(session.user.id, &endpoint, &p256dh, &auth)
    {
        Ok(()) => {}
        Err("endpoint_owned_by_another_user") => {
            return AppError::bare(409, "endpoint_owned_by_another_user").into_response();
        }
        Err(_) => {
            return AppError::bare(500, "Failed to register push subscription").into_response()
        }
    }
    json_response(
        StatusCode::OK,
        &json!({ "success": true, "device": device_state(&state, session.user.id, Some(&endpoint)) }),
    )
}

pub async fn push_unsubscribe(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let parsed = match push_subscribe_body(&body) {
        Ok(m) => m,
        Err(resp) => return resp,
    };
    let endpoint = parsed
        .get("endpoint")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if endpoint.is_empty() {
        return AppError::bare(400, "Missing endpoint").into_response();
    }
    state
        .db
        .delete_push_subscription_for_user(session.user.id, endpoint);
    json_response(
        StatusCode::OK,
        &json!({ "success": true, "device": device_state(&state, session.user.id, Some(endpoint)) }),
    )
}

pub async fn push_test(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    _body: Bytes,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    {
        let guard = state.push_last_test.lock().unwrap();
        if let Some(last) = guard.get(&session.user.id) {
            if now - *last < TEST_PUSH_COOLDOWN_MS {
                return AppError::new(
                    429,
                    "PUSH_TEST_RATE_LIMITED",
                    "Please wait a few seconds before sending another test notification.",
                )
                .into_response();
            }
        }
    }
    state
        .push_last_test
        .lock()
        .unwrap()
        .insert(session.user.id, now);
    let subscriptions = state.db.push_subscription_endpoints(session.user.id).len();
    if subscriptions == 0 {
        return AppError::new(
            400,
            "NO_PUSH_SUBSCRIPTIONS",
            "No push subscription is registered for this account.",
        )
        .into_response();
    }
    // Delivery is a no-op without an external push gateway in this build.
    json_response(
        StatusCode::OK,
        &json!({
            "success": false,
            "subscriptionCount": subscriptions,
            "sent": 0,
            "failed": 0, "skipped":subscriptions, "enabled":false
        }),
    )
}

pub async fn push_test_path(
    state: State<Arc<AppState>>,
    headers: HeaderMap,
    Path(_): Path<String>,
    body: Bytes,
) -> Response {
    push_test(state, headers, body).await
}
