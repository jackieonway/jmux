//! 只连接已存在的同用户 AF_UNIX 控制端点。官方代理按原样转发 WebSocket 字节。
use super::*;
use std::{
    io,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    process::Stdio,
};
use windows_sys::Win32::Storage::FileSystem::*;
pub(super) type ControlStream = tokio::io::DuplexStream;

fn invalid_owner() -> AppError {
    AppError::new(
        403,
        "CODEX_UNTRUSTED_ENDPOINT",
        "无法确认本机控制端点的归属。",
    )
}

#[cfg(test)]
mod ownership;

fn endpoint_error(e: std::io::Error) -> AppError {
    if e.kind() == std::io::ErrorKind::NotFound {
        codex_offline()
    } else {
        invalid_owner()
    }
}

fn pin(path: &Path) -> Result<Vec<std::fs::File>, AppError> {
    use std::os::windows::io::AsRawHandle;
    let Some(raw) = path.to_str().filter(|s| {
        s.len() < 108
            && path.is_absolute()
            && s.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            && s.as_bytes().get(1) == Some(&b':')
    }) else {
        return Err(AppError::new(
            503,
            "CODEX_UNSUPPORTED",
            "需要长度小于 108 字节的本地控制路径。",
        ));
    };
    let drive = [raw.as_bytes()[0] as u16, b':' as u16, b'\\' as u16, 0];
    // SAFETY: drive 仅包含盘符、冒号、反斜杠及终止符。
    if unsafe { GetDriveTypeW(drive.as_ptr()) } != 3
        || raw[3..]
            .split(['/', '\\'])
            .any(|name| name.is_empty() || name.ends_with(['.', ' ']) || name.contains(':'))
    {
        return Err(invalid_owner());
    }
    let parent = path.parent().ok_or_else(invalid_owner)?;
    // 只请求 FILE_READ_ATTRIBUTES 的句柄不参与 Windows 删除共享检查。
    // 打开目录列表及文件读取权限，持有期间拒绝重命名替换。
    let mut held = Vec::new();
    for dir in parent.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let rights = if dir == parent {
            FILE_READ_ATTRIBUTES | READ_CONTROL
        } else {
            FILE_READ_ATTRIBUTES
        };
        let file = std::fs::OpenOptions::new()
            .read(true)
            .access_mode(rights | FILE_LIST_DIRECTORY)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(dir)
            .map_err(endpoint_error)?;
        if file
            .metadata()
            .map_err(|_| invalid_owner())?
            .file_attributes()
            & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY)
            != FILE_ATTRIBUTE_DIRECTORY
        {
            return Err(invalid_owner());
        }
        held.push(file);
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .access_mode(FILE_READ_ATTRIBUTES | READ_CONTROL | FILE_READ_DATA)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(endpoint_error)?;
    let mut tag = FILE_ATTRIBUTE_TAG_INFO::default();
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: 两项查询使用同一个固定句柄，输出结构与缓冲长度匹配。
    let identified = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileAttributeTagInfo,
            (&raw mut tag).cast(),
            size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        ) != 0
            && GetFileInformationByHandle(file.as_raw_handle(), &mut info) != 0
    };
    const IO_REPARSE_TAG_AF_UNIX: u32 = 0x80000023;
    if !identified || tag.ReparseTag != IO_REPARSE_TAG_AF_UNIX || info.nNumberOfLinks != 1 {
        return Err(invalid_owner());
    }
    for handle in [held.last().ok_or_else(invalid_owner)?, &file] {
        crate::windows_data::verify_private_control(handle).map_err(|_| invalid_owner())?;
    }
    held.push(file);
    Ok(held)
}

fn connection_refused(path: &Path) -> io::Result<bool> {
    use std::os::windows::io::{FromRawSocket, OwnedSocket, RawSocket};
    use windows_sys::Win32::Networking::WinSock::*;

    let raw = path.to_str().ok_or(io::ErrorKind::InvalidInput)?.as_bytes();
    let mut address = SOCKADDR_UN {
        sun_family: AF_UNIX,
        ..Default::default()
    };
    if raw.len() >= address.sun_path.len() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    for (target, value) in address.sun_path.iter_mut().zip(raw) {
        *target = *value as i8;
    }

    struct Winsock;
    impl Drop for Winsock {
        fn drop(&mut self) {
            // SAFETY: This guard exists only after a successful WSAStartup.
            unsafe { WSACleanup() };
        }
    }

    // SAFETY: The initialized structures live through their respective calls.
    // The owned socket is released before the Winsock reference.
    unsafe {
        let mut data = WSADATA::default();
        let result = WSAStartup(0x0202, &mut data);
        if result != 0 {
            return Err(io::Error::from_raw_os_error(result));
        }
        let _winsock = Winsock;
        let socket = WSASocketW(
            AF_UNIX.into(),
            SOCK_STREAM,
            0,
            std::ptr::null(),
            0,
            WSA_FLAG_NO_HANDLE_INHERIT,
        );
        if socket == INVALID_SOCKET {
            return Err(io::Error::from_raw_os_error(WSAGetLastError()));
        }
        let _socket = OwnedSocket::from_raw_socket(socket as RawSocket);
        let mut nonblocking = 1;
        if ioctlsocket(socket, FIONBIO, &mut nonblocking) != 0 {
            return Err(io::Error::from_raw_os_error(WSAGetLastError()));
        }
        if connect(
            socket,
            (&raw const address).cast(),
            size_of::<SOCKADDR_UN>() as i32,
        ) == 0
        {
            return Ok(false);
        }
        // A busy or slow listener (WSAEWOULDBLOCK) isn't a stopped service.
        Ok(WSAGetLastError() == WSAECONNREFUSED)
    }
}

impl CodexTasks {
    pub(super) fn check_local_startup(&self) -> io::Result<()> {
        if self.socket_path != Self::new().socket_path {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "本机自动启动需要当前用户的默认控制端点。",
            ));
        }
        match std::fs::symlink_metadata(&self.socket_path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
            Ok(_) => {
                // Keep the verified owner, socket tag and directory identity pinned
                // during the probe. Codex handles stale-socket recovery under its own lock.
                let (_pins, _) = self
                    .resume_endpoint()
                    .map_err(|err| io::Error::new(io::ErrorKind::PermissionDenied, err.message))?;
                if connection_refused(&self.socket_path)? {
                    Ok(())
                } else {
                    Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "本机 Codex 控制端点正在监听或尚未确认停止。",
                    ))
                }
            }
        }
    }

    /// --remote unix:// 按 CODEX_HOME 解析，同一程序只接入已核验的默认端点。
    pub(crate) fn resume_endpoint(&self) -> Result<(Vec<std::fs::File>, [u32; 5]), AppError> {
        use std::os::windows::io::AsRawHandle;
        if self.socket_path != Self::new().socket_path {
            return Err(invalid_owner());
        }
        let handles = pin(&self.socket_path)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        let endpoint = handles.last().ok_or_else(invalid_owner)?;
        // SAFETY: 句柄在返回后仍由调用方持有，系统写入完整的信息结构。
        if unsafe { GetFileInformationByHandle(endpoint.as_raw_handle(), &mut info) } == 0 {
            return Err(invalid_owner());
        }
        Ok((
            handles,
            [
                info.dwVolumeSerialNumber,
                info.nFileIndexHigh,
                info.nFileIndexLow,
                info.ftCreationTime.dwHighDateTime,
                info.ftCreationTime.dwLowDateTime,
            ],
        ))
    }
}

pub(super) async fn connect_control(path: &Path) -> Result<ControlStream, AppError> {
    let held = pin(path)?;
    let cli = crate::provider_cli::codex_control().await.ok_or_else(|| {
        AppError::new(
            503,
            "CODEX_UNSUPPORTED",
            "未找到支持 app-server proxy --sock 的原生 Codex。",
        )
    })?;
    let mut process = tokio::process::Command::from(cli.command());
    let mut child = process
        .args(["app-server", "proxy", "--sock"])
        .arg(path)
        .current_dir(path.parent().ok_or_else(invalid_owner)?)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| codex_offline())?;
    let mut input = child.stdin.take().ok_or_else(codex_offline)?;
    let mut output = child.stdout.take().ok_or_else(codex_offline)?;
    let (client, bridge) = tokio::io::duplex(65536);
    tokio::spawn(async move {
        let (mut r, mut w) = tokio::io::split(bridge);
        tokio::select! {
            _=tokio::io::copy(&mut r,&mut input)=>{},
            _=tokio::io::copy(&mut output,&mut w)=>{},
            _=child.wait()=>{},
        }
        let _ = child.kill().await;
        drop(held);
    });
    Ok(client)
}

#[cfg(test)]
#[tokio::test]
#[ignore = "仅由隔离 Windows 控制通道夹具启动"]
async fn isolated_control() {
    let client = CodexTasks::new();
    assert_eq!(
        std::env::var("JMUX_TEST_CODEX_SOCKET").unwrap(),
        client.socket_path.to_str().unwrap()
    );
    if std::env::var_os("JMUX_TEST_UNTRUSTED").is_some() {
        assert_eq!(
            pin(&client.socket_path).unwrap_err().code.as_deref(),
            Some("CODEX_UNTRUSTED_ENDPOINT")
        );
        return;
    }
    assert_eq!(client.control_status().await, "ready");
    let late = client
        .rpc_before("model/list", json!({"limit":1}), std::time::Duration::ZERO)
        .await
        .unwrap_err();
    assert_eq!(late.code.as_deref(), Some("CODEX_TIMEOUT"));
    let result = client.rpc("model/list", json!({"limit":1})).await.unwrap();
    assert!(!result["data"].as_array().unwrap().is_empty());
    println!("模型读取成功");
    let external = std::env::var("JMUX_TEST_CODEX_THREAD").unwrap();
    let id = external.as_str();
    let loaded = client
        .rpc("thread/loaded/list", json!({"limit":10}))
        .await
        .unwrap();
    assert!(loaded["data"].as_array().unwrap().iter().any(|v| v == id));
    for _ in 0..2 {
        let read = client
            .rpc("thread/read", json!({"threadId":id,"includeTurns":false}))
            .await
            .unwrap();
        assert_eq!(read["thread"]["id"], id);
    }
    println!("跨连接线程回读成功");
    let prior = client
        .rpc("thread/read", json!({"threadId":id,"includeTurns":true}))
        .await
        .unwrap();
    assert_eq!(prior["thread"]["turns"][0]["status"], "completed");
    let rt = runtime::Runtime::connect(&client.socket_path, id)
        .await
        .unwrap();
    let mut events = rt.events.subscribe();
    let resumed = rt
        .call("thread/resume", json!({"threadId":id,"excludeTurns":true}))
        .await
        .unwrap();
    assert_eq!(resumed["thread"]["id"], id);
    let another=client.rpc("thread/start",json!({"ephemeral":true,"modelProvider":"fixture","cwd":std::env::current_dir().unwrap()})).await.unwrap();
    assert_ne!(another["thread"]["id"], id);
    let turn = client
        .rpc(
            "turn/start",
            json!({"threadId":id,"input":[{"type":"text","text":"fixture","text_elements":[]}]}),
        )
        .await
        .unwrap();
    let received = tokio::time::timeout(std::time::Duration::from_secs(8), async {
        loop {
            let event = events.recv().await.unwrap();
            assert_eq!(event["threadId"], id);
            if event["kind"] == "task.turn.started" {
                break event;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(received["turnId"], turn["turn"]["id"]);
    println!("独立连接收到同一轮次事件");
    drop(rt);
    let again = runtime::Runtime::connect(&client.socket_path, id)
        .await
        .unwrap();
    let read = again
        .call("thread/read", json!({"threadId":id}))
        .await
        .unwrap();
    assert_eq!(read["thread"]["id"], id);
}

#[test]
fn missing_or_untrusted() {
    let base = std::env::temp_dir().join(format!("jmux-{:016x}", rand::random::<u64>()));
    let socket = base.join("missing.sock");
    assert_eq!(
        pin(&socket).unwrap_err().code.as_deref(),
        Some("CODEX_OFFLINE")
    );
    std::fs::create_dir(&base).unwrap();
    std::fs::write(&socket, []).unwrap();
    let result = pin(&socket);
    std::fs::remove_dir_all(&base).unwrap();
    assert_eq!(
        result.unwrap_err().code.as_deref(),
        Some("CODEX_UNTRUSTED_ENDPOINT")
    );
    let bad = map_rpc_error(&json!({"code":-32601}));
    assert_eq!(bad.code.as_deref(), Some("CODEX_UNSUPPORTED"));
}
