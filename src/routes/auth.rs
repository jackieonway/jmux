// SPDX-License-Identifier: MIT
//! `/api/auth/*`: Passkey (WebAuthn) pairing, login, device and session
//! management, plus the permanently retired password endpoints.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::Response;
use serde_json::{json, Value};

use crate::auth::{
    auth_status_json, generate_token, get_authenticated_session, get_request_token, require_auth,
};
use crate::config::PRODUCT_NAME;
use crate::db::{hash_pairing_code, DEFAULT_CHALLENGE_TTL_MS};
use crate::errors::AppError;
use crate::routes::{json_with_cookie, parse_json_object, query_params, query_string, ClientMeta};
use crate::security::extract_real_client_ip;
use crate::state::{build_auth_cookie, clear_auth_cookie, AppState};
use crate::util::{b64url_decode, json_response, now_ms, random_b64url};
use crate::webauthn::{
    authentication_options, infer_device_name_from_user_agent, registration_options,
    resolve_relying_party_context, verify_authentication, verify_registration,
};

fn rate_limit(
    state: &AppState,
    meta: &ClientMeta,
    headers: &HeaderMap,
) -> Result<String, Response> {
    let trust = state.proxy_trust();
    let ip = extract_real_client_ip(meta.remote_address.as_deref(), headers, &trust);
    let verdict = state.auth_limiter.check_and_record_request(&ip);
    if !verdict.allowed {
        let retry = verdict.retry_after_seconds.max(1);
        let body = json!({
            "error": "Too many authentication attempts. Try again later.",
            "retryAfterSeconds": retry
        });
        let mut response = json_response(StatusCode::TOO_MANY_REQUESTS, &body);
        if let Ok(value) = retry.to_string().parse() {
            response
                .headers_mut()
                .insert(axum::http::header::RETRY_AFTER, value);
        }
        return Err(response);
    }
    Ok(ip)
}

fn extract_challenge(response: &Value) -> Option<String> {
    let b64 = response
        .pointer("/response/clientDataJSON")
        .and_then(|v| v.as_str())?;
    let bytes = b64url_decode(b64).ok()?;
    let parsed: Value = serde_json::from_slice(&bytes).ok()?;
    parsed
        .get("challenge")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

pub async fn status(
    State(state): State<Arc<AppState>>,
    Extension(meta): Extension<ClientMeta>,
    headers: HeaderMap,
) -> Response {
    let trust = state.proxy_trust();
    let rp = resolve_relying_party_context(&headers, meta.remote_address.as_deref(), &trust);
    let session =
        get_request_token(&headers).and_then(|token| get_authenticated_session(&state, &token));
    let body = auth_status_json(
        &state,
        session.as_ref(),
        &rp.rp_id,
        &rp.expected_origin,
        rp.env_configured,
    );
    json_response(StatusCode::OK, &body)
}

pub async fn pair_verify(
    State(state): State<Arc<AppState>>,
    Extension(meta): Extension<ClientMeta>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let ip = match rate_limit(&state, &meta, &headers) {
        Ok(v) => v,
        Err(resp) => return resp,
    };
    let params = query_params(&uri);
    let code = query_string(&params, "code").unwrap_or_default();
    let check = state.db.verify_pairing_code(&code, now_ms());
    if check.valid {
        // The original pair/verify only records failures; it never clears them.
        return json_response(
            StatusCode::OK,
            &json!({ "valid": true, "expiresAt": check.expires_at }),
        );
    }
    state.auth_limiter.record_failure(&ip);
    let reason = check.reason.unwrap_or("invalid");
    let message = "Pairing code is invalid or expired.";
    json_response(
        StatusCode::FORBIDDEN,
        &json!({ "valid": false, "reason": reason, "error": message }),
    )
}

pub async fn register_options(
    State(state): State<Arc<AppState>>,
    Extension(meta): Extension<ClientMeta>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let ip = match rate_limit(&state, &meta, &headers) {
        Ok(v) => v,
        Err(resp) => return resp,
    };
    let parsed = match parse_json_object(&body) {
        Ok(map) => map,
        Err(err) => return err.into_response(),
    };
    let code = parsed
        .get("code")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if code.is_empty() {
        state.auth_limiter.record_failure(&ip);
        return AppError::new(
            403,
            "REGISTRATION_DISABLED",
            "Public registration is disabled. Scan a `jmux pair` QR code first.",
        )
        .into_response();
    }
    let check = state.db.verify_pairing_code(&code, now_ms());
    if !check.valid {
        state.auth_limiter.record_failure(&ip);
        return AppError::bare(403, "Invalid, expired, or already-used pairing code.")
            .into_response();
    }
    let trust = state.proxy_trust();
    let rp = resolve_relying_party_context(&headers, meta.remote_address.as_deref(), &trust);
    let owner = state.db.ensure_owner_user();
    let existing: Vec<(String, Vec<String>)> = state
        .db
        .list_credentials()
        .into_iter()
        .map(|c| (c.id, c.transports))
        .collect();
    let challenge = random_b64url(32);
    state.db.save_challenge(
        &challenge,
        "register",
        check.token_hash.as_deref(),
        DEFAULT_CHALLENGE_TTL_MS,
    );
    let options = registration_options(&rp.rp_id, &rp.rp_name, owner.id, &existing, &challenge);
    // Success does not reset failure counts in the original limiter wiring.
    json_response(StatusCode::OK, &json!({ "options": options }))
}

pub async fn register_verify(
    State(state): State<Arc<AppState>>,
    Extension(meta): Extension<ClientMeta>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let ip = match rate_limit(&state, &meta, &headers) {
        Ok(v) => v,
        Err(resp) => return resp,
    };
    let parsed = match parse_json_object(&body) {
        Ok(map) => map,
        Err(err) => return err.into_response(),
    };
    let code = parsed
        .get("code")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let response_value = match parsed.get("response") {
        Some(v) if v.is_object() => v.clone(),
        _ => {
            state.auth_limiter.record_failure(&ip);
            return AppError::bare(
                400,
                "Pairing code and WebAuthn attestation response are required.",
            )
            .into_response();
        }
    };
    if code.is_empty() {
        state.auth_limiter.record_failure(&ip);
        return AppError::bare(
            400,
            "Pairing code and WebAuthn attestation response are required.",
        )
        .into_response();
    }
    let check = state.db.verify_pairing_code(&code, now_ms());
    if !check.valid {
        state.auth_limiter.record_failure(&ip);
        // Same terminal error the original surfaces from the pairing burn.
        return AppError::bare(403, "Invalid, expired, or already-used pairing code.")
            .into_response();
    }
    let Some(challenge) = extract_challenge(&response_value) else {
        state.auth_limiter.record_failure(&ip);
        return AppError::bare(400, "Malformed WebAuthn registration response.").into_response();
    };
    let Some(consumed) = state.db.consume_challenge(&challenge, "register", now_ms()) else {
        state.auth_limiter.record_failure(&ip);
        return AppError::bare(400, "Registration challenge expired or already used.")
            .into_response();
    };
    let expected_hash = hash_pairing_code(&code);
    if consumed.pairing_token_hash.as_deref() != Some(expected_hash.as_str()) {
        state.auth_limiter.record_failure(&ip);
        return AppError::bare(403, "Challenge does not match the active pairing code.")
            .into_response();
    }
    let trust = state.proxy_trust();
    let rp = resolve_relying_party_context(&headers, meta.remote_address.as_deref(), &trust);
    let verified =
        match verify_registration(&response_value, &challenge, &rp.expected_origin, &rp.rp_id) {
            Ok(v) => v,
            Err((status, message)) => {
                state.auth_limiter.record_failure(&ip);
                return AppError::bare(status, &message).into_response();
            }
        };
    let device_name = parsed
        .get("deviceName")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            infer_device_name_from_user_agent(
                headers.get("user-agent").and_then(|v| v.to_str().ok()),
            )
        });
    let credential = match state.db.consume_pairing_token_and_create_credential(
        &code,
        &verified.id,
        &verified.public_key,
        verified.counter,
        &device_name,
        &verified.transports,
    ) {
        Ok(c) => c,
        Err(message) => {
            state.auth_limiter.record_failure(&ip);
            return AppError::bare(403, &message).into_response();
        }
    };
    let owner = state.db.ensure_owner_user();
    state.db.update_last_login(owner.id);
    let token = generate_token(&state, &owner, Some(credential.id.clone()));
    let max_age = state.session_max_age_seconds();
    let cookie = build_auth_cookie(
        &token,
        max_age,
        meta.remote_address.as_deref(),
        &headers,
        &trust,
    );
    state.auth_limiter.clear_failures(&ip);
    let response = json_response(
        StatusCode::OK,
        &json!({
            "success": true,
            "user": { "id": owner.id, "username": owner.username },
            "device": {
                "id": credential.id,
                "deviceName": credential.device_name,
                "createdAt": credential.created_at,
            }
        }),
    );
    json_with_cookie(response, Some(cookie))
}

pub async fn login_options(
    State(state): State<Arc<AppState>>,
    Extension(meta): Extension<ClientMeta>,
    headers: HeaderMap,
) -> Response {
    if let Err(resp) = rate_limit(&state, &meta, &headers) {
        return resp;
    }
    let credentials = state.db.list_credentials();
    if credentials.is_empty() {
        return AppError::bare(
            StatusCode::CONFLICT.as_u16(),
            "No Passkey device is paired yet. Run `jmux pair` on your host terminal.",
        )
        .into_response();
    }
    let trust = state.proxy_trust();
    let rp = resolve_relying_party_context(&headers, meta.remote_address.as_deref(), &trust);
    let challenge = random_b64url(32);
    state
        .db
        .save_challenge(&challenge, "login", None, DEFAULT_CHALLENGE_TTL_MS);
    let pairs: Vec<(String, Vec<String>)> = credentials
        .iter()
        .map(|c| (c.id.clone(), c.transports.clone()))
        .collect();
    let options = authentication_options(&rp.rp_id, &pairs, &challenge);
    // Success does not reset failure counts in the original limiter wiring.
    json_response(StatusCode::OK, &json!({ "options": options }))
}

pub async fn login_verify(
    State(state): State<Arc<AppState>>,
    Extension(meta): Extension<ClientMeta>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let ip = match rate_limit(&state, &meta, &headers) {
        Ok(v) => v,
        Err(resp) => return resp,
    };
    let parsed = match parse_json_object(&body) {
        Ok(map) => map,
        Err(err) => return err.into_response(),
    };
    let response_value = match parsed.get("response") {
        Some(v) if v.is_object() => v.clone(),
        _ => {
            state.auth_limiter.record_failure(&ip);
            return AppError::bare(400, "WebAuthn assertion response is required.").into_response();
        }
    };
    let Some(challenge) = extract_challenge(&response_value) else {
        state.auth_limiter.record_failure(&ip);
        return AppError::bare(400, "Malformed WebAuthn authentication response.").into_response();
    };
    if state
        .db
        .consume_challenge(&challenge, "login", now_ms())
        .is_none()
    {
        state.auth_limiter.record_failure(&ip);
        return AppError::bare(400, "Authentication challenge expired or already used.")
            .into_response();
    }
    let credential_id = response_value
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let Some(credential) = state.db.get_credential_by_id(credential_id) else {
        state.auth_limiter.record_failure(&ip);
        return AppError::bare(401, "Passkey credential is unknown or has been revoked.")
            .into_response();
    };
    let trust = state.proxy_trust();
    let rp = resolve_relying_party_context(&headers, meta.remote_address.as_deref(), &trust);
    let verified = match verify_authentication(
        &response_value,
        &challenge,
        &rp.expected_origin,
        &rp.rp_id,
        &credential.public_key,
        credential.counter,
    ) {
        Ok(v) => v,
        Err((status, message)) => {
            state.auth_limiter.record_failure(&ip);
            return AppError::bare(status, &message).into_response();
        }
    };
    let now = now_ms();
    state
        .db
        .update_credential_counter(&credential.id, verified.new_counter, now);
    state.db.update_last_login(state.db.ensure_owner_user().id);
    let owner = state.db.ensure_owner_user();
    let token = generate_token(&state, &owner, Some(credential.id.clone()));
    let max_age = state.session_max_age_seconds();
    let cookie = build_auth_cookie(
        &token,
        max_age,
        meta.remote_address.as_deref(),
        &headers,
        &trust,
    );
    state.auth_limiter.clear_failures(&ip);
    let response = json_response(
        StatusCode::OK,
        &json!({
            "success": true,
            "user": { "id": owner.id, "username": owner.username },
            "device": {
                "id": credential.id,
                "deviceName": credential.device_name,
                "counter": verified.new_counter,
            }
        }),
    );
    json_with_cookie(response, Some(cookie))
}

pub async fn legacy_removed() -> Response {
    json_response(
        StatusCode::GONE,
        &json!({ "error": format!("Password authentication has been permanently removed in {PRODUCT_NAME}. Use WebAuthn Passkey (`jmux pair`).") }),
    )
}

pub async fn list_devices(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    let devices: Vec<Value> = state
        .db
        .list_credentials()
        .iter()
        .map(|c| c.public_json())
        .collect();
    json_response(StatusCode::OK, &json!({ "devices": devices }))
}

pub async fn delete_device(
    State(state): State<Arc<AppState>>,
    Extension(meta): Extension<ClientMeta>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let _guard = state.connections.admission.write().unwrap();
    let revoked = match state.db.revoke_credential(&id) {
        Ok(Some(credential)) => credential,
        Ok(None) => {
            return AppError::new(404, "PASSKEY_NOT_FOUND", "Passkey credential not found.")
                .into_response()
        }
        Err(message) => return AppError::bare(400, &message).into_response(),
    };
    let remaining = state.db.list_credentials().len();
    state.connections.invalidate();
    let session_revoked =
        remaining == 0 || session.credential_id.as_deref() == Some(revoked.id.as_str());
    let mut cookie = None;
    if session_revoked {
        let trust = state.proxy_trust();
        cookie = Some(clear_auth_cookie(
            meta.remote_address.as_deref(),
            &headers,
            &trust,
        ));
    }
    let response = json_response(
        StatusCode::OK,
        &json!({
            "success": true,
            "revoked": revoked.public_json(),
            "remainingCount": remaining,
            "sessionRevoked": session_revoked
        }),
    );
    json_with_cookie(response, cookie)
}

pub async fn current_user(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    // The original returns the full public user row (no password hash).
    let user = state
        .db
        .get_user_public_row(session.user.id)
        .map(|row| serde_json::to_value(&row).unwrap_or_default())
        .unwrap_or_else(|| json!({ "id": session.user.id, "username": session.user.username }));
    json_response(
        StatusCode::OK,
        &json!({
            "user": user,
            "credentialId": session.credential_id
        }),
    )
}

pub async fn logout(
    State(state): State<Arc<AppState>>,
    Extension(meta): Extension<ClientMeta>,
    headers: HeaderMap,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let _guard = state.connections.admission.write().unwrap();
    if !state
        .db
        .logout_device(session.user.id, session.credential_id.as_deref())
    {
        return AppError::bare(503, "Cannot invalidate session").into_response();
    }
    state.connections.invalidate();
    let trust = state.proxy_trust();
    let cookie = clear_auth_cookie(meta.remote_address.as_deref(), &headers, &trust);
    let response = json_response(
        StatusCode::OK,
        &json!({ "success": true, "message": "Logged out successfully" }),
    );
    json_with_cookie(response, Some(cookie))
}
