// SPDX-License-Identifier: MIT
//! Compact HS256 session tokens. We intentionally avoid a JWT crate: the
//! format is fixed (HS256) and verification must stay constant-time.

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use crate::util::{b64url_decode, b64url_encode, constant_time_eq, now_ms};

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    #[serde(rename = "userId")]
    pub user_id: i64,
    pub username: String,
    #[serde(rename = "credentialId", default)]
    pub credential_id: Option<String>,
    #[serde(rename = "tokenVersion", default)]
    pub token_version: i64,
    pub iat: i64,
    pub exp: i64,
}

fn sign(signing_input: &str, secret: &[u8]) -> String {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(secret).expect("hmac accepts any key length");
    mac.update(signing_input.as_bytes());
    b64url_encode(&mac.finalize().into_bytes())
}

pub fn encode(claims: &Claims, secret: &[u8]) -> String {
    let header = b64url_encode(br#"{"alg":"HS256","typ":"JWT"}"#);
    let payload = b64url_encode(serde_json::to_string(claims).unwrap_or_default().as_bytes());
    let signing_input = format!("{header}.{payload}");
    let signature = sign(&signing_input, secret);
    format!("{signing_input}.{signature}")
}

pub fn sign_token(
    user_id: i64,
    username: &str,
    credential_id: Option<String>,
    token_version: i64,
    max_age_seconds: i64,
    secret: &[u8],
) -> String {
    let now = now_ms() / 1000;
    encode(
        &Claims {
            user_id,
            username: username.to_string(),
            credential_id,
            token_version,
            iat: now,
            exp: now + max_age_seconds,
        },
        secret,
    )
}

pub fn decode_verify(token: &str, secret: &[u8]) -> Result<Claims, String> {
    let mut parts = token.split('.');
    let header_b64 = parts.next().ok_or("malformed token")?;
    let payload_b64 = parts.next().ok_or("malformed token")?;
    let sig_b64 = parts.next().ok_or("malformed token")?;
    if parts.next().is_some() {
        return Err("malformed token".into());
    }
    let header_bytes = b64url_decode(header_b64)?;
    let header: serde_json::Value =
        serde_json::from_slice(&header_bytes).map_err(|_| "malformed header")?;
    if header.get("alg").and_then(|v| v.as_str()) != Some("HS256") {
        return Err("unsupported algorithm".into());
    }
    let signing_input = format!("{header_b64}.{payload_b64}");
    let expected = sign(&signing_input, secret);
    let expected_bytes = expected.as_bytes();
    let actual_bytes = sig_b64.as_bytes();
    if !constant_time_eq(expected_bytes, actual_bytes) {
        return Err("invalid signature".into());
    }
    let payload_bytes = b64url_decode(payload_b64)?;
    let claims: Claims = serde_json::from_slice(&payload_bytes).map_err(|_| "malformed payload")?;
    let now = now_ms() / 1000;
    if claims.exp <= now {
        return Err("token expired".into());
    }
    Ok(claims)
}

/// Resolves session lifetime days: integer in 1..=365 else default 30.
pub fn resolve_session_days(raw: Option<&str>) -> i64 {
    let Some(raw) = raw else { return 30 };
    let Ok(parsed) = raw.trim().parse::<f64>() else {
        return 30;
    };
    if !parsed.is_finite() {
        return 30;
    }
    let floored = parsed.floor() as i64;
    if (1..=365).contains(&floored) {
        floored
    } else {
        30
    }
}

pub fn should_slide_session(
    expires_at_seconds: i64,
    max_age_seconds: i64,
    now_ms_value: i64,
) -> bool {
    if expires_at_seconds <= 0 {
        return false;
    }
    let remaining_ms = expires_at_seconds * 1000 - now_ms_value;
    remaining_ms > 0 && remaining_ms < (max_age_seconds * 1000) / 2
}
