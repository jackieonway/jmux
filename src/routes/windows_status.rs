//! 只读的 Windows 主机采样，不读取 CLI 历史、代理密钥或终端内容。
use super::status_metrics::{terminals, Interfaces, NetworkSampler};
use crate::{auth, errors::AppError, state::AppState};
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
    NetworkManagement::{
        IpHelper::{
            FreeMibTable, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, MIB_IF_ROW2,
            MIB_IF_TABLE2,
        },
        Ndis::IfOperStatusUp,
    },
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

fn interfaces() -> Interfaces {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: 成功时 IP Helper 分配包含 NumEntries 行的表，复制完计数即释放。
    if unsafe { GetIfTable2(&mut table) } != 0 || table.is_null() {
        return Interfaces::new();
    }
    let rows = unsafe {
        std::slice::from_raw_parts(
            std::ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>(),
            (*table).NumEntries as usize,
        )
    };
    let mut result = Interfaces::new();
    for row in rows {
        // 只计算正在工作的硬件接口，避免把虚拟交换机或隧道的流量再次累加。
        if row.OperStatus != IfOperStatusUp
            || matches!(row.Type, IF_TYPE_SOFTWARE_LOOPBACK | IF_TYPE_TUNNEL)
            || row.InterfaceAndOperStatusFlags._bitfield & 1 == 0
        {
            continue;
        }
        // SAFETY: NET_LUID_LH 的 Value 表示完整的 64 位联合体。
        let luid = unsafe { row.InterfaceLuid.Value };
        result.insert(luid.to_string(), (row.InOctets, row.OutOctets));
    }
    unsafe { FreeMibTable(table.cast()) };
    result
}

fn sample(network: &NetworkSampler) -> Value {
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
        "network":network.sample(interfaces()),"memory":memory,"disks":workspace_disk().into_iter().collect::<Vec<_>>()})
}

pub async fn server_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let session = match auth::require_auth(&state, &headers) {
        Ok(v) => v,
        Err(resp) => return resp,
    };
    let host = state.clone();
    let Ok((system, capacity)) = tokio::task::spawn_blocking(move || {
        (
            sample(&host.network),
            terminals(Some(host.terminals.occupied(session.user.id))),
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
        "terminals":capacity}))
    .into_response()
}

pub async fn claude_quota() -> Response {
    AppError::new(403, "CONTROL_DISABLED", "当前平台不支持额度采集").into_response()
}
pub use claude_quota as update_claude_quota;

#[test]
#[ignore = "需要工作中的 Windows 物理网卡"]
fn windows_live_network() {
    let network = NetworkSampler::default();
    assert!(sample(&network)["network"].is_null());
    let second = sample(&network);
    for key in ["rxBytesPerSecond", "txBytesPerSecond"] {
        assert!(second["network"][key].as_f64().is_some_and(|n| n >= 0.0));
    }
}
