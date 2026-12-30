//! 仅供 Windows 本机用户启动。网页和手机不能调用此入口。
pub(crate) mod lifetime;
use super::CodexTasks;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::{
    ffi::OsString,
    io,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS},
    Storage::Packaging::Appx::{GetPackagePathByFullName, GetPackagesByPackageFamily},
};

fn unavailable() -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        "无法确认当前用户安装的官方 Codex 桌面包。",
    )
}

// 从当前登录用户的 MSIX 包注册信息获取目录，不信任当前工作目录或 PATH 中的同名程序。
pub(crate) fn package_dir() -> io::Result<PathBuf> {
    let family: Vec<u16> = "OpenAI.Codex_2p2nqsd0c76g0\0".encode_utf16().collect();
    let (mut count, mut size) = (0, 0);
    // SAFETY: 首次查询长度，随后按 UTF-16 单元数提供缓冲区。只接受单个已注册包。
    unsafe {
        let code = GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
        );
        if code != ERROR_INSUFFICIENT_BUFFER || count != 1 || !(2..=32768).contains(&size) {
            return Err(unavailable());
        }
        let mut buffer = vec![0u16; size as usize];
        let mut name = std::ptr::null_mut();
        if GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            &mut name,
            &mut size,
            buffer.as_mut_ptr(),
        ) != ERROR_SUCCESS
            || count != 1
            || name != buffer.as_mut_ptr()
        {
            return Err(unavailable());
        }
        let mut path = vec![0u16; 32768];
        let mut len = path.len() as u32;
        if GetPackagePathByFullName(name, &mut len, path.as_mut_ptr()) != ERROR_SUCCESS
            || !(2..=32768).contains(&len)
        {
            return Err(unavailable());
        }
        let app = PathBuf::from(OsString::from_wide(&path[..len as usize - 1])).join("app");
        if !app.is_absolute() || !app.join("ChatGPT.exe").is_file() {
            return Err(unavailable());
        }
        Ok(app)
    }
}

const LINK: &str = "JMUX_DESKTOP_LINK";

fn program(path: PathBuf) -> std::process::Command {
    let mut cmd = crate::provider_cli::Program {
        exe: path,
        script: None,
    }
    .command();
    cmd.env_remove("CODEX_APP_SERVER_WS_URL")
        .env_remove("CODEX_CLI_PATH");
    cmd
}

// 两条管道都必须来自同一个登录用户的官方桌面宿主。
fn desktop_pipes(app: &Path, read_startup_config: bool) -> io::Result<OwnedHandle> {
    use windows_sys::Win32::{
        Storage::FileSystem::{GetFileType, FILE_TYPE_CHAR, FILE_TYPE_PIPE},
        System::Pipes::GetNamedPipeServerProcessId,
    };
    let input = io::stdin().as_raw_handle();
    // Codex 读启动配置时会把 stdin 换成 NUL。此时改用 stderr 核对第二条管道。
    // SAFETY: 只查询进程启动时已继承的句柄，不移交所有权。
    let first = if read_startup_config && unsafe { GetFileType(input) } == FILE_TYPE_CHAR {
        io::stderr().as_raw_handle()
    } else {
        input
    };
    let mut peer = 0;
    for pipe in [first, io::stdout().as_raw_handle()] {
        let mut pid = 0;
        // SAFETY: 只查询进程启动时已继承的管道句柄，不移交所有权。
        if unsafe { GetFileType(pipe) } != FILE_TYPE_PIPE
            || unsafe { GetNamedPipeServerProcessId(pipe, &mut pid) } == 0
            || pid == 0
            || (peer != 0 && pid != peer)
        {
            return Err(unavailable());
        }
        peer = pid;
    }
    official_process(peer, app)
}

fn official_process(peer: u32, app: &Path) -> io::Result<OwnedHandle> {
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: 查询权限，仅在非空时取得所有权，核验期间保持引用。
    let process = unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, peer);
        if handle.is_null() {
            return Err(unavailable());
        }
        OwnedHandle::from_raw_handle(handle)
    };
    let mut path = vec![0u16; 32768];
    let mut len = path.len() as u32;
    // SAFETY: 传入有效的进程句柄、缓冲区和 UTF-16 容量。
    if !crate::windows_data::same_user(&process)
        || unsafe {
            QueryFullProcessImageNameW(process.as_raw_handle(), 0, path.as_mut_ptr(), &mut len)
        } == 0
        || len as usize > path.len()
    {
        return Err(unavailable());
    }
    let image = String::from_utf16(&path[..len as usize]).map_err(|_| unavailable())?;
    let expected = app.join("ChatGPT.exe");
    if !image.eq_ignore_ascii_case(&expected.to_string_lossy()) {
        // MSIX 注册路径可能经由系统重定向，进程映像路径则在实际安装卷上。
        let actual = std::fs::canonicalize(&image).map_err(|_| unavailable())?;
        let expected = std::fs::canonicalize(expected).map_err(|_| unavailable())?;
        if !actual
            .to_string_lossy()
            .eq_ignore_ascii_case(&expected.to_string_lossy())
        {
            return Err(unavailable());
        }
    }
    Ok(process)
}

fn session(args: &[String]) -> bool {
    args.iter().any(|a| a == "app-server")
        && !args.iter().any(|a| {
            matches!(
                a.as_str(),
                "--startup-oauth"
                    | "--print-startup-config"
                    | "--version"
                    | "--help"
                    | "--startup-sign-out"
                    | "proxy"
                    | "daemon"
                    | "generate-ts"
                    | "generate-json-schema"
            )
        })
}

fn run_child(args: &[String], gen: [u32; 5]) -> io::Result<i32> {
    let app = package_dir()?;
    let read_startup_config = args.iter().any(|arg| arg == "app-server")
        && args.iter().any(|arg| arg == "--print-startup-config");
    let _peer = desktop_pipes(&app, read_startup_config)?;
    let exe = app.join("resources/codex.exe");
    if !session(args) {
        // 专用启动协商和认证走桌面包自己的 CLI，不经过通用 RPC 转换。
        let status = program(exe).args(args).status()?;
        return Ok(status.code().unwrap_or(1));
    }
    if args
        .iter()
        .any(|s| s == "--listen" || s.starts_with("--listen="))
    {
        return Err(unavailable());
    }
    // 子进程尚未创建线程。只固定此进程调用的官方代理，防止 PATH 递归指回自身。
    std::env::set_var("JMUX_CLI_PATH", exe.parent().ok_or_else(unavailable)?);
    std::env::remove_var("CODEX_CLI_PATH");
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(super::desktop_bridge::forward(gen))?;
    Ok(0)
}

pub(crate) fn child(args: &[String]) -> Option<i32> {
    let link = std::env::var_os(LINK)?;
    Some(
        link.to_str()
            .and_then(|s| serde_json::from_str(s).ok())
            .and_then(|g| run_child(args, g).ok())
            .unwrap_or(1),
    )
}

async fn preferred(client: &CodexTasks) -> Option<[u32; 5]> {
    let (_pins, generation) = client.resume_endpoint().ok()?;
    if client.control_status().await != "ready" {
        return None;
    }
    let (_, current) = client.resume_endpoint().ok()?;
    (current == generation).then_some(generation)
}

// 标记只反映同一用户、同一代端点的桥接进程是否在线。任务权限仍由 App Server 判断。
fn bridge_name(generation: [u32; 5]) -> Vec<u16> {
    format!(r"Local\JMux.Codex.{generation:?}")
        .encode_utf16()
        .chain([0])
        .collect()
}

pub(super) fn mark_connected(
    generation: [u32; 5],
) -> io::Result<(OwnedHandle, Option<OwnedHandle>)> {
    Ok((
        create_marker(&bridge_name(generation))?,
        lifetime::confirm(),
    ))
}

fn create_marker(name: &[u16]) -> io::Result<OwnedHandle> {
    use windows_sys::Win32::System::Threading::CreateMutexW;
    crate::windows_data::with_user_acl(|acl| {
        // SAFETY: 仅持有具名对象的句柄，转发连接结束时自动释放。
        let handle = unsafe { CreateMutexW(acl, 0, name.as_ptr()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    })
}

pub(crate) fn connected(client: &CodexTasks) -> bool {
    let Ok((_pins, generation)) = client.resume_endpoint() else {
        return false;
    };
    has_marker(&bridge_name(generation))
}

fn has_marker(name: &[u16]) -> bool {
    use windows_sys::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
    // SAFETY: 名称以 NUL 结尾，只查询存在性，非空句柄立即归还。
    unsafe {
        let handle = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr());
        if handle.is_null() {
            return false;
        }
        drop(OwnedHandle::from_raw_handle(handle));
    }
    true
}

/// 管理窗口明确要求共享时，缺少端点就启动内置服务，不能悄悄打开独立桌面。
pub(crate) async fn launch_shared() -> Result<(), &'static str> {
    let client = CodexTasks::new();
    let app = package_dir().map_err(|_| "请先安装 Windows 版 Codex 桌面应用。")?;
    let (generation, _owned) = ensure_local(&client)
        .await
        .map_err(|_| "共享服务未就绪，请检查 Codex 服务和 CLI 搜索路径。")?;
    let mut child = open(app, Some(generation))
        .await
        .map_err(|_| "无法打开 Codex 共享桌面。")?;
    for _ in 0..60 {
        if connected(&client) {
            return Ok(());
        }
        if matches!(child.try_wait(), Ok(Some(_))) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Err("尚未连接共享桌面。请先结束当前任务并完全退出 Codex，再点「打开共享桌面」。")
}

/// 用户显式请求的前台服务，使用当前用户的本机控制端点。
pub(crate) async fn serve() -> io::Result<()> {
    let client = CodexTasks::new();
    let mut child = tokio::process::Command::from(local_server_command(&client).await?)
        .kill_on_drop(true)
        .spawn()?;
    eprintln!("已请求启动 Codex 本地共享服务。请保留此窗口，结束前先确认任务已完成。");
    if !child.wait().await?.success() {
        return Err(io::Error::other("本地服务已异常退出。"));
    }
    Ok(())
}

pub(crate) async fn launch() -> io::Result<()> {
    let client = CodexTasks::new();
    open(package_dir()?, preferred(&client).await)
        .await
        .map(|_| ())
}

async fn open(app: PathBuf, generation: Option<[u32; 5]>) -> io::Result<tokio::process::Child> {
    let mut cmd = program(app.join("ChatGPT.exe"));
    let owner = (generation.is_some() && crate::windows_tray::automatic_projects())
        .then(uuid::Uuid::new_v4);
    if let Some(id) = owner {
        cmd.env(lifetime::OWNER, id.to_string());
    }
    if let Some(generation) = generation {
        cmd.env("CODEX_CLI_PATH", std::env::current_exe()?)
            .env(LINK, serde_json::to_string(&generation)?);
        println!("本机控制端点已就绪，正在请求共享桌面会话。已经打开的窗口不会切换。");
    } else {
        eprintln!("共享服务未就绪，按原桌面模式打开。手机不能控制这些运行中的任务。");
    }
    if let Some(profile) = std::env::var_os("CODEX_ELECTRON_USER_DATA_PATH") {
        let path = Path::new(&profile);
        if !path.is_absolute() {
            return Err(unavailable());
        }
        let mut arg = OsString::from("--user-data-dir=");
        arg.push(path);
        cmd.arg(arg);
    }
    cmd.current_dir(&app)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut child = tokio::process::Command::from(cmd).spawn()?;
    println!("桌面启动进程 PID={}", child.id().ok_or_else(unavailable)?);
    if let Ok(status) = tokio::time::timeout(Duration::from_secs(3), child.wait()).await {
        if !status?.success() {
            return Err(io::Error::other("启动进程异常退出。"));
        }
        eprintln!("桌面进程已退出或已有窗口。若要切换共享，请在保存工作并完全退出后重新打开。");
    } else if let Some(id) = owner {
        // 单实例转交后立即退出的启动器不能覆盖已接入的桌面。
        lifetime::remember(id, &child);
    }
    Ok(child)
}

// 安装版托盘默认开启共享，命令行仍区分交互和后台启动。
fn enabled(setting: Option<&std::ffi::OsStr>, interactive: bool) -> bool {
    match setting {
        None => interactive,
        Some(value) => value == "1",
    }
}

pub(crate) struct OwnedServer {
    process: tokio::process::Child,
    generation: [u32; 5],
    desktop: Option<tokio::process::Child>,
}

impl OwnedServer {
    // 不结束现有守护进程，也不在退出手机服务时中断仍在使用的桌面和会话。
    pub(crate) async fn on_exit(mut self, client: &CodexTasks) {
        if !matches!(self.process.try_wait(), Ok(None)) {
            return;
        }
        let gui_alive = self
            .desktop
            .as_mut()
            .is_some_and(|gui| !matches!(gui.try_wait(), Ok(Some(_))));
        if !gui_alive && preferred(client).await == Some(self.generation) {
            let idle = client
                .rpc("thread/loaded/list", serde_json::json!({"limit":1}))
                .await
                .is_ok_and(|value| {
                    value["data"].as_array().is_some_and(Vec::is_empty)
                        && value["nextCursor"].is_null()
                });
            if idle {
                let _ = self.process.kill().await;
                return;
            }
        }
        eprintln!("保留正在使用或状态未确认的 Codex 本地服务，下次启动将优先复用。");
    }
}

async fn local_server_command(client: &CodexTasks) -> io::Result<std::process::Command> {
    let cli = crate::provider_cli::codex_control().await.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "未找到可连接本机控制端点的原生 Codex CLI。",
        )
    })?;
    client.check_local_startup()?;
    let mut cmd = program(cli.exe.clone());
    cmd.args(["app-server", "--listen", "unix://"])
        .current_dir(cli.exe.parent().ok_or_else(unavailable)?);
    Ok(cmd)
}

async fn ensure_local(client: &CodexTasks) -> io::Result<([u32; 5], Option<OwnedServer>)> {
    static START: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = START.lock().await;
    if let Some(generation) = preferred(client).await {
        return Ok((generation, None));
    }
    match start_local(client).await {
        Ok(server) => Ok((server.generation, Some(server))),
        Err(err) => preferred(client)
            .await
            .map(|generation| (generation, None))
            .ok_or(err),
    }
}

async fn start_local(client: &CodexTasks) -> io::Result<OwnedServer> {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    let mut cmd = local_server_command(client).await?;
    cmd.creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut process = tokio::process::Command::from(cmd)
        .kill_on_drop(false)
        .spawn()?;
    let start = tokio::time::Instant::now();
    while start.elapsed() < Duration::from_secs(12) {
        if process.try_wait()?.is_some() {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        if let Some(generation) = preferred(client).await {
            if process.try_wait()?.is_some() {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            return Ok(OwnedServer {
                process,
                generation,
                desktop: None,
            });
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    // Only recover this child when the endpoint still has no listener.
    if client.check_local_startup().is_ok() {
        let _ = process.kill().await;
    }
    Err(io::ErrorKind::TimedOut.into())
}

pub(crate) async fn on_start(client: &CodexTasks, args: &[String]) -> Option<OwnedServer> {
    use std::io::IsTerminal;
    let open_desktop = enabled(
        std::env::var_os("JMUX_CODEX_DESKTOP").as_deref(),
        args.first().is_some_and(|arg| arg == "tray")
            || (!args.iter().any(|arg| arg == "--autostart")
                && (io::stdin().is_terminal() || args.iter().any(|arg| arg == "--interactive"))),
    );
    if crate::workspace::windows::workspaces().is_none() {
        return None;
    }
    let (generation, mut owned) = match ensure_local(client).await {
        Ok((generation, owned)) => {
            println!(
                "{}",
                if owned.is_some() {
                    "已启动并验证 Codex 本地共享服务。"
                } else {
                    "复用已就绪的本机 Codex 共享端点。"
                }
            );
            (Some(generation), owned)
        }
        Err(err) => {
            eprintln!("Codex 本地共享服务暂不可用，{err}");
            (None, None)
        }
    };
    if open_desktop
        && !lifetime::attached()
        && (generation.is_some() || !crate::windows_tray::automatic_projects())
    {
        if let Ok(app) = package_dir() {
            match open(app, generation).await {
                Ok(child) => {
                    if let Some(server) = &mut owned {
                        server.desktop = Some(child);
                    }
                }
                Err(_) => eprintln!("未能打开 Codex 桌面应用。"),
            }
        }
    }
    owned
}

pub(crate) async fn watch_local(state: &crate::state::AppState, owned: &mut Option<OwnedServer>) {
    let mut previous = None;
    let mut delay = Duration::from_secs(12);
    loop {
        tokio::time::sleep(delay).await;
        if crate::workspace::windows::workspaces().is_none() {
            continue;
        }
        let client = &state.codex;
        let mut status = client.control_status().await;
        if status == "offline" && client.check_local_startup().is_ok() {
            match ensure_local(client).await {
                Ok((_, replacement)) => {
                    if let Some(replacement) = replacement {
                        *owned = Some(replacement);
                    }
                    status = "ready";
                    println!("Codex 本机控制服务已恢复。");
                }
                Err(err) => eprintln!("Codex 本机控制服务恢复失败：{err}"),
            }
        }
        if previous != Some(status) {
            state.broadcast_event(serde_json::json!({"type":"capabilities_changed"}));
            previous = Some(status);
        }
        delay = if status == "ready" {
            Duration::from_secs(12)
        } else {
            (delay * 2).min(Duration::from_secs(60))
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_auto_policy() {
        assert!(enabled(None, true));
        assert!(!enabled(None, false));
        assert!(enabled(Some("1".as_ref()), false));
        assert!(!enabled(Some("0".as_ref()), true));
        assert!(!enabled(Some("invalid".as_ref()), true));
    }

    #[tokio::test]
    async fn desktop_fallback() {
        let mut client = CodexTasks::new();
        client.socket_path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        assert!(preferred(&client).await.is_none());
    }
    #[tokio::test]
    #[ignore = "tests/windows_desktop.py --service-recovery 在临时 Codex 目录中执行"]
    async fn tray_service_recovery() {
        let client = CodexTasks::new();
        let socket = PathBuf::from(std::env::var_os("JMUX_TEST_CODEX_SOCKET").unwrap());
        assert_eq!(client.socket_path, socket);
        let temp = std::env::temp_dir();
        assert!(socket.starts_with(temp.parent().unwrap()));
        assert!(!socket.exists());
        std::fs::create_dir(socket.parent().unwrap()).unwrap();
        std::fs::write(&socket, b"fixture").unwrap();
        assert_eq!(
            ensure_local(&client).await.err().unwrap().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(std::fs::read(&socket).unwrap(), b"fixture");
        std::fs::remove_file(&socket).unwrap();
        std::fs::remove_dir(socket.parent().unwrap()).unwrap();

        crate::windows_tray::enable_automatic_projects_for_test();
        let args = ["tray".to_owned(), "--autostart".to_owned()];
        let mut first = on_start(&client, &args).await.expect("启动缺失的共享服务");
        assert!(first.desktop.is_none());
        assert_eq!(preferred(&client).await, Some(first.generation));
        assert_eq!(
            client.check_local_startup().unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert!(on_start(&client, &args).await.is_none());
        assert_eq!(preferred(&client).await, Some(first.generation));
        assert!(matches!(first.process.try_wait(), Ok(None)));
        first.process.kill().await.unwrap();
        assert!(socket.exists(), "强制结束后应留下 socket 来验证恢复路径");
        client
            .check_local_startup()
            .expect("本机所有者的残留 socket 拒绝连接");
        let (mut state, db_dir) = crate::tests::test_state();
        std::sync::Arc::get_mut(&mut state)
            .unwrap()
            .codex
            .socket_path = socket;
        let mut events = state.events.subscribe();
        let mut recovered = None;
        tokio::select! {
            () = watch_local(&state, &mut recovered) => unreachable!(),
            value = tokio::time::timeout(Duration::from_secs(30), events.recv()) => {
                assert_eq!(value.unwrap().unwrap(), r#"{"type":"capabilities_changed"}"#);
            }
        }
        let second = recovered.expect("运行中的 JMux 应恢复拒绝连接的共享服务");
        assert!(second.desktop.is_none());
        assert_ne!(second.generation, first.generation);
        assert_eq!(preferred(&client).await, Some(second.generation));
        second.on_exit(&client).await;
        drop(state);
        std::fs::remove_dir_all(db_dir).unwrap();
    }

    #[test]
    fn desktop_startup_helpers() {
        let main = [
            "-c",
            "features.code_mode_host=true",
            "app-server",
            "--analytics-default-enabled",
        ]
        .map(str::to_owned);
        assert!(session(&main));
        for flag in [
            "--startup-oauth",
            "--print-startup-config",
            "--startup-sign-out",
            "--help",
            "proxy",
            "daemon",
        ] {
            let mut args = main.to_vec();
            args.push(flag.to_owned());
            assert!(!session(&args));
        }
        assert!(!session(&["--version".into()]));
    }
}
