use super::*;
use std::{
    collections::{HashMap, HashSet},
    sync::atomic::AtomicBool,
};
use windows_sys::Win32::{
    System::SystemServices::SS_NOPREFIX, UI::Input::KeyboardAndMouse::EnableWindow,
};

pub(super) const SAVE: usize = 201;
pub(super) const ORIGIN: usize = 202;
const RP: usize = 203;
const PORT: usize = 204;
const TOOLS: usize = 205;
const WORKSPACE: usize = 206;
pub(super) const EDITABLE: &[&str] = &[
    "HOST",
    "SERVER_PORT",
    "TRUSTED_PROXIES",
    "CLIENT_IP_HEADER",
    "TRUSTED_PROXY_HOPS",
    "JMUX_WORKSPACE_HOME",
    "JMUX_WORKSPACE_ROOTS",
    "JMUX_WORKSPACE_DRIVES",
    "JMUX_CODEX_REMOTE_WORKSPACES",
    "JMUX_CODEX_REMOTE_CONTROL",
    "JMUX_CODEX_REMOTE_ROOTS",
    "JMUX_CLI_PATH",
];
static SAVE_LOCK: Mutex<()> = Mutex::new(());
pub(super) const FLAGS: [(&str, &str); 6] = [
    ("JMUX_TERMINAL_WRITE", "允许终端控制"),
    ("JMUX_TASK_WRITE", "允许任务写入"),
    ("JMUX_APPROVAL", "允许审批与提问"),
    ("JMUX_UPLOAD", "允许上传附件"),
    ("JMUX_READ_ONLY", "全局只读（优先）"),
    ("JMUX_CODEX_DESKTOP", "自动打开共享桌面"),
];
pub(super) type Updates = HashMap<String, Option<String>>;
pub(super) static INHERITED: OnceLock<HashSet<String>> = OnceLock::new();
static LOADED: OnceLock<Vec<String>> = OnceLock::new();
static RESTART: AtomicBool = AtomicBool::new(false);

pub fn capture_environment() {
    let inherited: HashSet<_> = std::env::vars()
        .map(|(k, _)| k.to_ascii_uppercase())
        .collect();
    let loaded = config::read_env_file(&config::env_file_path())
        .unwrap_or_default()
        .into_iter()
        .map(|(key, _)| key.to_ascii_uppercase())
        .filter(|key| !inherited.contains(key))
        .collect();
    let _ = LOADED.set(loaded);
    let _ = INHERITED.set(inherited);
}
pub fn restart_if_requested() {
    if !RESTART.load(Ordering::Acquire) {
        return;
    }
    let restart = || -> io::Result<()> {
        let mut cmd = std::process::Command::new(console_host()?);
        for key in LOADED.get().into_iter().flatten() {
            cmd.env_remove(key);
        }
        // 本次运行首次写入的开关不在 LOADED 中，也应由新进程从文件读取。
        for (key, _) in FLAGS {
            if !inherited(key) {
                cmd.env_remove(key);
            }
        }
        cmd.arg("--headless")
            .arg(std::env::current_exe()?)
            .arg("tray");
        if host().native {
            cmd.arg("--native");
        }
        cmd.spawn()?;
        Ok(())
    };
    if restart().is_err() {
        unsafe {
            MessageBoxW(
                null_mut(),
                w!("自动重启失败，请重新打开 JMux。"),
                w!("JMux"),
                MB_ICONERROR,
            );
        }
    }
}

pub(super) fn input(hwnd: HWND, id: usize) -> String {
    let len = unsafe { GetWindowTextLengthW(GetDlgItem(hwnd, id as i32)) };
    let mut buf = vec![0u16; len as usize + 1];
    // SAFETY: GetDlgItemTextW 以 UTF-16 码元计数。
    let n = unsafe { GetDlgItemTextW(hwnd, id as i32, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n as usize])
        .trim()
        .to_owned()
}
pub(super) fn edit(hwnd: HWND, id: usize, value: &str, rect: [i32; 4], style: u32) -> HWND {
    control(
        hwnd,
        id,
        w!("EDIT"),
        value,
        rect,
        WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32 | style,
    )
}
pub(super) fn check(hwnd: HWND, id: usize, label: &str, rect: [i32; 4], on: bool) {
    let h = control(
        hwnd,
        id,
        w!("BUTTON"),
        label,
        rect,
        WS_TABSTOP | BS_AUTOCHECKBOX as u32,
    );
    unsafe {
        SendMessageW(h, BM_SETCHECK, on as usize, 0);
    }
}
pub(super) fn checked(hwnd: HWND, id: usize) -> bool {
    unsafe { SendDlgItemMessageW(hwnd, id as i32, BM_GETCHECK, 0, 0) == 1 }
}
pub(super) fn label(hwnd: HWND, id: usize, value: &str, rect: [i32; 4]) {
    control(hwnd, id, w!("STATIC"), value, rect, SS_NOPREFIX);
}
fn field(key: &str) -> String {
    std::env::var(key).unwrap_or_default()
}

fn inherited(key: &str) -> bool {
    INHERITED.get().is_some_and(|keys| keys.contains(key))
}

pub(super) fn overrides() -> Vec<&'static str> {
    EDITABLE
        .iter()
        .copied()
        .chain(["PUBLIC_ORIGIN", "RP_ID"])
        .chain(FLAGS.map(|(key, _)| key))
        .filter(|key| inherited(key))
        .collect()
}

pub(super) fn flag_enabled(key: &str) -> bool {
    if key == "JMUX_READ_ONLY" {
        std::env::var_os(key).is_some_and(|v| v != "0")
    } else {
        field(key) == "1"
    }
}

pub(super) fn open(hwnd: HWND) {
    page(hwnd, 588);
    label(hwnd, TITLE, "手机访问与权限", [22, 14, 420, 33]);
    label(hwnd, TOOLS, "正在检查本机工具…", [22, 52, 420, 43]);
    label(hwnd, 0, "手机 HTTPS 地址", [22, 101, 250, 20]);
    label(hwnd, 0, "本机端口", [348, 101, 90, 20]);
    edit(hwnd, ORIGIN, &field("PUBLIC_ORIGIN"), [22, 125, 310, 28], 0);
    edit(
        hwnd,
        PORT,
        &std::env::var("SERVER_PORT").unwrap_or_else(|_| "3001".into()),
        [348, 125, 90, 28],
        0,
    );
    label(hwnd, 0, "通行密钥域名（RP ID）", [22, 164, 260, 22]);
    edit(hwnd, RP, &field("RP_ID"), [22, 188, 416, 28], 0);
    label(hwnd, 0, "主工作区（已有的本地目录）", [22, 224, 416, 22]);
    edit(
        hwnd,
        WORKSPACE,
        &field("JMUX_WORKSPACE_HOME"),
        [22, 248, 416, 28],
        0,
    );
    for (i, (key, title)) in FLAGS.iter().enumerate() {
        let on = flag_enabled(key);
        check(
            hwnd,
            210 + i,
            title,
            [
                22 + (i % 2) as i32 * 216,
                288 + (i / 2) as i32 * 32,
                202,
                28,
            ],
            on,
        );
    }
    let directory = config::data_dir();
    let display = if field("JMUX_DATA_DIR").is_empty() {
        r"%LOCALAPPDATA%\JMux\data".to_owned()
    } else {
        directory.display().to_string()
    };
    let overrides = overrides();
    let info = if state().is_some() {
        "权限立即生效。地址、端口或目录变更需重启。"
    } else {
        "首次使用请填写 HTTPS 地址和主工作区。"
    };
    let source = if overrides.is_empty() {
        String::new()
    } else {
        format!("\n启动环境覆盖 {}", overrides.join("、"))
    };
    label(
        hwnd,
        NOTE,
        &format!("{info}\n数据目录  {display}{source}"),
        [22, 390, 416, 80],
    );
    button(hwnd, BACK, "返回", [22, 478, 110, 36]);
    button(hwnd, SAVE, "保存并启动", [252, 478, 186, 36]);
    host().runtime.spawn(async {
        let tools = tokio::task::spawn_blocking(|| {
            let detect = |cli| {
                if crate::provider_cli::resolve(cli).is_some() {
                    "可用"
                } else {
                    "未找到"
                }
            };
            let desktop = if crate::codex::desktop::package_dir().is_ok() {
                "已安装"
            } else {
                "未安装"
            };
            format!(
                "Codex 桌面包{desktop}    Codex {}    Claude {} ",
                detect("codex"),
                detect("claude")
            )
        })
        .await
        .unwrap_or_default();
        let control = match state() {
            Some(s) if s.codex.control_status().await == "ready" => "就绪",
            _ => "未连接",
        };
        post(move |h| {
            text(
                h,
                TOOLS,
                &format!("{tools}\n控制端点{control}    ·    登录状态请在工具内确认"),
            )
        });
    });
}
pub(super) fn origin_changed(hwnd: HWND) {
    if field("RP_ID").is_empty() {
        let origin = input(hwnd, ORIGIN);
        let host = reqwest::Url::parse(&origin)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_default();
        text(hwnd, RP, &host);
    }
}

fn firewall_script() -> Result<std::path::PathBuf, String> {
    std::env::current_exe()
        .map(|p| p.with_file_name("firewall.ps1"))
        .map_err(|_| "无法定位安装目录。".into())
}

pub(super) fn sync_firewall(cfg: &config::DeploymentConfig) -> Result<(), String> {
    let _guard = SAVE_LOCK.lock().unwrap();
    configure_firewall(cfg)
}

fn configure_firewall(cfg: &config::DeploymentConfig) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let script = firewall_script()?;
    let scope = autostart::read_value(&wide(r"Software\JMux"), "FirewallScope")
        .map_err(|_| "无法读取安装信息。")?
        .filter(|_| script.is_file())
        .ok_or("请使用安装版 JMux 管理防火墙。")?;
    let shell = console_host()
        .map_err(|_| "找不到 Windows 系统目录。")?
        .with_file_name("WindowsPowerShell")
        .join(r"v1.0\powershell.exe");
    let mut command = std::process::Command::new(shell);
    command
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(script)
        .args([
            "-Mode",
            "Configure",
            "-Scope",
            &scope,
            "-LocalIP",
            &cfg.bind_host,
            "-Port",
        ])
        .arg(cfg.port.to_string());
    if !config::is_loopback_bind_host(&cfg.bind_host) {
        command.arg("-ProxyIP").arg(cfg.trusted_proxies.join(","));
    }
    if command
        .status()
        .map_err(|_| "无法启动 Windows PowerShell。")?
        .success()
    {
        Ok(())
    } else {
        Err("未完成防火墙授权，请在环境变量页重试。".into())
    }
}

pub(super) fn save_flags(changes: &Updates) -> Result<(), String> {
    let _guard = SAVE_LOCK.lock().unwrap();
    save_config(changes)?;
    for (key, value) in changes {
        if let Some(value) = value {
            std::env::set_var(key, value);
        }
    }
    if let Some(app) = state() {
        app.broadcast_event(serde_json::json!({"type":"capabilities_changed"}));
    }
    Ok(())
}

pub(super) fn validate_save(changes: &Updates) -> Result<(), String> {
    let _guard = SAVE_LOCK.lock().unwrap();
    save_config(changes)
}

fn save_config(changes: &Updates) -> Result<(), String> {
    let mut env = config::env_map();
    for (k, v) in changes {
        if inherited(k) && env.get(k) != v.as_ref() {
            return Err(format!("{k} 由启动环境指定，请先在该环境调整。"));
        }
        if let Some(value) = v {
            env.insert(k.clone(), value.clone());
        } else {
            env.remove(k);
        }
    }
    let parsed = config::read_deployment_config(&env);
    if !parsed.errors.is_empty() {
        return Err("请核对 HTTPS 域名、RP ID、监听地址、端口和受信代理。".into());
    }
    let cfg = &parsed.config;
    let value = |key: &str| env.get(key).map(String::as_str);
    let local = [
        "JMUX_WORKSPACE_HOME",
        "JMUX_WORKSPACE_ROOTS",
        "JMUX_WORKSPACE_DRIVES",
    ];
    if local.iter().any(|&key| changes.contains_key(key))
        && crate::workspace::windows::Roots::parse(value(local[0]), value(local[1])).is_none()
    {
        return Err("请指定已有的本地工作区，附加目录须为不重复的 JSON 数组。".into());
    }
    if let Some(Some(drives)) = changes.get("JMUX_WORKSPACE_DRIVES") {
        if drives != "*" && !drives.split(',').all(|item| {
            matches!(item.trim().as_bytes(), [letter, b':'] if letter.is_ascii_alphabetic())
        }) {
            return Err("请使用逗号分隔的盘符（如 C:,D:）或 *。".into());
        }
    }
    for key in ["JMUX_CODEX_REMOTE_WORKSPACES", "JMUX_CODEX_REMOTE_CONTROL"] {
        if let Some(Some(raw)) = changes.get(key) {
            if !crate::codex::remote::valid_allowlist(raw) {
                return Err(format!("{key} 请填写逗号分隔的远程项目指纹。"));
            }
        }
    }
    if let Some(Some(raw)) = changes.get("JMUX_CODEX_REMOTE_ROOTS") {
        if !crate::codex::remote::valid_extra_roots(raw) {
            return Err("请核对附加远程目录 JSON 和主机标识。".into());
        }
    }
    let lan = !config::is_loopback_bind_host(&cfg.bind_host);
    if lan && value("JMUX_FRPC_ENABLED") == Some("1") {
        return Err("使用局域网代理时，请先停用本机托管的 frpc。".into());
    }
    let app = state();
    let previous = app.as_ref().map(|s| &s.boot_config);
    let same_port = previous.is_some_and(|old| old.port == cfg.port);
    let same_bind = same_port && previous.is_some_and(|old| old.bind_host == cfg.bind_host);
    if !same_bind {
        // 在回环与通配地址间切换时，原服务仍占用该端口。
        let wildcard = |host: &str| matches!(host, "0.0.0.0" | "::" | "[::]");
        let overlap = same_port
            && previous.is_some_and(|old| {
                wildcard(&old.bind_host)
                    || wildcard(&cfg.bind_host)
                    || (config::is_loopback_bind_host(&old.bind_host) && !lan)
            });
        std::net::TcpListener::bind((cfg.bind_host.as_str(), if overlap { 0 } else { cfg.port }))
            .map_err(|_| "本机地址不可用或端口已占用。")?;
    }
    let update_rules = (lan
        || previous.is_some_and(|old| !config::is_loopback_bind_host(&old.bind_host)))
        && (!same_bind || previous.is_some_and(|old| old.trusted_proxies != cfg.trusted_proxies))
        && firewall_script()?.is_file();
    windows_data::prepare(true).map_err(|_| "无法验证私有目录权限。")?;
    let path = config::env_file_path();
    let original = if path.try_exists().map_err(|_| "无法检查配置文件。")? {
        Some(std::fs::read_to_string(&path).map_err(|_| "无法读取原配置。")?)
    } else {
        None
    };
    config::write_env_file(&path, changes).map_err(|_| "未能保存配置，请检查文件权限。")?;
    let check = if windows_data::verify_env().is_err()
        || (state().is_none() && crate::db::Db::open(&config::database_path()).is_err())
    {
        Err("数据库或权限验证失败。".to_owned())
    } else if update_rules {
        configure_firewall(cfg)
    } else {
        Ok(())
    };
    if let Err(error) = check {
        if let Some(data) = original {
            let temp = path.with_extension(format!("{}.bak", uuid::Uuid::new_v4()));
            std::fs::write(&temp, data)
                .and_then(|_| std::fs::rename(temp, &path))
                .map_err(|_| "配置回退失败，请检查私有目录。")?;
        } else {
            std::fs::remove_file(&path).map_err(|_| "配置回退失败，请检查私有目录。")?;
        }
        return Err(format!("{error} 已回退配置。"));
    }
    Ok(())
}
pub(super) fn apply(hwnd: HWND, id: usize, changes: Updates) {
    apply_with(hwnd, id, move || validate_save(&changes))
}
pub(super) fn apply_with(
    hwnd: HWND,
    id: usize,
    save: impl FnOnce() -> Result<(), String> + Send + 'static,
) {
    unsafe {
        EnableWindow(GetDlgItem(hwnd, id as i32), 0);
    }
    text(hwnd, NOTE, "正在检查配置…");
    host().runtime.spawn_blocking(move || {
        let result = save();
        post(move |h| {
            unsafe {
                EnableWindow(GetDlgItem(h, id as i32), 1);
            }
            match result {
                Err(e) => text(h, NOTE, &e),
                Ok(()) => {
                    restart(h);
                }
            }
        });
    });
}
pub(super) fn save(hwnd: HWND) {
    let mut values = Updates::new();
    for (id, key) in [
        (ORIGIN, "PUBLIC_ORIGIN"),
        (RP, "RP_ID"),
        (PORT, "SERVER_PORT"),
        (WORKSPACE, "JMUX_WORKSPACE_HOME"),
    ] {
        let text = input(hwnd, id);
        let old = if id == PORT {
            std::env::var(key).unwrap_or_else(|_| "3001".into())
        } else {
            field(key)
        };
        if state().is_none() || text != old {
            values.insert(key.into(), Some(text));
        }
    }
    let hot = values.is_empty();
    for (i, (key, _)) in FLAGS.iter().enumerate() {
        if hot && checked(hwnd, 210 + i) == flag_enabled(key) {
            continue;
        }
        let value = if checked(hwnd, 210 + i) { "1" } else { "0" };
        values.insert((*key).into(), Some(value.into()));
    }
    if hot {
        unsafe {
            EnableWindow(GetDlgItem(hwnd, SAVE as i32), 0);
        }
        host().runtime.spawn_blocking(move || {
            let result = save_flags(&values);
            post(move |h| {
                unsafe {
                    EnableWindow(GetDlgItem(h, SAVE as i32), 1);
                }
                text(
                    h,
                    NOTE,
                    &result.err().unwrap_or_else(|| "设置已生效。".to_owned()),
                );
            });
        });
    } else {
        apply(hwnd, SAVE, values);
    }
}

pub(super) fn restart_reviewed(h: HWND) {
    RESTART.store(true, Ordering::Release);
    finish(h);
}

pub(super) fn restart(h: HWND) {
    RESTART.store(true, Ordering::Release);
    exit(h);
    if host().hwnd.load(Ordering::Acquire) != 0 {
        RESTART.store(false, Ordering::Release);
        text(h, NOTE, "配置已保存，已取消重启。下次启动生效。");
    }
}
