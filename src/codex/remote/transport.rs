//! Windows 远程项目的 SSH、WSL 和本机控制端点。
use crate::{config::RUNNING_VERSION, errors::AppError};
use futures_util::SinkExt;
use serde_json::{json, Value};
use std::{
    ffi::OsString,
    os::windows::{ffi::OsStringExt, fs::OpenOptionsExt},
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::{
    io::{join, AsyncRead, AsyncWrite},
    process::{Child, Command},
};
use tokio_tungstenite::{
    client_async_with_config,
    tungstenite::{protocol::WebSocketConfig, Message},
    WebSocketStream,
};
use windows_sys::Win32::System::{
    SystemInformation::GetSystemDirectoryW, Threading::CREATE_NO_WINDOW,
};

const LIMIT: usize = 32 * 1024 * 1024;
// 远端命令不拼接主机、密钥、线程或请求内容。仅缺少 PATH 入口时使用登录 shell。
const PROXY: &str = "if command -v codex >/dev/null 2>&1; then exec codex app-server proxy; else exec bash -lc 'exec codex app-server proxy'; fi";

trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}
type Socket = WebSocketStream<Box<dyn Stream>>;
pub(super) struct Connection {
    socket: Socket,
    pub platform: String,
    pub home: Option<String>,
    codex_home: Option<String>,
    next_id: i64,
    // 超时、握手失败和调用方取消都会释放本次代理。
    proxy: Option<Child>,
}

fn offline() -> AppError {
    AppError::new(503, "CODEX_REMOTE_OFFLINE", "无法连接远程 Codex 控制服务。")
}

fn system_directory() -> Result<PathBuf, AppError> {
    let mut path = vec![0u16; 32768];
    // SAFETY: 系统按 UTF-16 码元写入，使用前校验返回长度。
    let len = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
    if len == 0 || len >= path.len() {
        return Err(offline());
    }
    Ok(PathBuf::from(OsString::from_wide(&path[..len])))
}

fn system_command(executable: &str) -> Result<Command, AppError> {
    let system = system_directory()?;
    let system_root = system.parent().ok_or_else(offline)?;
    if !system.is_absolute() {
        return Err(offline());
    }
    let mut cmd = Command::new(system.join(executable));
    cmd.current_dir(&system)
        .env_clear()
        .env("SystemRoot", system_root)
        .env("WINDIR", system_root)
        .creation_flags(CREATE_NO_WINDOW)
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // 保留该 Windows 用户的主机信任库位置，不继承 JMux 密钥、代理或 SSH agent。
    for name in ["USERPROFILE", "HOMEDRIVE", "HOMEPATH", "PROGRAMDATA"] {
        if let Some(value) = std::env::var_os(name) {
            cmd.env(name, value);
        }
    }
    Ok(cmd)
}

pub(super) fn wsl_command(guid: &str, script: &str) -> Result<Command, AppError> {
    let mut cmd = system_command("wsl.exe")?;
    // WSL 非交互 PATH 可能先命中 Windows 下的 npm 脚本。只查发行版内的 Linux 程序。
    let script = format!(
        r#"export PATH="$HOME/.local/bin:${{CODEX_HOME:-$HOME/.codex}}/packages/app-server-daemon/current/bin:${{CODEX_HOME:-$HOME/.codex}}/packages/standalone/current/bin:/home/linuxbrew/.linuxbrew/bin:/usr/local/bin:/usr/bin:/bin"
{script}"#
    );
    cmd.args([
        "--distribution-id",
        guid,
        "--cd",
        "~",
        "--exec",
        "/bin/bash",
        "-c",
        &script,
        "jmux",
    ]);
    Ok(cmd)
}

pub(super) async fn connect_wsl(guid: &str) -> Result<Connection, AppError> {
    let client = handshake(wsl_command(guid, "exec codex app-server proxy")?).await?;
    if client.platform != "linux" {
        return Err(offline());
    }
    Ok(client)
}

pub(super) fn ssh_command(
    hostname: &str,
    port: u16,
    identity: &Path,
    pty: bool,
    command: &str,
) -> Result<Command, AppError> {
    if !identity.is_absolute() || port == 0 {
        return Err(offline());
    }
    let mut cmd = system_command("OpenSSH/ssh.exe")?;
    cmd.args([if pty { "-tt" } else { "-T" }, "-F", "none", "-e", "none"]);
    for setting in [
        "BatchMode=yes",
        "ConnectTimeout=6",
        "IdentitiesOnly=yes",
        "IdentityAgent=none",
        "PreferredAuthentications=publickey",
        "StrictHostKeyChecking=yes",
        "UpdateHostKeys=no",
        "ClearAllForwardings=yes",
        "ForwardAgent=no",
        "ForwardX11=no",
    ] {
        cmd.args(["-o", setting]);
    }
    cmd.arg("-i")
        .arg(identity)
        .arg("-p")
        .arg(port.to_string())
        .args(["--", hostname, command]);
    Ok(cmd)
}

async fn send(socket: &mut Socket, frame: Value) -> Result<(), AppError> {
    let text = frame.to_string();
    if text.len() > LIMIT {
        return Err(AppError::new(
            413,
            "CODEX_REMOTE_TOO_LARGE",
            "远程读取请求过大。",
        ));
    }
    socket
        .send(Message::text(text))
        .await
        .map_err(|_| offline())
}

pub(super) fn pin_identity(identity: &Path) -> Result<std::fs::File, AppError> {
    // 只读元数据，拒绝缺失、跨用户、重解析或多链接密钥。防止 SSH 找不到
    // 显式身份后改用默认密钥。私钥内容由系统 SSH 独立读取。
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, READ_CONTROL,
    };
    let pin = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | READ_CONTROL)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(FILE_SHARE_READ)
        .open(identity)
        .map_err(|_| offline())?;
    if !crate::workspace::windows::quota_file(&pin, identity) {
        return Err(offline());
    }
    Ok(pin)
}

pub(super) async fn connect(
    hostname: &str,
    port: u16,
    identity: &Path,
    windows: Option<bool>,
) -> Result<Connection, AppError> {
    #[cfg(test)]
    if hostname == "user@fixture.invalid" {
        if let (Some(cli), Some(sock)) = (
            std::env::var_os("JMUX_REMOTE_TEST_PROXY"),
            std::env::var_os("JMUX_TEST_CODEX_SOCKET"),
        ) {
            let mut cmd = Command::new(cli);
            cmd.args(["app-server", "proxy", "--sock"])
                .arg(sock)
                .kill_on_drop(true)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            return handshake(cmd).await;
        }
    }
    let _pin = pin_identity(identity)?;
    let proxy = |windows| {
        ssh_command(
            hostname,
            port,
            identity,
            false,
            if windows {
                "codex app-server proxy"
            } else {
                PROXY
            },
        )
    };
    // 没有已保存项目时先用跨平台命令，找不到 CLI 时再尝试 Linux 登录 shell。
    let direct = windows.unwrap_or(true);
    let conn = match handshake(proxy(direct)?).await {
        Err(_) if windows.is_none() => handshake(proxy(false)?).await?,
        result => result?,
    };
    if !matches!(conn.platform.as_str(), "windows" | "linux")
        || windows.is_some_and(|expected| expected != (conn.platform == "windows"))
    {
        return Err(offline());
    }
    Ok(conn)
}

pub(super) async fn connect_windows() -> Result<Connection, AppError> {
    let client = crate::codex::CodexTasks::new();
    let stream = crate::codex::connect_control(&client.socket_path).await?;
    let connection = handshake_stream(Box::new(stream), None).await?;
    if connection.platform != "windows" {
        return Err(offline());
    }
    Ok(connection)
}

async fn handshake(mut cmd: Command) -> Result<Connection, AppError> {
    let mut proxy = cmd.spawn().map_err(|_| offline())?;
    let stdout = proxy.stdout.take().ok_or_else(offline)?;
    let stdin = proxy.stdin.take().ok_or_else(offline)?;
    handshake_stream(Box::new(join(stdout, stdin)), Some(proxy)).await
}

async fn handshake_stream(
    stream: Box<dyn Stream>,
    proxy: Option<Child>,
) -> Result<Connection, AppError> {
    let config = WebSocketConfig::default()
        .max_frame_size(Some(LIMIT))
        .max_message_size(Some(LIMIT));
    let (mut socket, _) = client_async_with_config("ws://localhost/", stream, Some(config))
        .await
        .map_err(|_| offline())?;
    send(
        &mut socket,
        json!({"jsonrpc":"2.0","id":1,"method":"initialize",
        "params":{"capabilities":{"experimentalApi":true},"clientInfo":{"name":"jmux","title":"JMux","version":RUNNING_VERSION}}}),
    )
    .await?;
    let hello = crate::codex::read_response(&mut socket, 1).await?;
    let platform = hello["platformOs"].as_str().unwrap_or_default().to_owned();
    let home = hello["codexHome"]
        .as_str()
        .and_then(|path| {
            path.strip_suffix("/.codex")
                .or_else(|| path.strip_suffix(r"\.codex"))
        })
        .map(str::to_owned);
    send(
        &mut socket,
        json!({"jsonrpc":"2.0","method":"initialized","params":{}}),
    )
    .await?;
    Ok(Connection {
        socket,
        platform,
        home,
        codex_home: hello["codexHome"].as_str().map(str::to_owned),
        next_id: 2,
        proxy,
    })
}

fn allowed(method: &str) -> bool {
    matches!(
        method,
        "thread/list"
            | "thread/turns/list"
            | "thread/items/list"
            | "fs/readDirectory"
            | "fs/getMetadata"
            | "model/list"
            | "skills/list"
    )
}

impl Connection {
    // 新建页还没有线程。仅复用并发读取目录元数据的通道，不注册视图或订阅线程。
    pub(super) async fn initial_files(
        self,
        cwd: &str,
        dir: &str,
        body: &Value,
    ) -> Result<Value, AppError> {
        let reader = crate::codex::runtime::Runtime::attach_stream(self.socket, "", None, None);
        super::files::listing(&reader, cwd, dir, body).await
    }

    pub(super) async fn create(
        &mut self,
        params: Value,
        verify: impl FnOnce() -> Result<(), AppError>,
    ) -> Result<Value, AppError> {
        self.checked_write("thread/start", params, verify).await
    }

    pub(super) async fn archive(
        &mut self,
        action: super::archive::Action,
        thread: &str,
        verify: impl FnOnce() -> Result<(), AppError>,
    ) -> Result<Value, AppError> {
        use super::archive::Action::*;
        let method = match action {
            Archive => "thread/archive",
            Restore => "thread/unarchive",
            Delete => "thread/delete",
        };
        self.checked_write(method, json!({"threadId":thread}), verify)
            .await
    }

    async fn checked_write(
        &mut self,
        method: &str,
        params: Value,
        verify: impl FnOnce() -> Result<(), AppError>,
    ) -> Result<Value, AppError> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or_else(offline)?;
        let frame = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        verify()?;
        send(&mut self.socket, frame).await?;
        crate::codex::read_response(&mut self.socket, id).await
    }
    pub(super) fn attach(
        self,
        id: &str,
        user: i64,
        mut scope: super::Scope,
    ) -> Result<std::sync::Arc<crate::codex::runtime::Runtime>, AppError> {
        if self.proxy.is_none() && self.platform != "windows" {
            return Err(offline());
        }
        scope.remote_codex_home = self.codex_home;
        Ok(crate::codex::runtime::Runtime::attach_stream(
            self.socket,
            id,
            Some(user),
            Some((scope, self.proxy)),
        ))
    }
    pub(super) async fn request(&mut self, method: &str, params: Value) -> Result<Value, AppError> {
        if !allowed(method) {
            return Err(AppError::new(
                403,
                "CODEX_REMOTE_READ_ONLY",
                "仅支持读取远程会话。",
            ));
        }
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or_else(offline)?;
        send(
            &mut self.socket,
            json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
        )
        .await?;
        crate::codex::read_response(&mut self.socket, id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_transport_scope() {
        for method in ["thread/list", "thread/turns/list", "thread/items/list"] {
            assert!(allowed(method));
        }
        for method in [
            "thread/read",
            "thread/resume",
            "turn/start",
            "turn/steer",
            "thread/archive",
            "thread/unarchive",
            "thread/delete",
            "thread/read/",
            "account/read",
            "initialize",
            "thread/list\n",
        ] {
            assert!(!allowed(method));
        }
        let identity = Path::new(r"C:\fixture user\key");
        let command = ssh_command("fixture@host", 2222, identity, false, PROXY).unwrap();
        let cmd = command.as_std();
        assert_eq!(
            Path::new(cmd.get_program()),
            system_directory().unwrap().join("OpenSSH").join("ssh.exe")
        );
        let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
        assert_eq!(&args[..3], &["-T", "-F", "none"]);
        assert!(args.ends_with(&[
            "-i",
            identity.to_str().unwrap(),
            "-p",
            "2222",
            "--",
            "fixture@host",
            PROXY
        ]));
        for option in [
            "StrictHostKeyChecking=yes",
            "UpdateHostKeys=no",
            "BatchMode=yes",
            "IdentitiesOnly=yes",
            "IdentityAgent=none",
            "ClearAllForwardings=yes",
        ] {
            assert!(args.windows(2).any(|pair| pair == ["-o", option]));
        }
    }
}

// 状态页轮询只访问正在运行的发行版，避免唤醒已关闭的 WSL。
pub(super) async fn running_wsl() -> String {
    let Ok(mut cmd) = system_command("wsl.exe") else {
        return String::new();
    };
    let Ok(output) = cmd
        .args(["--list", "--running", "--quiet"])
        .stdin(Stdio::null())
        .output()
        .await
    else {
        return String::new();
    };
    if !output.status.success() {
        return String::new();
    }
    let units: Vec<_> = output
        .stdout
        .chunks_exact(2)
        .map(|v| u16::from_le_bytes([v[0], v[1]]))
        .collect();
    String::from_utf16_lossy(&units)
}
