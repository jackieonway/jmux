// SPDX-License-Identifier: MIT
//! Session authentication over JWT cookie/Bearer tokens.

use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::json;

use crate::config::AUTH_COOKIE_NAME;
use crate::db::User;
use crate::jwt;
use crate::state::AppState;
use crate::util::{error_only_json, now_ms, parse_cookie_header};

#[derive(Debug, Clone)]
pub struct Session {
    pub user: User,
    pub credential_id: Option<String>,
    pub expires_at_seconds: i64,
    pub version: i64,
}

pub fn get_bearer_token(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get("authorization")?.to_str().ok()?.trim();
    let rest = raw
        .strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))?;
    let token = rest.trim();
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

pub fn get_request_token(headers: &HeaderMap) -> Option<String> {
    if let Some(token) = get_bearer_token(headers) {
        return Some(token);
    }
    let cookie_header = headers.get("cookie").and_then(|v| v.to_str().ok());
    parse_cookie_header(cookie_header)
        .get(AUTH_COOKIE_NAME)
        .cloned()
        .filter(|v| !v.is_empty())
}

pub fn get_authenticated_session(state: &AppState, token: &str) -> Option<Session> {
    #[cfg(windows)]
    if state.paused() {
        return None;
    }
    let claims = jwt::decode_verify(token, &state.jwt_secret).ok()?;
    let user = state.db.get_user_by_id(claims.user_id)?;
    let current_version = state
        .db
        .session_version(user.id, claims.credential_id.as_deref())?;
    let token_version = claims.token_version;
    if token_version < 0 || token_version != current_version {
        return None;
    }
    Some(Session {
        version: token_version,
        user,
        credential_id: claims.credential_id,
        expires_at_seconds: claims.exp,
    })
}

/// Returns the authenticated session or the canonical 401 response.
pub fn require_auth(state: &AppState, headers: &HeaderMap) -> Result<Session, Response> {
    let Some(token) = get_request_token(headers) else {
        return Err(error_only_json(
            StatusCode::UNAUTHORIZED,
            "Authentication required. Sign in with Passkey.",
        ));
    };
    match get_authenticated_session(state, &token) {
        Some(session) => Ok(session),
        None => {
            // Distinguish malformed tokens from expired/revoked ones.
            match jwt::decode_verify(&token, &state.jwt_secret) {
                Ok(_) => Err(error_only_json(
                    StatusCode::UNAUTHORIZED,
                    "Session expired or revoked. Sign in with Passkey.",
                )),
                Err(_) => Err(error_only_json(
                    StatusCode::UNAUTHORIZED,
                    "Invalid or expired Passkey session.",
                )),
            }
        }
    }
}

pub fn generate_token(state: &AppState, user: &User, credential_id: Option<String>) -> String {
    let version = state
        .db
        .session_version(user.id, credential_id.as_deref())
        .unwrap_or(-1);
    let max_age = state.session_max_age_seconds();
    jwt::sign_token(
        user.id,
        &user.username,
        credential_id,
        version,
        max_age,
        &state.jwt_secret,
    )
}

pub fn maybe_slide_cookie(
    state: &AppState,
    headers: &HeaderMap,
    session: &Session,
    token: &str,
) -> Option<String> {
    let cookie_header = headers.get("cookie").and_then(|v| v.to_str().ok());
    let cookie_token = parse_cookie_header(cookie_header)
        .get(AUTH_COOKIE_NAME)
        .cloned();
    if cookie_token.as_deref() != Some(token) {
        return None;
    }
    let max_age = state.session_max_age_seconds();
    if jwt::should_slide_session(session.expires_at_seconds, max_age, now_ms()) {
        Some(jwt::sign_token(
            session.user.id,
            &session.user.username,
            session.credential_id.clone(),
            session.version,
            max_age,
            &state.jwt_secret,
        ))
    } else {
        None
    }
}

pub fn auth_status_json(
    state: &AppState,
    session: Option<&Session>,
    rp_id: &str,
    origin: &str,
    env_configured: bool,
) -> serde_json::Value {
    let devices = state.db.list_credentials();
    let stored_locale = session.and_then(|s| state.db.get_stored_locale(s.user.id));
    let locale = session.map(|s| state.db.get_locale(s.user.id));
    json!({
        "authMode": "passkey",
        "rpId": rp_id,
        "publicOrigin": origin,
        "envConfigured": env_configured,
        "hasBoundDevices": !devices.is_empty(),
        "deviceCount": devices.len(),
        "isAuthenticated": session.is_some(),
        "user": session.map(|s| json!({ "id": s.user.id, "username": s.user.username })),
        "locale": locale,
        "localeConfigured": stored_locale.is_some(),
    })
}
