//! 只返回配额窗口，不转发账号标识、模型、状态栏输入或上游错误正文。
use crate::{codex::CodexTasks, errors::AppError, util::now_ms};
use serde_json::{json, Value};
use std::time::Duration;

mod capture;
mod rollout;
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

fn unavailable(state: &str, reason: &str) -> Value {
    let mut value = empty("codex", state);
    value["reason"] = json!(reason);
    value
}

// 额度接口对未登录和无需 OpenAI 身份的服务可能返回相同认证错误。
// 只按官方账号类型和认证要求分类，不保存或返回账号字段。
fn account_reason(account: &Value) -> Value {
    match (
        account.get("account"),
        account["requiresOpenaiAuth"].as_bool(),
    ) {
        (Some(Value::Null), Some(false)) => unavailable("unsupported", "provider_no_account"),
        (Some(Value::Null), Some(true)) => unavailable("unauthorized", "login_required"),
        (Some(v), _) if matches!(v["type"].as_str(), Some("apiKey" | "amazonBedrock" | "gcp")) => {
            unavailable("unsupported", "provider_account")
        }
        _ => unavailable("unauthorized", "authentication_failed"),
    }
}

fn codex_snapshot(result: Result<Value, AppError>) -> Value {
    let raw = match result {
        Ok(v) => v,
        Err(e) => {
            return match e.code.as_deref() {
                Some("CODEX_OFFLINE") => unavailable("disabled", "offline"),
                Some("CODEX_UNSUPPORTED") => unavailable("unsupported", "unsupported"),
                Some("CODEX_UNTRUSTED_ENDPOINT") => unavailable("untrusted", "untrusted_endpoint"),
                Some("CODEX_UNAUTHORIZED") => unavailable("unauthorized", "authentication_failed"),
                Some("CODEX_FORBIDDEN") => unavailable("unauthorized", "access_denied"),
                Some("CODEX_TIMEOUT") => unavailable("unreadable", "timeout"),
                _ => unavailable("unreadable", "source_error"),
            }
        }
    };
    let codex = &raw["rateLimitsByLimitId"]["codex"];
    let limits = if codex["primary"].is_object() || codex["secondary"].is_object() {
        codex
    } else {
        &raw["rateLimits"]
    };
    if !limits.is_object() {
        return unavailable("unreadable", "source_error");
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
            return unavailable("unreadable", "source_error");
        };
        windows.push(entry);
    }
    if windows.is_empty() {
        return unavailable("unsupported", "no_windows");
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
    json!({"provider":"codex","state":"ok","source":"appServer","capturedAt":now,"windows":windows})
}

// 与状态页使用相同的 15 分钟采样期限和一分钟时钟偏差。
fn current_sample(sample: &Value) -> bool {
    let age = now_ms() - sample["capturedAt"].as_i64().unwrap_or_default();
    (-60_000..=900_000).contains(&age)
        && sample["windows"]
            .as_array()
            .is_some_and(|windows| windows.iter().all(|w| w["expired"] != true))
}

pub async fn codex(client: &CodexTasks, refresh: bool) -> Value {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    let local = match tokio::time::timeout_at(deadline, rollout::read(client)).await {
        Ok(Some(mut sample)) => {
            sample["source"] = json!("rollout");
            if !refresh && current_sample(&sample) {
                return sample;
            }
            Some(sample)
        }
        Ok(None) => None,
        Err(_) => return unavailable("unreadable", "timeout"),
    };
    let live = tokio::time::timeout_at(deadline, async {
        let limits = client
            .rpc(
                "account/rateLimits/read",
                json!({"excludeResetCreditDetails":true}),
            )
            .await;
        if limits
            .as_ref()
            .is_err_and(|e| e.code.as_deref() == Some("CODEX_UNAUTHORIZED"))
        {
            if let Ok(account) = client
                .rpc("account/read", json!({"refreshToken":false}))
                .await
            {
                return account_reason(&account);
            }
        }
        codex_snapshot(limits)
    })
    .await
    .unwrap_or_else(|_| unavailable("unreadable", "timeout"));
    // 实时查询失败时保留原采样时间，不把旧用量当作当前余额。
    if live["state"] != "ok" {
        if let Some(mut sample) = local {
            sample["reason"] = live["reason"].clone();
            return sample;
        }
    }
    live
}

#[cfg(test)]
mod tests;
