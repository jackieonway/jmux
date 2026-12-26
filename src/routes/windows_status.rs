//! 只读的 Windows 主机采样，不读取 CLI 历史、代理密钥或终端内容。
use crate::{auth, errors::AppError, provider_cli, state::AppState};
use axum::{
    extract::State,
    http::HeaderMap,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};
use std::{os::windows::ffi::OsStrExt, sync::Arc, time::Duration};
use windows_sys::Win32::{
    Foundation::FILETIME,
    Storage::FileSystem::GetDiskFreeSpaceExW,
    System::{
        SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
    },
};

fn cpu_times() -> Option<(u64, u64)> {
    let (mut idle, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: 三个输出均为本地独立的 FILETIME。内核计时已包含空闲时间。
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return None;
    }
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    Some((ticks(idle), ticks(kernel) + ticks(user)))
}

fn usage(total: u64, free: u64) -> Option<Value> {
    if total == 0 || free > total {
        return None;
    }
    Some(
        json!({"totalBytes":total,"usedBytes":total-free,"usedPercent":(total-free)as f64*100.0/total as f64}),
    )
}

fn workspace_disk() -> Option<Value> {
    let workspace = crate::workspace::windows::configured()?;
    let drive = workspace.ancestors().last()?;
    let name: Vec<u16> = drive.as_os_str().encode_wide().chain([0]).collect();
    let (mut total, mut free) = (0, 0);
    // SAFETY: 固定盘根路径以 NUL 终止，容量仅对当前用户计算。
    if unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) }
        == 0
    {
        return None;
    }
    let mut disk = usage(total, free)?;
    disk["id"] = json!(drive.to_str()?.trim_end_matches('\\'));
    Some(disk)
}

fn sample() -> Value {
    let start = cpu_times();
    std::thread::sleep(Duration::from_millis(200));
    let percent = start.zip(cpu_times()).and_then(|((i, t), (idle, total))| {
        let span = total.checked_sub(t)?;
        let busy = span.checked_sub(idle.checked_sub(i)?)?;
        (span > 0).then(|| 100.0 * busy as f64 / span as f64)
    });
    let mut mem = MEMORYSTATUSEX::default();
    mem.dwLength = size_of_val(&mem) as u32;
    // SAFETY: 缓冲区已按 API 约定设置结构大小。GetTickCount64 不接受指针。
    let memory = if unsafe { GlobalMemoryStatusEx(&mut mem) } != 0 {
        usage(mem.ullTotalPhys, mem.ullAvailPhys)
    } else {
        None
    };
    let uptime = unsafe { GetTickCount64() } / 1000;
    json!({"environment":"Windows x64","uptimeSeconds":uptime,"cpu":{"usagePercent":percent},
        "memory":memory,"disks":workspace_disk().into_iter().collect::<Vec<_>>()})
}

pub async fn server_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let session = match auth::require_auth(&state, &headers) {
        Ok(v) => v,
        Err(resp) => return resp,
    };
    let Ok((system, codex, claude)) = tokio::task::spawn_blocking(|| {
        (
            sample(),
            provider_cli::resolve("codex").is_some(),
            provider_cli::resolve("claude").is_some(),
        )
    })
    .await
    else {
        return AppError::new(503, "STATUS_UNAVAILABLE", "无法读取主机状态").into_response();
    };
    if auth::require_auth(&state, &headers).is_err() {
        return AppError::bare(401, "设备登录已失效").into_response();
    }
    Json(json!({"system":system,"generatedAt":crate::util::now_ms(),
        "terminals":{"active":state.terminals.list(session.user.id).len(),"limit":super::providers::TERMINAL_LIMIT,"codex":codex,"claude":claude}})).into_response()
}

pub async fn claude_quota() -> Response {
    AppError::new(403, "CONTROL_DISABLED", "当前平台不支持额度采集").into_response()
}
pub use claude_quota as update_claude_quota;
