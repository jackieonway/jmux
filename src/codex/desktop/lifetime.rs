//! 仅跟踪本机管理窗口启动并由桥接进程确认的共享桌面。普通桌面和独立 CLI 不参与。
use super::*;
use std::sync::Mutex;
use uuid::Uuid;
use windows_sys::Win32::{
    Foundation::{FILETIME, HANDLE},
    System::{RestartManager::*, Threading::GetProcessTimes},
};

pub(super) const OWNER: &str = "JMUX_DESKTOP_OWNER";
const HANDOFF: &str = "JMUX_DESKTOP_HANDOFF";

#[derive(serde::Serialize, serde::Deserialize)]
struct Launch {
    id: Uuid,
    pid: u32,
    created: u64,
}
static DESKTOP: Mutex<Option<Launch>> = Mutex::new(None);

fn started(handle: HANDLE) -> Option<u64> {
    let [mut created, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: 调用方持有进程句柄，四个缓冲区可写且相互独立。
    if unsafe { GetProcessTimes(handle, &mut created, &mut exit, &mut kernel, &mut user) } == 0 {
        return None;
    }
    Some((created.dwHighDateTime as u64) << 32 | created.dwLowDateTime as u64)
}

fn marker(id: Uuid) -> Vec<u16> {
    format!(r"Local\JMux.Shared.{id}")
        .encode_utf16()
        .chain([0])
        .collect()
}

// 桥接进程已经核对两条管道、官方桌面程序和控制端代次，并收到首个响应。
pub(super) fn confirm() -> Option<OwnedHandle> {
    let id = std::env::var(OWNER).ok()?.parse().ok()?;
    create_marker(&marker(id)).ok()
}

pub(super) fn remember(id: Uuid, child: &tokio::process::Child) {
    if let (Some(pid), Some(created)) = (child.id(), child.raw_handle().and_then(started)) {
        *DESKTOP.lock().unwrap() = Some(Launch { id, pid, created });
    }
}

// 配置重启仅把标识传给下一次托盘进程，不写入用户配置。退出前再次验证进程身份。
pub(crate) fn handoff(command: &mut std::process::Command) {
    if let Some(launch) = DESKTOP.lock().unwrap().as_ref() {
        command.env(HANDOFF, serde_json::to_string(launch).unwrap());
    }
}

pub(crate) fn restore() {
    if let Ok(value) = std::env::var(HANDOFF) {
        std::env::remove_var(HANDOFF);
        *DESKTOP.lock().unwrap() = serde_json::from_str(&value).ok();
    }
}

pub(super) fn active(id: Uuid) -> bool {
    has_marker(&marker(id))
}

pub(super) fn attached() -> bool {
    DESKTOP
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|launch| has_marker(&marker(launch.id)))
}

pub(crate) fn close() {
    let Some(launch) = DESKTOP.lock().unwrap().take() else {
        return;
    };
    if !has_marker(&marker(launch.id)) {
        return;
    }
    let Ok(app) = package_dir() else { return };
    let Ok(process) = official_process(launch.pid, &app) else {
        return;
    };
    if started(process.as_raw_handle()) != Some(launch.created) {
        return;
    }
    let target = RM_UNIQUE_PROCESS {
        dwProcessId: launch.pid,
        ProcessStartTime: FILETIME {
            dwLowDateTime: launch.created as u32,
            dwHighDateTime: (launch.created >> 32) as u32,
        },
    };
    if !request_exit(&target) {
        eprintln!("共享桌面未退出，请在 Codex 中保存工作并手动退出。");
    }
}

// 普通关窗可能只会收起到托盘。Restart Manager 按 PID 和创建时间请求应用正常退出，
// 不登记文件、服务或其他进程，不使用强制关闭标记，也不自动重启。
fn request_exit(target: &RM_UNIQUE_PROCESS) -> bool {
    let mut session = 0;
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    // SAFETY: 会话密钥包含结尾 NUL 的空间，唯一进程记录在调用期间保持有效。
    unsafe {
        if RmStartSession(&mut session, 0, key.as_mut_ptr()) != ERROR_SUCCESS {
            return false;
        }
        let ok = RmRegisterResources(session, 0, std::ptr::null(), 1, target, 0, std::ptr::null())
            == ERROR_SUCCESS
            && RmShutdown(session, 0, None) == ERROR_SUCCESS;
        RmEndSession(session);
        ok
    }
}
