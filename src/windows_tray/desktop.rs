//! 由隐藏的托盘窗口按需唤起。同一进程只运行一个 Tauri 事件循环。
mod commands;
mod tickets;
use super::*;
use commands::Request;
use std::sync::atomic::AtomicBool;
use tauri::{
    AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

const LABEL: &str = "management";
static APP: OnceLock<AppHandle> = OnceLock::new();
static STARTED: AtomicBool = AtomicBool::new(false);
static OPENING: AtomicBool = AtomicBool::new(false);
// 管理页按需创建。在页面就绪前合并请求，已打开时直接通知，避免取消后轮询再次弹出。
enum ExitSignal {
    Idle,
    Pending,
    Ready(tauri::ipc::Channel<()>),
}
static EXIT_SIGNAL: Mutex<ExitSignal> = Mutex::new(ExitSignal::Idle);
static FAILED: AtomicBool = AtomicBool::new(false);

fn trusted(url: &tauri::Url) -> bool {
    url.origin().ascii_serialization() == "https://tauri.localhost"
        && matches!(url.path(), "/" | "/index.html")
        && url.query().is_none()
}

#[tauri::command]
async fn desktop(
    window: WebviewWindow,
    request: Request,
    reviewed: Option<Vec<String>>,
) -> Result<serde_json::Value, String> {
    if window.label() != LABEL || !window.url().is_ok_and(|url| trusted(&url)) {
        return Err("不允许从此页面管理本机。".into());
    }
    commands::run(window, request, reviewed).await
}

fn fallback() {
    if FAILED.swap(true, Ordering::AcqRel) {
        return;
    }
    post(|hwnd| {
        show_native(hwnd);
        if state().is_none() {
            settings::open(hwnd);
        }
        unsafe {
            MessageBoxW(hwnd,w!("无法加载本机管理页，已打开兼容窗口。请检查 Microsoft Edge WebView2 运行时与数据目录权限。"),w!("JMux"),MB_OK|MB_ICONWARNING);
        }
    });
}
fn display(app: AppHandle) {
    if OPENING.swap(true, Ordering::AcqRel) {
        return;
    }
    // WebView2 的同步创建不能阻塞其事件线程。
    host().runtime.spawn_blocking(move || {
        let window = app.get_webview_window(LABEL).or_else(|| {
            let directory = config::data_dir().join("webview");
            windows_data::prepare(true).ok()?;
            windows_data::verify_private_path(&directory, true).ok()?;
            WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::App("index.html".into()))
                .title("JMux · 本机管理")
                .visible(false)
                .inner_size(1090., 758.)
                .min_inner_size(660., 480.)
                .center()
                .decorations(false)
                .data_directory(directory)
                .use_https_scheme(true)
                // 管理页主要是表单，使用软件渲染避免额外的图形进程工作集。
                .additional_browser_args("--disable-gpu")
                .disable_drag_drop_handler()
                .on_navigation(trusted)
                .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
                .build()
                .ok()
        });
        if let Some(window) = window {
            if window.is_minimized().unwrap_or(false) {
                let _ = window.unminimize();
            }
            let _ = window.show();
            let _ = window.set_focus();
        } else {
            fallback()
        }
        OPENING.store(false, Ordering::Release);
    });
}

pub(super) fn request_exit() -> bool {
    if FAILED.load(Ordering::Acquire) {
        return false;
    }
    let listener = {
        let mut signal = EXIT_SIGNAL.lock().unwrap();
        match &*signal {
            ExitSignal::Ready(channel) => Some(channel.clone()),
            _ => {
                *signal = ExitSignal::Pending;
                None
            }
        }
    };
    if let Some(channel) = listener {
        let _ = channel.send(());
    }
    open()
}

pub(super) fn open() -> bool {
    if FAILED.load(Ordering::Acquire) {
        return false;
    }
    if let Some(app) = APP.get() {
        display(app.clone());
        return true;
    }
    if STARTED.swap(true, Ordering::AcqRel) {
        return true;
    }
    if std::thread::Builder::new()
        .name("jmux-desktop".into())
        .spawn(|| {
            tauri::async_runtime::set(host().runtime.clone());
            let Ok(app) = tauri::Builder::default()
                .any_thread()
                .invoke_handler(tauri::generate_handler![desktop])
                .build(tauri::generate_context!())
            else {
                fallback();
                return;
            };
            app.run_return(|handle, event| match event {
                RunEvent::Ready => {
                    let _ = APP.set(handle.clone());
                    if host().hwnd.load(Ordering::Acquire) == 0 {
                        handle.exit(0)
                    } else {
                        display(handle.clone())
                    }
                }
                RunEvent::WindowEvent {
                    event: WindowEvent::Destroyed,
                    ..
                } => {
                    *EXIT_SIGNAL.lock().unwrap() = ExitSignal::Idle;
                    tickets::cancel()
                }
                RunEvent::ExitRequested {
                    code: None, api, ..
                } => api.prevent_exit(),
                _ => {}
            });
        })
        .is_err()
    {
        fallback()
    }
    true
}
pub(super) fn lock_screen() {
    tickets::cancel();
    if let Some(window) = APP.get().and_then(|app| app.get_webview_window(LABEL)) {
        let _ = window.destroy();
    }
}
pub(super) fn shutdown() {
    tickets::cancel();
    if let Some(app) = APP.get() {
        app.exit(0);
    }
}

#[test]
fn desktop_origin() {
    for (url, ok) in [
        ("https://tauri.localhost/", true),
        ("https://tauri.localhost/index.html", true),
        ("http://tauri.localhost/", false),
        ("https://tauri.localhost/other", false),
        ("https://tauri.localhost.example/", false),
        ("https://tauri.localhost:9000/", false),
    ] {
        assert_eq!(trusted(&tauri::Url::parse(url).unwrap()), ok);
    }
}
