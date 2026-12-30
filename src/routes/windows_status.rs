//! 只读的 Windows 主机采样，额度仅返回用量窗口和采样状态。
use super::status_metrics::{terminals, Interfaces, NetworkSampler};
use crate::{
    auth, capabilities::quota_access, codex::remote, errors::AppError, state::AppState,
    windows_quota,
};
use axum::{
    extract::State,
    http::{HeaderMap, Uri},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};
use std::{
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::FILETIME,
    NetworkManagement::{
        IpHelper::{
            FreeMibTable, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, MIB_IF_ROW2,
            MIB_IF_TABLE2,
        },
        Ndis::IfOperStatusUp,
    },
    Storage::FileSystem::{GetDiskFreeSpaceExW, GetLogicalDrives},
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

// windows-sys 将此函数放在独立的 Diagnostics::Debug 功能下。
// 只在专用查询线程抑制无介质等系统错误弹窗，不修改整个进程的错误模式。
#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetThreadErrorMode(mode: u32, previous: *mut u32) -> i32;
}

fn disk_usage(letter: u8) -> Option<Value> {
    const SEM_FAILCRITICALERRORS: u32 = 1;
    let root = [u16::from(letter), b':' as u16, b'\\' as u16, 0];
    let (mut total, mut free) = (0, 0);
    // SAFETY: 仅传入 A 到 Z 的盘根和有效的输出缓冲区，不展开网络路径。
    // 线程完成本次查询后退出，不复用于其他 API。
    unsafe {
        if SetThreadErrorMode(SEM_FAILCRITICALERRORS, std::ptr::null_mut()) == 0
            || GetDiskFreeSpaceExW(root.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) == 0
        {
            return None;
        }
    }
    usage(total, free)
}

struct DiskProbe {
    letter: u8,
    started: Instant,
    result: OnceLock<Option<Value>>,
}

impl DiskProbe {
    fn start(letter: u8) -> Arc<Self> {
        let probe = Arc::new(Self {
            letter,
            started: Instant::now(),
            result: OnceLock::new(),
        });
        let worker = probe.clone();
        if std::thread::Builder::new()
            .name("windows-disk".into())
            .spawn(move || {
                let _ = worker.result.set(disk_usage(letter));
            })
            .is_err()
        {
            let _ = probe.result.set(None);
        }
        probe
    }

    fn snapshot(&self) -> Value {
        // 不等待慢盘。无介质、无权限或尚未返回时沿用可选容量字段。
        let mut row = match self.result.get() {
            Some(Some(data)) => data.clone(),
            _ => json!({}),
        };
        row["id"] = json!(format!("{}:", char::from(self.letter)));
        row
    }
}

fn drive_letters(mask: u32) -> impl Iterator<Item = u8> {
    (b'A'..=b'Z').filter(move |letter| mask & (1 << (*letter - b'A')) != 0)
}

fn probe_disks() -> Vec<Arc<DiskProbe>> {
    // 不向 Tokio 阻塞池提交可能长期阻塞的驱动调用。每个盘符最多一个
    // 在途查询，相邻请求共用本次结果，拔掉的盘符在下一次枚举时即消失。
    static PROBES: [Mutex<Option<Arc<DiskProbe>>>; 26] = [const { Mutex::new(None) }; 26];
    // SAFETY: GetLogicalDrives 无参数，仅返回当前登录会话的盘符位图。
    drive_letters(unsafe { GetLogicalDrives() })
        .map(|letter| {
            let mut slot = PROBES[usize::from(letter - b'A')].lock().unwrap();
            if let Some(probe) = slot.as_ref() {
                if probe.result.get().is_none() || probe.started.elapsed() < Duration::from_secs(1)
                {
                    return probe.clone();
                }
            }
            let probe = DiskProbe::start(letter);
            *slot = Some(probe.clone());
            probe
        })
        .collect()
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
    let disks = probe_disks();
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
        "network":network.sample(interfaces()),"memory":memory,"disks":disks.iter().map(|disk| disk.snapshot()).collect::<Vec<_>>()})
}

pub async fn server_status(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let session = match auth::require_auth(&state, &headers) {
        Ok(v) => v,
        Err(resp) => return resp,
    };
    let host = state.clone();
    let authorized = quota_access(&state, session.user.id);
    let sampling = tokio::task::spawn_blocking(move || {
        (
            sample(&host.network),
            terminals(Some(host.terminals.occupied(session.user.id))),
            authorized.then(windows_quota::claude),
        )
    });
    let refresh = super::query_params(&uri)
        .get("refreshQuota")
        .is_some_and(|v| v == "1");
    let wsl = async {
        if authorized
            && session.credential_id.is_some()
            && crate::windows_tray::automatic_projects()
            && crate::capabilities::can_read_tasks(&state, session.user.id)
        {
            return tokio::time::timeout(Duration::from_secs(3), remote::wsl_quotas(&state))
                .await
                .unwrap_or_default();
        }
        Vec::new()
    };
    let (snapshot, wsl, codex) = tokio::join!(sampling, wsl, async {
        if authorized {
            Some(windows_quota::codex(&state.codex, refresh).await)
        } else {
            None
        }
    });
    let Ok((system, capacity, claude)) = snapshot else {
        return AppError::new(503, "STATUS_UNAVAILABLE", "无法读取主机状态").into_response();
    };
    if auth::require_auth(&state, &headers).is_err() {
        return AppError::bare(401, "设备登录已失效").into_response();
    }
    let mut result =
        json!({"system":system,"generatedAt":crate::util::now_ms(),"terminals":capacity});
    if let (Some(claude), Some(codex)) = (claude, codex) {
        result["quotas"] = json!({"claude":claude,"codex":codex,"wsl":wsl});
    }
    Json(result).into_response()
}

pub async fn claude_quota(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let session = match auth::require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    if !quota_access(&state, session.user.id) {
        return AppError::bare(403, "未获授权").into_response();
    }
    let Ok(quota) = tokio::task::spawn_blocking(windows_quota::claude).await else {
        return AppError::bare(503, "采集状态未知").into_response();
    };
    if let Err(r) = auth::require_auth(&state, &headers) {
        return r;
    }
    Json(json!({"claude":quota})).into_response()
}

pub async fn update_claude_quota(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    bytes: axum::body::Bytes,
) -> Response {
    let session = match auth::require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    if !quota_access(&state, session.user.id) {
        return AppError::bare(403, "未获授权").into_response();
    }
    let body = match super::parse_json_body(&bytes) {
        Ok(body) => body,
        Err(e) => return e.into_response(),
    };
    let Some(enable) = body["enabled"].as_bool() else {
        return AppError::bare(400, "采集开关必须是布尔值").into_response();
    };
    let host = state.clone();
    let result = state
        .launches
        .run(&session.user.id.to_string(), "quota", &body, async {
            tokio::task::spawn_blocking(move || {
                let _guard = host.connections.admission.read().unwrap();
                if !crate::capabilities::Capability::Preferences.enabled()
                    || auth::require_auth(&host, &headers).is_err()
                    || !quota_access(&host, session.user.id)
                {
                    return Err(AppError::bare(403, "未获授权"));
                }
                windows_quota::change(enable)?;
                Ok(json!({"claude":windows_quota::claude()}))
            })
            .await
            .map_err(|_| AppError::bare(503, "采集状态未知"))?
        })
        .await;
    match result {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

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

#[test]
fn windows_disks_partial_results() {
    assert_eq!(
        drive_letters(u32::MAX).collect::<Vec<_>>(),
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZ"
    );
    assert_eq!(drive_letters(0).count(), 0);
    let probes: Vec<_> = drive_letters((1 << 2) | (1 << 3) | (1 << 4) | (1 << 25))
        .map(|letter| DiskProbe {
            letter,
            started: Instant::now(),
            result: OnceLock::new(),
        })
        .collect();
    // C 正常、D 仍在等待、E 无介质、Z 正常。单个空结果不能截断后面的盘。
    probes[0].result.set(usage(100, 25)).unwrap();
    probes[2].result.set(None).unwrap();
    probes[3].result.set(usage(80, 80)).unwrap();
    let rows: Vec<_> = probes.iter().map(DiskProbe::snapshot).collect();
    assert_eq!(rows[0]["usedPercent"], 75.0);
    assert_eq!(rows[1], json!({"id":"D:"}));
    assert_eq!(rows[2], json!({"id":"E:"}));
    assert_eq!(rows[3]["id"], "Z:");
    assert_eq!(rows[3]["usedBytes"], 0);
    probes[1].result.set(usage(40, 10)).unwrap();
    assert_eq!(probes[1].snapshot()["totalBytes"], 40);
}

#[test]
fn windows_disks_enumerate() {
    use windows_sys::Win32::Storage::FileSystem::GetLogicalDriveStringsW;
    let mut paths = [0u16; 26 * 4 + 1];
    // SAFETY: 缓冲区长度按 UTF-16 码元传入，包含每个盘根和末尾的两个 NUL。
    let len = unsafe { GetLogicalDriveStringsW(paths.len() as u32, paths.as_mut_ptr()) } as usize;
    assert!(len > 0 && len < paths.len());
    let mut expected: Vec<_> = paths[..len]
        .split(|unit| *unit == 0)
        .filter(|name| !name.is_empty())
        .map(|name| String::from_utf16(&name[..2]).unwrap().to_ascii_uppercase())
        .collect();
    expected.sort();
    let system = sample(&NetworkSampler::default());
    let disks = system["disks"].as_array().unwrap();
    let actual: Vec<_> = disks.iter().map(|d| d["id"].as_str().unwrap()).collect();
    assert_eq!(actual, expected);
    for disk in disks {
        assert!(disk.as_object().unwrap().keys().all(|key| matches!(
            key.as_str(),
            "id" | "totalBytes" | "usedBytes" | "usedPercent"
        )));
        if let Some(total) = disk["totalBytes"].as_u64() {
            assert!(total > 0 && disk["usedBytes"].as_u64().unwrap() <= total);
            assert!((0.0..=100.0).contains(&disk["usedPercent"].as_f64().unwrap()));
        }
    }
    println!("Windows 原生盘符枚举一致，共 {} 个", disks.len());
}
