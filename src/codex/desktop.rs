//! 仅供 Windows 本机用户启动。网页和手机不能调用此入口。
pub(crate) mod lifetime;
use super::{windows_control, CodexTasks};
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

// 从主应用的注册别名启动，让 Windows 按与开始菜单相同的包身份选择任务栏图标。
// 不通过 PATH 解析。启动前核对 AppExecLink 的包族、应用 ID 和已注册的实际目标。
fn desktop_alias(app: &Path) -> Option<(PathBuf, std::fs::File)> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::{Storage::FileSystem::*, System::IO::DeviceIoControl};
    const FSCTL_GET_REPARSE_POINT: u32 = 0x900a8;
    const APP_EXEC_LINK: u32 = 0x8000001b;
    let family = "OpenAI.Codex_2p2nqsd0c76g0";
    let path = PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
        .join(r"Microsoft\WindowsApps")
        .join(family)
        .join("chatgpt-desktop.exe");
    if !path.is_absolute() {
        return None;
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&path)
        .ok()?;
    let mut data = [0u8; 16384];
    let mut n = 0;
    // SAFETY: 同步读取固定句柄的重解析数据，缓冲区和长度在调用期间有效。
    if unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_GET_REPARSE_POINT,
            std::ptr::null(),
            0,
            data.as_mut_ptr().cast(),
            data.len() as u32,
            &mut n,
            std::ptr::null_mut(),
        )
    } == 0
        || data[..4] != APP_EXEC_LINK.to_le_bytes()
    {
        return None;
    }
    // 八字节重解析头和四字节版本之后为 NUL 分隔的 UTF-16 字符串。
    let units: Vec<_> = data
        .get(12..n as usize)?
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    let mut fields = units.split(|&c| c == 0).map(OsString::from_wide);
    (fields.next()? == family
        && fields.next()? == "OpenAI.Codex_2p2nqsd0c76g0!App"
        && PathBuf::from(fields.next()?) == app.join("ChatGPT.exe"))
    .then_some((path, file))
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

// 两条标准流都必须来自同一个登录用户的官方桌面宿主。不会在回环接口上开放原始 RPC。
fn desktop_pipes(app: &Path, args: &[String]) -> io::Result<(OwnedHandle, bool)> {
    use windows_sys::Win32::{
        Storage::FileSystem::{GetFileType, FILE_TYPE_PIPE},
        System::Pipes::GetNamedPipeServerProcessId,
    };
    let input = io::stdin().as_raw_handle();
    // 非交互式配置查询可能不带输入管道。此时只接受同一官方宿主的两条输出管道，
    // 并在下方把内置 CLI 的输入固定为 NUL。OAuth、退出登录及会话仍要求双向管道。
    // SAFETY: 只读取标准输入句柄的类型。
    let no_input = print_startup_config(args) && unsafe { GetFileType(input) } != FILE_TYPE_PIPE;
    let second = if no_input {
        io::stderr().as_raw_handle()
    } else {
        input
    };
    let mut peer = 0;
    for pipe in [second, io::stdout().as_raw_handle()] {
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
    Ok((official_process(peer, app)?, no_input))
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
    if !image.eq_ignore_ascii_case(&app.join("ChatGPT.exe").to_string_lossy()) {
        return Err(unavailable());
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

fn print_startup_config(args: &[String]) -> bool {
    let mut args = args.iter().map(String::as_str);
    if args.next() != Some("app-server") {
        return false;
    }
    let mut print = false;
    while let Some(arg) = args.next() {
        match arg {
            "--print-startup-config" => print = true,
            "--startup-client-info" if args.next().is_some_and(|v| !v.starts_with('-')) => {}
            _ => return false,
        }
    }
    print
}

fn shared_args(args: &[String]) -> bool {
    !args
        .iter()
        .any(|s| matches!(s.as_str(), "--listen" | "--stdio" | "--") || s.starts_with("--listen="))
}

// 对照该版本官方主应用在未指定 CODEX_CLI_PATH 时创建的命令。
// 其他版本以及原生已指定的值完全由桌面决定，不能把功能开关当作工具授权。
fn desktop_args(app: &Path, home: &Path, args: &[String]) -> Vec<OsString> {
    let mut result: Vec<OsString> = args.iter().map(OsString::from).collect();
    let runtime = app.join(r"resources\cua_node\bin\node_repl.exe");
    if app.parent().and_then(Path::file_name)
        != Some("OpenAI.Codex_26.1218.14179.0_x64__2p2nqsd0c76g0".as_ref())
        || !runtime.is_file()
        || !home.is_absolute()
    {
        return result;
    }
    if !args
        .iter()
        .any(|v| v.contains("features.windows_sandbox_service="))
    {
        result.extend(["-c".into(), "features.windows_sandbox_service=true".into()]);
    }
    if !args.windows(3).any(|v| {
        v[0] == "--plugin-mcp-launch-cwd"
            && v[1] == "unified-computer-use@openai-bundled"
            && v[2] == "cua_repl"
    }) {
        result.extend([
            "--plugin-mcp-launch-cwd".into(),
            "unified-computer-use@openai-bundled".into(),
            "cua_repl".into(),
            home.into(),
        ]);
    }
    for name in ["node_repl", "artifact_session"] {
        if !args
            .windows(2)
            .any(|v| v[0] == "--mcp-launch-cwd" && v[1] == name)
        {
            result.extend([
                "--mcp-launch-cwd".into(),
                name.into(),
                runtime.clone().into_os_string(),
                home.into(),
            ]);
        }
    }
    result
}

fn run_child(args: &[String], gen: Option<[u32; 5]>) -> io::Result<i32> {
    let app = package_dir()?;
    let (_peer, no_input) = desktop_pipes(&app, args).inspect_err(|_| {
        eprintln!("JMux: desktop pipe verification failed");
    })?;
    let exe = app.join("resources/codex.exe");
    if !session(args) {
        // 专用启动协商和认证走桌面包自己的 CLI，不经过通用 RPC 转换。
        let mut helper = program(exe);
        if no_input {
            helper.stdin(std::process::Stdio::null());
        }
        let status = helper.args(args).status().inspect_err(|_| {
            eprintln!("JMux: bundled Codex helper failed to start");
        })?;
        return Ok(status.code().unwrap_or(1));
    }
    if !shared_args(args) {
        return Err(unavailable());
    }
    // 子进程尚未创建线程。只固定此进程调用的官方代理，防止 PATH 递归指回自身。
    std::env::set_var("JMUX_CLI_PATH", exe.parent().ok_or_else(unavailable)?);
    std::env::remove_var("CODEX_CLI_PATH");
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            if let Some(generation) = gen {
                // 命令行显式连接保留原语义。托盘启动不能把本次桌面授权交给旧服务。
                let Some(owner) = std::env::var_os(lifetime::OWNER) else {
                    return super::desktop_bridge::forward(generation).await;
                };
                let id = owner
                    .to_str()
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(unavailable)?;
                windows_control::prepare_desktop(id)?;
            }
            // 只有经双管道验证的官方宿主才可带入本次启动参数和浏览器授权环境。
            let client = CodexTasks::new();
            let server =
                start_local(&client, &desktop_args(&app, &super::codex_home(), args)).await?;
            let result = super::desktop_bridge::forward(server.generation).await;
            server.on_exit(&client).await;
            result
        })?;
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
    marked(generation)
}

pub(super) fn marked(generation: [u32; 5]) -> bool {
    has_marker(&bridge_name(generation))
}

// 配置重启和托盘重新打开时，只认仍有桌面和桥接双重标识的同用户端点。
fn recover_desktop() {
    let dir = super::codex_home().join("jmux-control");
    if crate::windows_data::verify_private_path(&dir, false).is_err() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(id) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.parse().ok())
        else {
            continue;
        };
        if path == windows_control::desktop_socket(id)
            && lifetime::active(id)
            && windows_control::select_desktop(id)
        {
            break;
        }
    }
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
    // 上一私有端点关闭后也必须为下一次启动分配新端点，不能退回已占用的默认服务。
    let generation = match windows_control::selected_generation() {
        Some(previous) => Some(previous),
        None => preferred(&client).await,
    };
    if generation.is_none() {
        check_start(&client)
            .await
            .map_err(|_| "无法确认共享端点已停止，请检查服务和当前用户权限。")?;
    }
    let owner = uuid::Uuid::new_v4();
    let mut child = open(app, Link::Shared(generation, Some(owner)))
        .await
        .map_err(|_| "无法打开 Codex 共享桌面。")?;
    for _ in 0..120 {
        if generation.is_some() && lifetime::active(owner) {
            windows_control::select_desktop(owner);
        }
        if connected(&client) {
            crate::windows_tray::notify_capabilities_changed();
            return Ok(());
        }
        if matches!(child.try_wait(), Ok(Some(_))) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Err("尚未连接共享桌面。请先结束当前任务并完全退出 Codex，再点「打开共享桌面」。")
}

/// 用户显式请求的前台服务。只调用桌面包内置程序，既不安装托管包，也不接管已有服务。
pub(crate) async fn serve() -> io::Result<()> {
    let client = CodexTasks::new();
    check_start(&client).await?;
    let cli = package_dir()?.join("resources/codex.exe");
    let mut child = tokio::process::Command::from(program(cli))
        .args(["app-server", "--listen", "unix://"])
        .kill_on_drop(true)
        .spawn()?;
    eprintln!("已请求启动桌面包内置的本地服务。请保留此窗口，结束前先确认任务已完成。");
    if !child.wait().await?.success() {
        return Err(io::Error::other("本地服务已异常退出。"));
    }
    Ok(())
}

pub(crate) async fn launch() -> io::Result<()> {
    let client = CodexTasks::new();
    open(
        package_dir()?,
        preferred(&client)
            .await
            .map_or(Link::Independent, |g| Link::Shared(Some(g), None)),
    )
    .await
    .map(|_| ())
}

enum Link {
    Independent,
    // 首次启动由桌面桥接创建服务。复用时仍锁定已有端点代次。
    Shared(Option<[u32; 5]>, Option<uuid::Uuid>),
}

async fn open(app: PathBuf, link: Link) -> io::Result<tokio::process::Child> {
    let alias = desktop_alias(&app);
    let owner = match link {
        Link::Shared(_, id) => id,
        Link::Independent => None,
    };
    let spawn = |exe| -> io::Result<tokio::process::Child> {
        let mut cmd = program(exe);
        if let Some(id) = owner {
            cmd.env(lifetime::OWNER, id.to_string());
        }
        if let Link::Shared(generation, _) = link {
            cmd.env("CODEX_CLI_PATH", std::env::current_exe()?)
                .env(LINK, serde_json::to_string(&generation)?);
            if generation.is_some() {
                println!("本机控制端点已就绪。");
            }
            println!("正在请求共享桌面会话。已经打开的窗口不会切换。");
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
        tokio::process::Command::from(cmd).spawn()
    };
    // 注册别名在系统更新或用户目录重定向后可能无法执行。仅在未创建进程时回退。
    let mut child = match alias {
        Some((path, _pin)) => spawn(path).or_else(|_| spawn(app.join("ChatGPT.exe")))?,
        None => spawn(app.join("ChatGPT.exe"))?,
    };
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

// 只允许官方 App Server 在自己的启动锁下回收失效的套接字。JMux 不删除文件。
// 控制 RPC 失败也可能只是服务繁忙，须在固定同一可信端点期间两次确认拒绝连接。
async fn check_start(client: &CodexTasks) -> io::Result<()> {
    use socket2::{Domain, SockAddr, Socket, Type};

    let path = windows_control::selected_path(&client.socket_path);
    if !path.try_exists()? {
        return Ok(());
    }
    let (_pins, _) = client
        .resume_endpoint()
        .map_err(|_| io::ErrorKind::PermissionDenied)?;
    let address = SockAddr::unix(&path)?;
    for attempt in 0..2 {
        if attempt != 0 {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let socket = Socket::new(Domain::UNIX, Type::STREAM, None)?;
        match socket.connect_timeout(&address, Duration::from_millis(500)) {
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {}
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "已有控制端点，无法确认服务已停止。",
                ));
            }
        }
    }
    Ok(())
}

// 桌面会将 CLI 覆盖路径写入浏览器运行时配置。只修正指向当前桥接的值，
// 仅当前服务生效，不修改用户配置或创建缺少启动命令的 MCP 服务。
fn browser_cli(config: &str, bridge: &Path, cli: &Path) -> Option<String> {
    let config = config.parse::<toml::Table>().ok()?;
    let node = config.get("mcp_servers")?.get("node_repl")?;
    node.get("command")?.as_str()?;
    let configured = node.get("env")?.get("CODEX_CLI_PATH")?.as_str()?;
    if Path::new(configured) != bridge {
        return None;
    }
    Some(format!(
        "mcp_servers.node_repl.env.CODEX_CLI_PATH={}",
        serde_json::to_string(cli).ok()?
    ))
}

async fn start_local(client: &CodexTasks, args: &[OsString]) -> io::Result<OwnedServer> {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    let cli = crate::provider_cli::codex_control()
        .await
        .ok_or_else(unavailable)?;
    check_start(client).await?;
    let mut cmd = program(cli.exe.clone());
    cmd.args(args);
    if let Ok(config) = std::fs::read_to_string(super::codex_home().join("config.toml")) {
        if let Some(setting) = browser_cli(&config, &std::env::current_exe()?, &cli.exe) {
            cmd.arg("-c").arg(setting);
        }
    }
    let path = windows_control::selected_path(&client.socket_path);
    cmd.arg("--listen")
        .arg(windows_control::address(&path, &client.socket_path))
        .current_dir(cli.exe.parent().ok_or_else(unavailable)?)
        .creation_flags(CREATE_NO_WINDOW)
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
    // 仅回收尚未向桌面或手机提供服务的启动失败子进程。
    let _ = process.kill().await;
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

    if crate::windows_tray::automatic_projects() {
        recover_desktop();
    }
    if open_desktop && !lifetime::attached() && crate::windows_tray::automatic_projects() {
        // 登录时 MSIX 注册和本机服务可能尚未就绪。后台等待，不阻塞手机连接。
        let login = args.iter().any(|arg| arg == "--autostart");
        tokio::spawn(async move {
            for delay in if login { &[0, 3, 8, 15][..] } else { &[0][..] } {
                tokio::time::sleep(Duration::from_secs(*delay)).await;
                if lifetime::attached()
                    || connected(&CodexTasks::new())
                    || launch_shared().await.is_ok()
                {
                    return;
                }
            }
            eprintln!("未能连接共享桌面，请从「会话」重试。");
            let client = CodexTasks::new();
            if preferred(&client).await.is_none()
                && start_local(&client, &["app-server".into()]).await.is_ok()
            {
                crate::windows_tray::notify_capabilities_changed();
            }
        });
        return None;
    }
    let mut owned = None;
    let mut generation = preferred(client).await;
    if generation.is_none() {
        if let Ok(server) = start_local(client, &["app-server".into()]).await {
            println!("已启动 Codex 本地共享服务。");
            generation = Some(server.generation);
            owned = Some(server);
        }
    }
    if open_desktop && !lifetime::attached() {
        if let Ok(app) = package_dir() {
            let link = generation.map_or(Link::Independent, |g| Link::Shared(Some(g), None));
            if let (Ok(child), Some(server)) = (open(app, link).await, &mut owned) {
                server.desktop = Some(child);
            }
        }
    }
    owned
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "需要安装具有应用执行别名的 Windows 桌面包"]
    fn desktop_registered_alias() {
        assert!(desktop_alias(&package_dir().unwrap()).is_some());
    }

    #[test]
    fn desktop_browser_cli_is_scoped_to_bridge() {
        let bridge = Path::new(r"C:\JMux\jmux.exe");
        let cli = Path::new(r"C:\Official App\codex.exe");
        let config = r#"[mcp_servers.node_repl]
command = 'node_repl.exe'
[mcp_servers.node_repl.env]
CODEX_CLI_PATH = 'C:\JMux\jmux.exe'"#;
        let setting = browser_cli(config, bridge, cli)
            .unwrap()
            .parse::<toml::Table>()
            .unwrap();
        assert_eq!(
            setting["mcp_servers"]["node_repl"]["env"]["CODEX_CLI_PATH"].as_str(),
            cli.to_str()
        );
        assert!(browser_cli(config, cli, bridge).is_none());
        assert!(browser_cli("", bridge, cli).is_none());
    }

    #[test]
    fn desktop_tool_defaults_only_fill_missing_packaged_arguments() {
        let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let app = base.join(r"OpenAI.Codex_26.1218.14179.0_x64__2p2nqsd0c76g0\app");
        let bin = app.join(r"resources\cua_node\bin");
        std::fs::create_dir_all(&bin).unwrap();
        let args = [
            "app-server",
            "-c",
            "features.windows_sandbox_service=false",
            "--mcp-launch-cwd",
            "node_repl",
            "provided",
            "work",
        ]
        .map(str::to_owned);
        let original = args.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(desktop_args(&app, &base, &args), original);
        std::fs::write(bin.join("node_repl.exe"), []).unwrap();
        let complete = desktop_args(&app, &base, &args);
        assert!(complete.starts_with(&original));
        assert!(!complete
            .iter()
            .any(|a| a == "features.windows_sandbox_service=true"));
        for name in [
            "--plugin-mcp-launch-cwd",
            "node_repl",
            "cua_repl",
            "artifact_session",
        ] {
            assert_eq!(complete.iter().filter(|s| *s == name).count(), 1);
        }
        let full = complete
            .iter()
            .map(|v| v.to_str().unwrap().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(desktop_args(&app, &base, &full), complete);
        std::fs::remove_dir_all(base).unwrap();
    }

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
    #[test]
    fn desktop_config_probe_only() {
        let probe = |args: &[&str]| {
            print_startup_config(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
        };
        assert!(probe(&["app-server", "--print-startup-config"]));
        assert!(probe(&[
            "app-server",
            "--startup-client-info",
            "{}",
            "--print-startup-config"
        ]));
        for arg in [
            "--startup-oauth",
            "--startup-sign-out",
            "proxy",
            "--listen",
            "--startup-client-info",
        ] {
            assert!(!probe(&["app-server", "--print-startup-config", arg]));
        }
        assert!(!probe(&["app-server"]));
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
        assert!(shared_args(&main));
        for flag in ["--listen", "--listen=unix://", "--stdio", "--"] {
            let mut args = main.to_vec();
            args.push(flag.into());
            assert!(!shared_args(&args));
        }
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
