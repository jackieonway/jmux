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
pub(super) const FLAGS: [(&str, &str); 6] = [
    ("JMUX_WORKSPACE_MODE", "浏览本机所有盘符"),
    ("JMUX_TERMINAL_WRITE", "允许终端控制"),
    ("JMUX_TASK_WRITE", "允许任务写入"),
    ("JMUX_APPROVAL", "允许审批与提问"),
    ("JMUX_UPLOAD", "允许上传附件"),
    ("JMUX_READ_ONLY", "全局只读（优先）"),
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
    use std::os::windows::process::CommandExt;
    let restart = || -> io::Result<()> {
        let mut cmd = std::process::Command::new(std::env::current_exe()?);
        for key in LOADED.get().into_iter().flatten() {
            cmd.env_remove(key);
        }
        cmd.arg("tray")
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NEW_CONSOLE)
            .spawn()?;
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

pub(super) fn open(hwnd: HWND) {
    page(hwnd, 528);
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
    for (i, (key, title)) in FLAGS.iter().enumerate() {
        let on = if i == 0 {
            field(key) == "account"
                || (field(key).is_empty() && field("JMUX_WORKSPACE_HOME").is_empty())
        } else if i == 5 {
            std::env::var_os(key).is_some_and(|v| v != "0")
        } else {
            field(key) == "1"
        };
        check(
            hwnd,
            210 + i,
            title,
            [
                22 + (i % 2) as i32 * 216,
                228 + (i / 2) as i32 * 32,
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
    let overrides = INHERITED
        .get()
        .into_iter()
        .flat_map(|keys| keys.iter())
        .filter(|k| {
            FLAGS.iter().any(|(key, _)| key == k)
                || matches!(
                    k.as_str(),
                    "PUBLIC_ORIGIN" | "RP_ID" | "SERVER_PORT" | "DATABASE_PATH" | "JMUX_ENV_FILE"
                )
        })
        .cloned()
        .collect::<Vec<_>>();
    let info = if state().is_some() {
        "保存后重启服务。终端控制使用当前 Windows 账号权限。"
    } else {
        "首次使用请填写 HTTPS 地址，域名可自动填入。"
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
        [22, 330, 416, 80],
    );
    button(hwnd, BACK, "返回", [22, 418, 110, 36]);
    button(hwnd, SAVE, "保存并启动", [252, 418, 186, 36]);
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

pub(super) fn validate_save(changes: &Updates) -> Result<(), String> {
    let mut env = config::env_map();
    for (k, v) in changes {
        if INHERITED.get().is_some_and(|keys| keys.contains(k)) && env.get(k) != v.as_ref() {
            return Err(format!("{k} 由启动环境指定，请先在该环境调整。"));
        }
        if let Some(value) = v {
            env.insert(k.clone(), value.clone());
        } else {
            env.remove(k);
        }
    }
    let parsed = config::read_deployment_config(&env);
    if !parsed.errors.is_empty() || !config::is_loopback_bind_host(&parsed.config.bind_host) {
        return Err("请核对 HTTPS 域名、RP ID、回环地址和端口（1–65535）。".into());
    }
    if crate::workspace::windows::Roots::from_config(&env).is_none() {
        return Err("未指定静态工作区，请选中「浏览本机所有盘符」或核对旧工作区。".into());
    }
    let cfg = &parsed.config;
    if !state()
        .is_some_and(|s| s.boot_config.port == cfg.port && s.boot_config.bind_host == cfg.bind_host)
    {
        std::net::TcpListener::bind((cfg.bind_host.as_str(), cfg.port))
            .map_err(|_| "本机端口已占用，请选择其他端口。")?;
    }
    windows_data::prepare(true).map_err(|_| "无法验证私有目录权限。")?;
    let path = config::env_file_path();
    let original = if path.try_exists().map_err(|_| "无法检查配置文件。")? {
        Some(std::fs::read_to_string(&path).map_err(|_| "无法读取原配置。")?)
    } else {
        None
    };
    config::write_env_file(&path, changes).map_err(|_| "未能保存配置，请检查文件权限。")?;
    if windows_data::verify_env().is_err()
        || (state().is_none() && crate::db::Db::open(&config::database_path()).is_err())
    {
        if let Some(data) = original {
            let temp = path.with_extension(format!("{}.bak", uuid::Uuid::new_v4()));
            std::fs::write(&temp, data)
                .and_then(|_| std::fs::rename(temp, &path))
                .map_err(|_| "配置回退失败，请检查私有目录。")?;
        } else {
            std::fs::remove_file(&path).map_err(|_| "配置回退失败，请检查私有目录。")?;
        }
        return Err("数据库或权限验证失败，已回退配置。".into());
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
    ] {
        values.insert(key.into(), Some(input(hwnd, id)));
    }
    for (i, (key, _)) in FLAGS.iter().enumerate() {
        let on = checked(hwnd, 210 + i);
        let value = if i == 0 {
            if on {
                "account"
            } else {
                "configured"
            }
        } else if on {
            "1"
        } else {
            "0"
        };
        values.insert(key.to_string(), Some(value.into()));
    }
    apply(hwnd, SAVE, values);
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
