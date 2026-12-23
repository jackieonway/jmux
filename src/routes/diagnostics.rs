// SPDX-License-Identifier: MIT
//! `POST /api/jmux/diagnostics`: viewport diagnostics batch ingestion.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::Value;

use crate::auth::require_auth;
use crate::state::AppState;
use crate::util::no_content;

pub const BATCH_SIZE: usize = 32;
pub const RETENTION_MS: i64 = 7 * 86_400_000;
pub const FRAME_LIMITS: [usize; 7] = [17, 25, 34, 50, 100, 200, 500];
const PAGES: [&str; 8] = [
    "list",
    "codex",
    "session",
    "terminal",
    "codex-task",
    "new",
    "status",
    "settings",
];
const KINDS: [&str; 29] = [
    "expand",
    "collapse",
    "attachment",
    "skills",
    "models",
    "submit",
    "picker",
    "pointercancel",
    "route",
    "touch",
    "focusin",
    "focusout",
    "compositionstart",
    "compositionend",
    "hidden",
    "visible",
    "pageshow",
    "pagehide",
    "viewport",
    "settled",
    "mark",
    "frames",
    "stall",
    "read",
    "write",
    "slow",
    "overrun",
    "rebound",
    "oscillation",
];
const KINDS_EXTRA: [&str; 1] = ["resets"];
const METRICS: [&str; 29] = [
    "width",
    "screen",
    "inner",
    "visual",
    "offset",
    "scroll",
    "zoom",
    "reference",
    "stable",
    "touchPhase",
    "measured",
    "editing",
    "composer",
    "disabled",
    "keyboard",
    "fallback",
    "resets",
    "blocked",
    "frameTop",
    "frame",
    "bar",
    "inputTop",
    "input",
    "gap",
    "ms",
    "status",
    "width",
    "screen",
    "inner",
];
const BATCH_KEYS: [&str; 6] = ["device", "run", "version", "ios", "standalone", "events"];

fn bare_status(code: u16) -> Response {
    let status = StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_REQUEST);
    let mut response = axum::response::Response::new(axum::body::Body::empty());
    *response.status_mut() = status;
    response
}

fn is_uuid_v4(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    for (idx, b) in bytes.iter().enumerate() {
        match idx {
            8 | 13 | 18 | 23 => {
                if *b != b'-' {
                    return false;
                }
            }
            _ => {
                if !b.is_ascii_hexdigit() || b.is_ascii_uppercase() {
                    return false;
                }
            }
        }
    }
    bytes[14] == b'4' && matches!(bytes[19], b'8' | b'9' | b'a' | b'b')
}

fn valid_version(value: &str) -> bool {
    let parts: Vec<&str> = value.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 4 && p.chars().all(|c| c.is_ascii_digit()))
}

fn valid_ios(value: &str) -> bool {
    if value == "other" {
        return true;
    }
    let parts: Vec<&str> = value.split('.').collect();
    if !(parts.len() == 2 || parts.len() == 3) {
        return false;
    }
    parts
        .iter()
        .all(|p| !p.is_empty() && p.len() <= 3 && p.chars().all(|c| c.is_ascii_digit()))
}

fn valid_event(event: &Value) -> bool {
    let Some(obj) = event.as_object() else {
        return false;
    };
    let all_known = obj.keys().all(|k| {
        matches!(k.as_str(), "seq" | "at" | "kind" | "page" | "bins")
            || METRICS.contains(&k.as_str())
    });
    if !all_known {
        return false;
    }
    let positive = |key: &str| {
        obj.get(key)
            .and_then(|v| v.as_i64())
            .map(|v| v > 0)
            .unwrap_or(false)
    };
    if !positive("seq") || !positive("at") {
        return false;
    }
    let kind = obj.get("kind").and_then(|v| v.as_str()).unwrap_or("");
    let page = obj.get("page").and_then(|v| v.as_str()).unwrap_or("");
    if !KINDS.contains(&kind) && !KINDS_EXTRA.contains(&kind) {
        return false;
    }
    if !PAGES.contains(&page) {
        return false;
    }
    if kind == "frames" {
        let Some(bins) = obj.get("bins").and_then(|v| v.as_array()) else {
            return false;
        };
        if bins.len() != FRAME_LIMITS.len() + 1 {
            return false;
        }
        if !bins.iter().all(|n| {
            n.as_i64()
                .map(|v| (0..=100_000).contains(&v))
                .unwrap_or(false)
        }) {
            return false;
        }
    } else if obj.contains_key("bins") {
        return false;
    }
    METRICS.iter().all(|key| match obj.get(*key) {
        None => true,
        Some(Value::Number(n)) => n
            .as_f64()
            .map(|f| f.fract() == 0.0 && f.abs() <= 10_000_000.0)
            .unwrap_or(false),
        Some(_) => false,
    })
}

pub fn valid_batch(batch: &Value) -> bool {
    let Some(obj) = batch.as_object() else {
        return false;
    };
    if !obj.keys().all(|k| BATCH_KEYS.contains(&k.as_str())) {
        return false;
    }
    let device_ok = obj
        .get("device")
        .and_then(|v| v.as_str())
        .map(is_uuid_v4)
        .unwrap_or(false);
    let run_ok = obj
        .get("run")
        .and_then(|v| v.as_str())
        .map(is_uuid_v4)
        .unwrap_or(false);
    let version_ok = obj
        .get("version")
        .and_then(|v| v.as_str())
        .map(valid_version)
        .unwrap_or(false);
    let ios_ok = obj
        .get("ios")
        .and_then(|v| v.as_str())
        .map(valid_ios)
        .unwrap_or(false);
    let standalone_ok = obj
        .get("standalone")
        .map(|v| v.is_boolean())
        .unwrap_or(false);
    let events_ok = obj
        .get("events")
        .and_then(|v| v.as_array())
        .map(|items| {
            !items.is_empty()
                && items.len() <= BATCH_SIZE
                && items
                    .iter()
                    .all(|e| valid_event(e) && e.get("at").and_then(|v| v.as_i64()).is_some())
        })
        .unwrap_or(false);
    device_ok && run_ok && version_ok && ios_ok && standalone_ok && events_ok
}

pub async fn ingest(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err(resp) = require_auth(&state, &headers) {
        return resp;
    }
    if body.len() > 24 * 1024 {
        return bare_status(413);
    }
    let Ok(parsed) = serde_json::from_slice::<Value>(&body) else {
        return bare_status(400);
    };
    let now = crate::util::now_ms();
    let in_window = parsed
        .get("events")
        .and_then(|v| v.as_array())
        .map(|events| {
            events.iter().all(|event| {
                event
                    .get("at")
                    .and_then(|v| v.as_i64())
                    .map(|at| at >= now - RETENTION_MS && at <= now + 300_000)
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false);
    if !valid_batch(&parsed) || !in_window {
        return bare_status(400);
    }
    match state.db.append_viewport_events(&parsed, now) {
        Ok(()) => no_content(),
        Err(_) => bare_status(503),
    }
}
