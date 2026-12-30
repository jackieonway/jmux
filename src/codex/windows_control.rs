//! 只连接已存在的同用户 AF_UNIX 控制端点。官方代理按原样转发 WebSocket 字节。
use super::*;
use std::{
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Mutex,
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

type Generation = [u32; 5];
type Pinned = (Vec<std::fs::File>, Generation);

fn identified(path: &Path) -> Result<Pinned, AppError> {
    use std::os::windows::io::AsRawHandle;
    let handles = pin(path)?;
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

// socket_path 仍标识账号根。实际连接与终端使用同一份路径和端点代次快照。
static SELECTED: Mutex<Option<(PathBuf, Option<Generation>)>> = Mutex::new(None);

pub(super) fn desktop_socket(id: uuid::Uuid) -> PathBuf {
    super::codex_home()
        .join("jmux-control")
        .join(format!("{}.sock", id.simple()))
}

// 只在验证官方进程和管道后的独立桥接进程内调用，服务启动前尚无文件标识。
pub(super) fn prepare_desktop(id: uuid::Uuid) -> std::io::Result<()> {
    let path = desktop_socket(id);
    // 官方控制目录仅允许当前用户。普通 JMux 数据目录还授予 SYSTEM 和管理员，
    // 会被 App Server 拒绝。初次创建交给官方 CLI，随后仍逐级固定并检查 ACL。
    let dir = path.parent().unwrap();
    if dir.try_exists()? {
        crate::windows_data::verify_private_path(dir, false)?;
    }
    if path.to_str().is_none_or(|s| s.len() >= 108) {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    if path.try_exists()? {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    *SELECTED.lock().unwrap() = Some((path, None));
    Ok(())
}

pub(super) fn select_desktop(id: uuid::Uuid) -> bool {
    let path = desktop_socket(id);
    let Ok((_pins, gen)) = identified(&path) else {
        return false;
    };
    if !super::desktop::marked(gen) {
        return false;
    }
    *SELECTED.lock().unwrap() = Some((path, Some(gen)));
    true
}

pub(super) fn selected_generation() -> Option<Generation> {
    SELECTED.lock().unwrap().as_ref().and_then(|(_, gen)| *gen)
}

pub(super) fn selected_path(default: &Path) -> PathBuf {
    SELECTED
        .lock()
        .unwrap()
        .as_ref()
        .map_or_else(|| default.to_owned(), |(path, _)| path.clone())
}

fn endpoint(default: &Path) -> Result<(PathBuf, Pinned), AppError> {
    let selected = SELECTED.lock().unwrap().clone();
    let (path, expected) = selected.unwrap_or_else(|| (default.to_owned(), None));
    let pinned = identified(&path)?;
    if expected.is_some_and(|gen| gen != pinned.1) {
        return Err(invalid_owner());
    }
    Ok((path, pinned))
}

pub(super) fn address(path: &Path, default: &Path) -> String {
    if path == default {
        "unix://".into()
    } else {
        format!("unix://{}", path.display())
    }
}

impl CodexTasks {
    pub(crate) fn resume_target(&self) -> Result<(String, Pinned), AppError> {
        if self.socket_path != Self::new().socket_path {
            return Err(invalid_owner());
        }
        let (path, pinned) = endpoint(&self.socket_path)?;
        Ok((address(&path, &self.socket_path), pinned))
    }

    pub(crate) fn resume_endpoint(&self) -> Result<Pinned, AppError> {
        self.resume_target().map(|(_, pinned)| pinned)
    }
}

pub(super) async fn connect_control(path: &Path) -> Result<ControlStream, AppError> {
    let (path, (held, _)) = endpoint(path)?;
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
        .arg(&path)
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
