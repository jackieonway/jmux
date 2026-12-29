//! 两端共用 Codex rollout 的额度解析。只投影时间戳、窗口百分比与重置状态。
use crate::util::now_ms;
use serde_json::{json, Value};

pub(crate) const MAX_DAYS: usize = 21;
pub(crate) const MAX_FILES: usize = 12;
const TAIL_BYTES: u64 = 2 * 1024 * 1024;

fn parse_codex_rate_limit_line(line: &str) -> Option<Value> {
    if !line.contains("\"token_count\"") {
        return None;
    }
    let entry: Value = serde_json::from_str(line).ok()?;
    let payload = entry.get("payload")?;
    if payload.get("type").and_then(|v| v.as_str()) != Some("token_count") {
        return None;
    }
    let timestamp = entry.get("timestamp").and_then(|v| v.as_str())?;
    let captured_at = crate::transcript::parse_iso_ms(timestamp)?;
    let limits_value = payload.get("rate_limits");
    let limits = match limits_value {
        None | Some(Value::Null) => {
            return Some(
                json!({ "capturedAt": captured_at, "rateLimits": Value::Null, "unreadable": false }),
            );
        }
        Some(Value::Object(obj)) => obj,
        Some(_) => {
            return Some(
                json!({ "capturedAt": captured_at, "rateLimits": Value::Null, "unreadable": true }),
            );
        }
    };
    let mut windows = Vec::new();
    let mut unrecognized = false;
    for id in ["primary", "secondary"] {
        let Some(raw) = limits.get(id) else { continue };
        let mut parsed_window = None;
        if let Some(raw_obj) = raw.as_object() {
            if let Some(used) = raw_obj.get("used_percent").and_then(|v| v.as_f64()) {
                if used.is_finite() && used >= 0.0 {
                    let window_minutes = raw_obj
                        .get("window_minutes")
                        .and_then(|v| v.as_f64())
                        .filter(|v| *v > 0.0);
                    let resets_at = if let Some(r) = raw_obj
                        .get("resets_at")
                        .and_then(|v| v.as_f64())
                        .filter(|v| *v > 0.0)
                    {
                        Some(if r < 100_000_000_000.0 {
                            (r * 1000.0) as i64
                        } else {
                            r as i64
                        })
                    } else {
                        raw_obj
                            .get("resets_in_seconds")
                            .and_then(|v| v.as_f64())
                            .filter(|v| *v >= 0.0)
                            .and_then(|s| captured_at.checked_add((s * 1000.0) as i64))
                    };
                    parsed_window = Some(json!({
                        "id": id,
                        "windowMinutes": window_minutes,
                        "usedPercent": used,
                        "resetsAt": resets_at,
                    }));
                }
            }
        }
        if let Some(w) = parsed_window {
            windows.push(w);
        } else {
            unrecognized = true;
        }
    }
    if windows.is_empty() {
        let unreadable = unrecognized || !limits.contains_key("primary");
        return Some(
            json!({ "capturedAt": captured_at, "rateLimits": Value::Null, "unreadable": unreadable }),
        );
    }
    Some(json!({
        "capturedAt": captured_at,
        "rateLimits": {
            "windows": windows,
            "limitReached": limits.get("rate_limit_reached_type").map(|v| !v.is_null()).unwrap_or(false),
        },
        "unreadable": false,
    }))
}

pub(crate) fn latest_codex_event(text: &str) -> Option<Value> {
    for line in text.lines().rev() {
        if let Some(event) = parse_codex_rate_limit_line(line) {
            return Some(event);
        }
    }
    None
}

pub(crate) fn read_tail_text(mut file: std::fs::File, size: u64) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let length = size.min(TAIL_BYTES);
    if size > length {
        file.seek(SeekFrom::Start(size - length)).ok()?;
    }
    let mut buf = vec![0u8; length as usize];
    file.read_exact(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf).to_string();
    if size > length {
        if let Some(pos) = text.find('\n') {
            return Some(text[pos + 1..].to_string());
        }
        return Some(String::new());
    }
    Some(text)
}

pub(crate) fn snapshot(mut events: Vec<Value>) -> Value {
    let now = now_ms();
    events.sort_by(|a, b| {
        b.get("capturedAt")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            .cmp(&a.get("capturedAt").and_then(|v| v.as_i64()).unwrap_or(0))
    });
    let Some(latest) = events.first() else {
        return json!({ "provider": "codex", "state": "waiting", "capturedAt": null, "windows": [] });
    };
    // 最新事件不提供额度时不能借用旧事件的窗口。
    if !latest["rateLimits"].is_object() {
        return json!({"provider":"codex","state":if latest["unreadable"]==true{"unreadable"}else{"unsupported"},
            "capturedAt":latest["capturedAt"],"windows":[]});
    }
    let rate_limits = latest.get("rateLimits").unwrap();
    let raw_windows = rate_limits
        .get("windows")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let limit_reached = rate_limits
        .get("limitReached")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let most_used = raw_windows
        .iter()
        .filter_map(|w| w.get("usedPercent").and_then(|v| v.as_f64()))
        .fold(0.0_f64, f64::max);
    let windows: Vec<Value> = raw_windows
        .iter()
        .map(|w| {
            let used = w.get("usedPercent").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let resets_at = w.get("resetsAt").and_then(|v| v.as_i64());
            json!({
                "id": w.get("id"),
                "windowMinutes": w.get("windowMinutes"),
                "usedPercent": used,
                "resetsAt": resets_at,
                "expired": resets_at.map(|r| r <= now).unwrap_or(false),
                "exhausted": used >= 100.0 || (limit_reached && (used - most_used).abs() < f64::EPSILON),
            })
        })
        .collect();
    json!({
        "provider": "codex",
        "state": "ok",
        "capturedAt": latest.get("capturedAt"),
        "windows": windows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rollout_uses_latest_event_and_keeps_millisecond_timestamps() {
        let event = |bucket, reset| {
            json!({"timestamp":"2026-01-01T00:00:00Z","payload":{
            "type":"token_count","rate_limits":{"limit_id":bucket,
            "primary":{"used_percent":23.5,"window_minutes":300,"resets_at":reset}}}})
        };
        let previous = event("codex", 1767225820_i64);
        let latest = event("custom", 1767225720000_i64);
        let parsed = latest_codex_event(&format!("{previous}\n{latest}")).unwrap();
        assert_eq!(
            parsed["rateLimits"]["windows"][0]["resetsAt"],
            1767225720000_i64
        );
        assert_eq!(parsed["rateLimits"]["windows"][0]["windowMinutes"], 300.0);
        assert_eq!(parsed["rateLimits"]["windows"][0]["usedPercent"], 23.5);
    }

    #[test]
    fn rollout_windows_only_and_latest_record() {
        let sample = json!({"type":"event_msg","timestamp":"2026-01-01T00:00:00Z","payload":{"type":"token_count",
            "private":"never-project","rate_limits":{"limit_name":"private","rate_limit_reached_type":"fixture",
            "primary":{"used_percent":90.0,"window_minutes":300,"resets_in_seconds":120},
            "secondary":{"used_percent":8.0,"window_minutes":10080,"resets_at":1}}}});
        let event = latest_codex_event(&sample.to_string()).unwrap();
        let quota = snapshot(vec![event.clone()]);
        assert_eq!(quota["state"], "ok");
        assert_eq!(quota["windows"][0]["usedPercent"], 90.0);
        assert_eq!(quota["windows"][0]["resetsAt"], 1767225720000i64);
        assert_eq!(quota["windows"][0]["exhausted"], true);
        assert_eq!(quota["windows"][1]["exhausted"], false);
        assert_eq!(quota["windows"][1]["expired"], true);
        assert!(!quota.to_string().contains("private"));
        assert!(!quota.to_string().contains("never-project"));
        let missing = json!({"timestamp":"2026-01-01T00:01:00Z","payload":{"type":"token_count","rate_limits":null}});
        let newer = latest_codex_event(&missing.to_string()).unwrap();
        let empty = snapshot(vec![event, newer]);
        assert_eq!(empty["state"], "unsupported");
        assert_eq!(empty["windows"], json!([]));
    }
}
