//! 只返回配额窗口，不转发账号标识、模型、状态栏输入或上游错误正文。
use crate::{codex::CodexTasks, errors::AppError, util::now_ms};
use serde_json::{json, Value};
use std::time::Duration;

mod capture;
pub use capture::{capture, change, claude};

fn empty(provider: &str, state: &str) -> Value {
    json!({"provider":provider,"state":state,"capturedAt":null,"windows":[]})
}

fn window(id: &str, used: &Value, reset: &Value, minutes: Option<i64>, now: i64) -> Option<Value> {
    let used = used.as_f64().filter(|v| *v >= 0.0)?;
    let resets = if reset.is_null() {
        None
    } else {
        let value = reset.as_i64().filter(|n| *n > 0)?;
        Some(if value < 100_000_000_000 {
            value.checked_mul(1000)?
        } else {
            value
        })
    };
    Some(
        json!({"id":id,"windowMinutes":minutes,"usedPercent":used,"resetsAt":resets,
        "expired":resets.is_some_and(|n|n<=now),"exhausted":used>=100.0}),
    )
}

fn codex_snapshot(result: Result<Value, AppError>) -> Value {
    let raw = match result {
        Ok(v) => v,
        Err(e) => {
            let state = match e.code.as_deref() {
                Some("CODEX_OFFLINE") => "disabled",
                Some("CODEX_UNSUPPORTED") => "unsupported",
                Some("CODEX_UNTRUSTED_ENDPOINT" | "CODEX_UNAUTHORIZED") => "unauthorized",
                _ => "unreadable",
            };
            return empty("codex", state);
        }
    };
    let limits = &raw["rateLimits"];
    if !limits.is_object() {
        return empty("codex", "unreadable");
    }
    let now = now_ms();
    let mut windows = Vec::new();
    for key in ["primary", "secondary"] {
        let item = &limits[key];
        if item.is_null() {
            continue;
        }
        let minutes = item["windowDurationMins"].as_i64().filter(|v| *v > 0);
        let Some(entry) = window(key, &item["usedPercent"], &item["resetsAt"], minutes, now) else {
            return empty("codex", "unreadable");
        };
        windows.push(entry);
    }
    if windows.is_empty() {
        return empty("codex", "unsupported");
    }
    if !limits["rateLimitReachedType"].is_null() || raw["ordinaryUsageAllowed"] == false {
        let peak = windows
            .iter()
            .filter_map(|v| v["usedPercent"].as_f64())
            .fold(0.0, f64::max);
        for item in &mut windows {
            if item["usedPercent"].as_f64() == Some(peak) {
                item["exhausted"] = json!(true);
            }
        }
    }
    json!({"provider":"codex","state":"ok","capturedAt":now,"windows":windows})
}

pub async fn codex(client: &CodexTasks) -> Value {
    // 同一用户的控制通道离线时仅降级此项，不拖延资源和终端容量。
    match tokio::time::timeout(
        Duration::from_secs(3),
        client.rpc(
            "account/rateLimits/read",
            json!({"excludeResetCreditDetails":true}),
        ),
    )
    .await
    {
        Ok(result) => codex_snapshot(result),
        Err(_) => empty("codex", "unreadable"),
    }
}

#[cfg(test)]
mod tests;
