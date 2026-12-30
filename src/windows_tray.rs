//! 同一服务进程内的 Win32 桌面入口。窗口线程只接收本机事件，网络服务仍由 Tokio 驱动。
mod access;
mod autostart;
mod desktop;
mod pairing;
mod settings;
mod tunnel;
use crate::{config, state::AppState, windows_data};
pub use settings::{capture_environment, restart_if_requested};
use sha2::{Digest, Sha256};
use std::{
    io,
    os::windows::io::{FromRawHandle, OwnedHandle},
    ptr::null_mut,
    sync::{
        atomic::{AtomicIsize, AtomicU32, Ordering},
        Arc, Mutex, OnceLock, Weak,
    },
};
pub(crate) use tunnel::remove_tunnel_secret;
use windows_sys::core::w;
use windows_sys::Win32::System::RemoteDesktop::*;
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{Console::*, LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
    UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*},
};

const ACTIVATE: u32 = WM_APP + 1;
const ICON: u32 = WM_APP + 2;
const REFRESH: u32 = WM_APP + 3;
const OPEN: usize = 101;
const EXIT: usize = 102;
const STARTUP: usize = 103;
const MINIMIZE: usize = 104;
const STATUS: usize = 105;
const TERMINALS: usize = 106;
const VERSION: usize = 107;
const TITLE: usize = 108;

const ON_UI: u32 = WM_APP + 4;
const SETUP: u32 = WM_APP + 5;
const SHARE_CODEX: usize = 402;
const SETTINGS: usize = 109;
const PAIR: usize = 110;
const BACK: usize = 111;
const NOTE: usize = 112;
type Action = Box<dyn FnOnce(HWND) + Send>;

struct Host {
    silent: bool,
    native: bool,
    tunnel: Mutex<Option<tokio::task::JoinHandle<()>>>,
    runtime: tokio::runtime::Handle,
    queue: Mutex<Vec<Action>>,
    height: AtomicU32,
    hwnd: AtomicIsize,
    taskbar: AtomicU32,
    state: OnceLock<Weak<AppState>>,
    status: Mutex<String>,
    stop: tokio::sync::Notify,
}
static HOST: OnceLock<Host> = OnceLock::new();
#[cfg(test)]
static TEST_AUTOMATIC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
pub(crate) fn enable_automatic_projects_for_test() {
    TEST_AUTOMATIC.store(true, Ordering::Release);
}

/// 仅由桌面托盘创建 Host，独立命令行仍按其显式配置限定项目范围。
pub(crate) fn automatic_projects() -> bool {
    #[cfg(test)]
    if TEST_AUTOMATIC.load(Ordering::Acquire) {
        return true;
    }
    HOST.get().is_some()
}
fn host() -> &'static Host {
    HOST.get().expect("tray initialized")
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub struct Instance {
    _instance: OwnedHandle,
    _running: OwnedHandle,
}

// Windows Terminal 接管后，隐藏 GetConsoleWindow 返回的句柄并不能关闭外层窗口。
// 桌面入口在创建控制台时就不显示窗口，同时保留 ConPTY 所需的原生标准句柄。
fn console_host() -> io::Result<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    let mut buf = vec![0u16; 32768];
    // SAFETY: 提供完整的可写 UTF-16 缓冲区，成功时长度不包括结尾的 NUL。
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 {
        return Err(io::Error::last_os_error());
    }
    if len >= buf.len() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let dir = std::path::PathBuf::from(std::ffi::OsString::from_wide(&buf[..len]));
    Ok(dir.join("conhost.exe"))
}

fn instance_key() -> io::Result<String> {
    let db = std::path::absolute(config::database_path())?;
    let path = db.canonicalize().unwrap_or(db);
    let s = path.to_string_lossy();
    let normalized = s
        .trim_start_matches(r"\\?\")
        .replace('/', r"\")
        .to_lowercase();
    let digest = Sha256::digest(format!("{}\0{normalized}", windows_data::current_sid()?));
    Ok(format!("JMux.Desktop.{digest:x}"))
}

pub fn apply_firewall(args: &[String]) -> io::Result<i32> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use std::os::windows::process::CommandExt;
    let [data] = args else { return Ok(2) };
    let system = console_host()?;
    let directory = system.parent().unwrap();
    let script: Vec<u8> = include_str!("../windows/firewall-apply.ps1")
        .trim_start_matches('\u{feff}')
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let status =
        std::process::Command::new(directory.join(r"WindowsPowerShell\v1.0\powershell.exe"))
            .current_dir(directory)
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            .args(["-NoProfile", "-NonInteractive", "-EncodedCommand"])
            .arg(STANDARD.encode(script))
            .env("JMUX_FW_INPUT", data)
            .env("JMUX_FW_PROGRAM", std::env::current_exe()?)
            .status()?;
    Ok(status.code().unwrap_or(2))
}

pub fn claim(tray: bool, args: &[String]) -> io::Result<Option<Instance>> {
    let class = instance_key()?;
    let name = wide(&format!("Local\\{class}"));
    let lock = windows_data::with_user_acl(|acl| {
        // SAFETY: 用户专属互斥量，创建成功时转移唯一的本地句柄。
        unsafe {
            let h = CreateMutexW(acl, 0, name.as_ptr());
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            let exists = GetLastError() == ERROR_ALREADY_EXISTS;
            let handle = OwnedHandle::from_raw_handle(h);
            Ok((handle, exists))
        }
    })?;
    if lock.1 {
        // SAFETY: 仅通知同实例的已存在窗口显示，不传递指针或配置。
        unsafe {
            let window = FindWindowW(wide(&class).as_ptr(), std::ptr::null());
            if !window.is_null() {
                if tray && !args.iter().any(|arg| arg == "--autostart") {
                    // 让收到用户启动操作的新进程把前台权限交给已运行的托盘实例。
                    let mut pid = 0;
                    GetWindowThreadProcessId(window, &mut pid);
                    if pid != 0 {
                        AllowSetForegroundWindow(pid);
                    }
                    PostMessageW(window, ACTIVATE, 0, 0);
                }
                return Ok(None);
            }
            if tray && !args.iter().any(|x| x == "--autostart") {
                MessageBoxW(
                    null_mut(),
                    w!("此数据目录已有控制台实例或正在启动，请检查原窗口。"),
                    w!("JMux"),
                    MB_ICONINFORMATION,
                );
            }
        }
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "此数据目录已有 JMux 实例。",
        ));
    }
    let instance = Instance {
        _instance: lock.0,
        _running: windows_data::running_marker()?,
    };
    if tray {
        crate::codex::desktop::lifetime::restore();
        let silent = args.iter().any(|v| v == "--autostart");
        HOST.set(Host {
            silent,
            native: args.iter().any(|arg| arg == "--native"),
            tunnel: Mutex::new(None),
            runtime: tokio::runtime::Handle::current(),
            queue: Mutex::new(Vec::new()),
            height: AtomicU32::new(378),
            hwnd: AtomicIsize::new(0),
            taskbar: AtomicU32::new(0),
            state: OnceLock::new(),
            status: Mutex::new("正在检查本机配置…".into()),
            stop: tokio::sync::Notify::new(),
        })
        .map_err(|_| io::ErrorKind::AlreadyExists)?;
        let (started, ready) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("jmux-tray".into())
            .spawn(move || {
                let result = window(&class, silent);
                let _ = started.send(result.as_ref().map(|_| ()).map_err(|e| e.to_string()));
                if let Ok(hwnd) = result {
                    dispatch(hwnd)
                }
                host().stop.notify_one();
            })?;
        ready
            .recv()
            .map_err(|_| io::ErrorKind::BrokenPipe)?
            .map_err(io::Error::other)?;
    } else {
        println!("按 Ctrl+C 查看受影响的终端并退出。关闭窗口会结束本机终端。");
    }
    Ok(Some(instance))
}

fn post(action: impl FnOnce(HWND) + Send + 'static) {
    host().queue.lock().unwrap().push(Box::new(action));
    notify(ON_UI);
}

fn notify(msg: u32) {
    let hwnd = host().hwnd.load(Ordering::Acquire) as HWND;
    if !hwnd.is_null() {
        // SAFETY: 消息仅作唤醒，数据保留在本进程。
        unsafe {
            PostMessageW(hwnd, msg, 0, 0);
        }
    }
}
pub fn ready(state: &Arc<AppState>, bind: &str) {
    if let Some(ui) = HOST.get() {
        let _ = ui.state.set(Arc::downgrade(state));
        *ui.status.lock().unwrap() = format!("本机服务正在运行    {bind}");
        notify(REFRESH);
        if !ui.silent && !ui.native {
            notify(ACTIVATE);
        }
        let config = state.boot_config.clone();
        let boot = state.boot_id.clone();
        *ui.tunnel.lock().unwrap() = Some(ui.runtime.spawn(tunnel::manage(config, boot)));
    }
}
pub async fn unavailable(message: String) {
    *host().status.lock().unwrap() = message;
    notify(REFRESH);
    notify(SETUP);
    wait_for_exit().await;
}
pub async fn wait_for_exit() -> bool {
    if let Some(ui) = HOST.get() {
        ui.stop.notified().await;
        if !settings::restarting() && settings::flag_enabled(settings::CLOSE_DESKTOP) {
            let _ = tokio::task::spawn_blocking(crate::codex::desktop::lifetime::close).await;
        }
        let tunnel = ui.tunnel.lock().unwrap().take();
        if let Some(task) = tunnel {
            task.abort();
            let _ = task.await;
        }
        true
    } else {
        false
    }
}

fn state() -> Option<Arc<AppState>> {
    host().state.get()?.upgrade()
}
fn text(hwnd: HWND, id: usize, value: &str) {
    // SAFETY: 控件仅在窗口线程同步访问。
    unsafe {
        SetDlgItemTextW(hwnd, id as i32, wide(value).as_ptr());
    }
}
fn scale(hwnd: HWND, v: i32) -> i32 {
    // SAFETY: 窗口生命周期覆盖查询。
    unsafe { v * GetDpiForWindow(hwnd).max(96) as i32 / 96 }
}
struct Font(HFONT);
impl Drop for Font {
    fn drop(&mut self) {
        // SAFETY: 控件已销毁或改用新字体后，释放本线程创建的字体。
        unsafe {
            DeleteObject(self.0);
        }
    }
}
thread_local! {
    static FONTS:std::cell::RefCell<std::collections::HashMap<(i32,bool),Font>>=Default::default();
    static CONTROLS:std::cell::RefCell<Vec<(HWND,usize,[i32;4])>>=const {std::cell::RefCell::new(Vec::new())};
}
fn set_font(parent: HWND, child: HWND, id: usize) {
    let title = id == TITLE;
    let size = scale(parent, if title { 20 } else { 14 });
    // SAFETY: 字体缓存存活至窗口线程退出。WM_SETFONT 不转移句柄所有权。
    unsafe {
        let font = FONTS.with_borrow_mut(|cache| {
            cache
                .entry((size, title))
                .or_insert_with(|| {
                    Font(CreateFontW(
                        -size,
                        0,
                        0,
                        0,
                        if title { 600 } else { 400 },
                        0,
                        0,
                        0,
                        DEFAULT_CHARSET as u32,
                        0,
                        0,
                        CLEARTYPE_QUALITY as u32,
                        0,
                        w!("Microsoft YaHei UI"),
                    ))
                })
                .0
        });
        SendMessageW(child, WM_SETFONT, font as usize, 1);
    }
}

fn control(
    hwnd: HWND,
    id: usize,
    class: *const u16,
    label: &str,
    rect: [i32; 4],
    style: u32,
) -> HWND {
    let [x, y, w, h] = rect.map(|v| scale(hwnd, v));
    // SAFETY: 子窗口归父窗口所有。控件编号由本模块分配。
    unsafe {
        let child = CreateWindowExW(
            0,
            class,
            wide(label).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            w,
            h,
            hwnd,
            id as HMENU,
            GetModuleHandleW(std::ptr::null()),
            std::ptr::null(),
        );
        CONTROLS.with_borrow_mut(|controls| controls.push((child, id, rect)));
        set_font(hwnd, child, id);
        child
    }
}
fn button(hwnd: HWND, id: usize, label: &str, rect: [i32; 4]) -> HWND {
    control(hwnd, id, w!("BUTTON"), label, rect, WS_TABSTOP)
}
fn refresh(hwnd: HWND) {
    text(
        hwnd,
        access::PAUSE,
        if state().is_some_and(|s| s.paused()) {
            "恢复手机访问"
        } else {
            "暂停手机访问"
        },
    );
    text(hwnd, STATUS, &host().status.lock().unwrap());
    let total = state()
        .and_then(|s| {
            s.db.get_first_user()
                .map(|user| s.terminals.occupied(user.id))
        })
        .unwrap_or_default();
    text(hwnd, TERMINALS, &format!("专用终端    {total} 个运行中"));
    text(
        hwnd,
        STARTUP,
        if autostart::active() {
            "取消登录自启"
        } else {
            "登录后自动启动"
        },
    );
}
fn icon(hwnd: HWND, action: u32) -> bool {
    let mut ni = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: ICON,
        ..Default::default()
    };
    let tip = wide("JMux · 打开本机管理");
    ni.szTip[..tip.len()].copy_from_slice(&tip);
    // SAFETY: 窗口和图标保持到消息循环结束。
    unsafe {
        ni.hIcon = GetClassLongPtrW(hwnd, GCLP_HICON) as HICON;
        Shell_NotifyIconW(action, &ni) != 0
    }
}

fn window(class: &str, silent: bool) -> io::Result<HWND> {
    let name = wide(class);
    // SAFETY: 注册类、创建控件和处理消息都在同一专用线程上完成。
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut pids = [0u32; 2];
        if GetConsoleProcessList(pids.as_mut_ptr(), 2) == 1 {
            ShowWindow(GetConsoleWindow(), SW_HIDE);
        }
        let instance = GetModuleHandleW(std::ptr::null());
        let png = include_bytes!("../web/public/icon-192.png");
        let image = CreateIconFromResourceEx(png.as_ptr(), png.len() as u32, 1, 0x30000, 32, 32, 0);
        let wc = WNDCLASSW {
            hInstance: instance,
            lpszClassName: name.as_ptr(),
            lpfnWndProc: Some(proc),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: if image.is_null() {
                LoadIconW(null_mut(), IDI_APPLICATION)
            } else {
                image
            },
            hbrBackground: (COLOR_BTNFACE + 1) as HBRUSH,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(io::Error::last_os_error());
        }
        let dpi = GetDpiForSystem().max(96) as i32;
        let hwnd = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            name.as_ptr(),
            w!("JMux · 本机管理"),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            480 * dpi / 96,
            378 * dpi / 96,
            null_mut(),
            null_mut(),
            instance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        host().hwnd.store(hwnd as isize, Ordering::Release);
        host().taskbar.store(
            RegisterWindowMessageW(w!("TaskbarCreated")),
            Ordering::Release,
        );
        WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        home(hwnd);
        if !icon(hwnd, NIM_ADD) || (!silent && host().native) {
            ShowWindow(hwnd, SW_SHOWNORMAL);
        }
        Ok(hwnd)
    }
}
fn page(hwnd: HWND, height: i32) {
    pairing::cancel(hwnd);
    host().height.store(height as u32, Ordering::Release);
    let old = CONTROLS.take();
    // SAFETY: 所有子控件均由本线程创建，布局切换后不再持有旧控件。
    unsafe {
        for (child, _, _) in old {
            DestroyWindow(child);
        }
        SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            scale(hwnd, 480),
            scale(hwnd, height),
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        InvalidateRect(hwnd, std::ptr::null(), 1);
    }
}
pub(crate) fn notify_capabilities_changed() {
    if let Some(app) = state() {
        app.broadcast_event(serde_json::json!({"type":"capabilities_changed"}));
    }
}

fn open_codex(hwnd: HWND) {
    text(hwnd, VERSION, "正在核对共享端点…");
    host().runtime.spawn(async {
        let status = match crate::codex::desktop::launch_shared().await {
            Ok(()) => "桌面已接入本机共享服务。",
            Err(message) => message,
        };
        post(move |h| text(h, VERSION, status));
    });
}

fn home(hwnd: HWND) {
    page(hwnd, 476);
    button(hwnd, SHARE_CODEX, "打开共享桌面", [24, 172, 412, 36]);
    button(hwnd, SETTINGS, "访问设置", [24, 220, 190, 36]);
    button(hwnd, PAIR, "配对新设备", [226, 220, 210, 36]);
    control(
        hwnd,
        TITLE,
        w!("STATIC"),
        "JMux  本机管理",
        [24, 19, 420, 32],
        0,
    );
    control(hwnd, STATUS, w!("STATIC"), "", [24, 62, 420, 45], 0);
    control(hwnd, TERMINALS, w!("STATIC"), "", [24, 103, 420, 24], 0);
    control(
        hwnd,
        VERSION,
        w!("STATIC"),
        &format!("Windows x64    ·    v{}", config::RUNNING_VERSION),
        [24, 138, 420, 26],
        0,
    );
    button(hwnd, access::DEVICES, "设备与诊断", [24, 266, 190, 36]);
    button(hwnd, access::PAUSE, "暂停手机访问", [226, 266, 210, 36]);
    button(hwnd, tunnel::NETWORK, "网络接入", [24, 310, 190, 36]);
    settings::label(hwnd, tunnel::STATUS, &tunnel::status(), [226, 312, 210, 42]);
    button(hwnd, STARTUP, "登录后自动启动", [24, 371, 152, 36]);
    button(hwnd, MINIMIZE, "收起到托盘", [190, 371, 132, 36]);
    button(hwnd, EXIT, "退出", [336, 371, 100, 36]);
    refresh(hwnd);
}
fn dispatch(hwnd: HWND) {
    // SAFETY: 消息来自当前窗口线程，按对话框规则处理 Tab / 键盘导航。
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}
fn show(hwnd: HWND) {
    if !host().native && desktop::open() {
        return;
    }
    show_native(hwnd)
}
fn show_native(hwnd: HWND) {
    refresh(hwnd);
    unsafe {
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }
}
fn exit(hwnd: HWND) {
    if let Some(state) = state() {
        let accepted = state.terminals.confirm_exit(|titles| {
            let message = format!(
                "退出将结束以下终端，重启后无法恢复。\n\n{}\n\n确认退出？",
                titles.join("\n")
            );
            unsafe {
                MessageBoxW(
                    hwnd,
                    wide(&message).as_ptr(),
                    w!("退出 JMux"),
                    MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
                ) == IDYES
            }
        });
        if !accepted {
            return;
        }
    }
    finish(hwnd);
}
fn finish(hwnd: HWND) {
    // 只在窗口线程执行，终端清单已经核对，避免再次弹出原生确认框。
    unsafe {
        DestroyWindow(hwnd);
    }
}
fn menu(hwnd: HWND) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        AppendMenuW(menu, MF_STRING, OPEN, w!("打开 JMux"));
        AppendMenuW(menu, MF_STRING, EXIT, w!("退出"));
        let mut pos = POINT::default();
        GetCursorPos(&mut pos);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON,
            pos.x,
            pos.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        DestroyMenu(menu);
    }
}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        ON_UI => {
            let work = std::mem::take(&mut *host().queue.lock().unwrap());
            for run in work {
                run(hwnd);
            }
        }
        SETUP => {
            if host().native || !desktop::open() {
                show_native(hwnd);
                settings::open(hwnd);
            }
        }
        WM_WTSSESSION_CHANGE if wparam == WTS_SESSION_LOCK as usize => {
            desktop::lock_screen();
            pairing::hide(hwnd);
        }
        WM_PAINT if pairing::paint(hwnd) => {}
        WM_TIMER if wparam == pairing::TIMER => pairing::tick(hwnd),
        ACTIVATE => show(hwnd),
        REFRESH => refresh(hwnd),
        ICON => match lparam as u32 {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK => show(hwnd),
            WM_RBUTTONUP => menu(hwnd),
            _ => {}
        },
        WM_COMMAND => match wparam & 0xffff {
            tunnel::NETWORK => tunnel::open(hwnd),
            tunnel::SAVE => tunnel::save(hwnd),
            access::DEVICES => access::open(hwnd),
            access::PAUSE => access::toggle(hwnd),
            access::REVOKE => access::revoke(hwnd),
            access::EXPORT => access::export(hwnd),
            SHARE_CODEX => open_codex(hwnd),
            SETTINGS => settings::open(hwnd),
            PAIR => pairing::open(hwnd),
            BACK => home(hwnd),
            settings::SAVE => settings::save(hwnd),
            settings::ORIGIN if (wparam >> 16) as u32 == EN_CHANGE => {
                settings::origin_changed(hwnd)
            }
            OPEN => show(hwnd),
            EXIT => {
                if host().native || !desktop::request_exit() {
                    exit(hwnd)
                }
            }
            STARTUP => {
                if let Err(e) = autostart::toggle() {
                    MessageBoxW(
                        hwnd,
                        wide(&e.to_string()).as_ptr(),
                        w!("登录启动"),
                        MB_ICONWARNING,
                    );
                }
                refresh(hwnd);
            }
            MINIMIZE | 2 => {
                pairing::hide(hwnd);
                ShowWindow(hwnd, SW_HIDE);
            }
            _ => {}
        },
        WM_DPICHANGED => {
            // 系统已更新窗口 DPI。布局直接使用本机 DPI，忽略消息中携带的指针。
            SetWindowPos(
                hwnd,
                null_mut(),
                0,
                0,
                scale(hwnd, 480),
                scale(hwnd, host().height.load(Ordering::Acquire) as i32),
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            CONTROLS.with_borrow(|items| {
                for &(child, id, rect) in items {
                    let [x, y, w, h] = rect.map(|v| scale(hwnd, v));
                    MoveWindow(child, x, y, w, h, 1);
                    set_font(hwnd, child, id);
                }
            });
        }
        WM_CLOSE => {
            pairing::hide(hwnd);
            ShowWindow(hwnd, SW_HIDE);
        }
        WM_DESTROY => {
            desktop::shutdown();
            pairing::cancel(hwnd);
            WTSUnRegisterSessionNotification(hwnd);
            icon(hwnd, NIM_DELETE);
            host().hwnd.store(0, Ordering::Release);
            PostQuitMessage(0);
        }
        _ if msg != 0 && msg == host().taskbar.load(Ordering::Acquire) => {
            icon(hwnd, NIM_ADD);
        }
        _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
    }
    0
}
