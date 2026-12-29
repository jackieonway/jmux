//! 仅在新建 JMux 私有目录时设置 DACL，遇到已有宽权限目录拒绝继续。
use crate::config;
use std::{
    fs, io,
    os::windows::{
        ffi::OsStrExt,
        fs::MetadataExt,
        io::{FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{LocalFree, HLOCAL},
    Security::{Authorization::*, *},
    Storage::FileSystem::{CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT},
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

struct Local(HLOCAL);
impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: 仅持有系统分配、要求以 LocalFree 释放的缓冲区。
        unsafe {
            LocalFree(self.0);
        }
    }
}
fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
fn denied() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "配置或数据库路径权限不安全，请使用当前用户的专用目录",
    )
}

struct User(Vec<usize>);
impl User {
    fn current() -> io::Result<Self> {
        // SAFETY: 伪句柄仅作本进程令牌查询，不交给关闭句柄的代码。
        Self::process(unsafe { GetCurrentProcess() })
    }
    fn process(handle: windows_sys::Win32::Foundation::HANDLE) -> io::Result<Self> {
        // SAFETY: 只请求查询权限，按 TokenUser 返回的长度分配对齐的存储。
        unsafe {
            let mut token = null_mut();
            check(OpenProcessToken(handle, TOKEN_QUERY, &mut token))?;
            let _token = OwnedHandle::from_raw_handle(token);
            let mut len = 0;
            GetTokenInformation(token, TokenUser, null_mut(), 0, &mut len);
            if len < size_of::<TOKEN_USER>() as u32 {
                return Err(denied());
            }
            let mut buf = vec![0usize; (len as usize).div_ceil(size_of::<usize>())];
            check(GetTokenInformation(
                token,
                TokenUser,
                buf.as_mut_ptr().cast(),
                len,
                &mut len,
            ))?;
            Ok(Self(buf))
        }
    }
    fn sid(&self) -> PSID {
        // SAFETY: current 已获得有效 TOKEN_USER，SID 指向同一存储。
        unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }
    fn sid_text(&self) -> io::Result<String> {
        // SAFETY: SID 取自当前令牌，系统分配的文本在复制完成后释放。
        unsafe {
            let mut text = null_mut();
            check(ConvertSidToStringSidW(self.sid(), &mut text))?;
            let _text = Local(text.cast());
            let mut n = 0;
            while *text.add(n) != 0 {
                n += 1
            }
            let sid =
                String::from_utf16(std::slice::from_raw_parts(text, n)).map_err(|_| denied())?;
            Ok(sid)
        }
    }
    fn create(&self, path: &Path) -> io::Result<()> {
        let parent = path.parent().ok_or_else(denied)?;
        fs::create_dir_all(parent)?;
        let name = wide(path)?;
        // SAFETY: SID 和两个系统返回的缓冲区在 CreateDirectoryW 完成前均有效。
        unsafe {
            let sid = self.sid_text()?;
            let sddl: Vec<_> = format!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{sid})")
                .encode_utf16()
                .chain([0])
                .collect();
            let mut sd = null_mut();
            check(ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                null_mut(),
            ))?;
            let _sd = Local(sd);
            let attrs = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd,
                bInheritHandle: 0,
            };
            check(CreateDirectoryW(name.as_ptr(), &attrs))
        }
    }
    fn verify(&self, path: &Path) -> io::Result<()> {
        let name = wide(path)?;
        let meta = fs::symlink_metadata(path)?;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(denied());
        }
        // SAFETY: 描述符、owner、ACL 和 ACE 指针来自同一次系统调用，_sd 最后释放。
        unsafe {
            let (mut owner, mut acl, mut sd) = (null_mut(), null_mut(), null_mut());
            let result = GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                &mut acl,
                null_mut(),
                &mut sd,
            );
            if result != 0 {
                return Err(io::Error::from_raw_os_error(result as i32));
            }
            let _sd = Local(sd);
            if acl.is_null()
                || owner.is_null()
                || EqualSid(owner, self.sid()) == 0
                || IsValidAcl(acl) == 0
            {
                return Err(denied());
            }
            let mut writable = false;
            for i in 0..(*acl).AceCount {
                let mut ace = null_mut();
                check(GetAce(acl, i.into(), &mut ace))?;
                let head = &*ace.cast::<ACE_HEADER>();
                // 只接受普通允许项，未知类型一律拒绝。
                if head.AceType != 0 || (head.AceSize as usize) < size_of::<ACCESS_ALLOWED_ACE>() {
                    return Err(denied());
                }
                let entry = &*ace.cast::<ACCESS_ALLOWED_ACE>();
                let sid = (&raw const entry.SidStart).cast_mut().cast();
                if EqualSid(sid, self.sid()) != 0 {
                    writable |= entry.Mask & 0x2 != 0;
                } else if IsWellKnownSid(sid, WinLocalSystemSid) == 0
                    && IsWellKnownSid(sid, WinBuiltinAdministratorsSid) == 0
                {
                    return Err(denied());
                }
            }
            if !writable {
                return Err(denied());
            }
        }
        Ok(())
    }
}

/// 代理 IPC 只给当前用户访问，不继承管理员组或其他本机用户的权限。
pub fn private_pipe(name: &str) -> io::Result<tokio::net::windows::named_pipe::NamedPipeServer> {
    with_user_acl(|attrs| {
        // SAFETY: 描述符由 with_user_acl 持有至管道创建完成。
        unsafe {
            tokio::net::windows::named_pipe::ServerOptions::new()
                .first_pipe_instance(true)
                .max_instances(1)
                .reject_remote_clients(true)
                .create_with_security_attributes_raw(name, attrs.cast())
        }
    })
}

pub(crate) fn with_user_acl<T>(
    create: impl FnOnce(*mut SECURITY_ATTRIBUTES) -> io::Result<T>,
) -> io::Result<T> {
    let sid = User::current()?.sid_text()?;
    let sddl: Vec<_> = format!("D:P(A;;GA;;;{sid})")
        .encode_utf16()
        .chain([0])
        .collect();
    let mut sd = null_mut();
    // SAFETY: 自相对描述符在创建管道后才释放，句柄本身不可继承。
    unsafe {
        check(ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            null_mut(),
        ))?;
        let _sd = Local(sd);
        let mut attrs = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        create(&raw mut attrs)
    }
}

fn wide(path: &Path) -> io::Result<Vec<u16>> {
    if !path.is_absolute() || path.parent().is_none() {
        return Err(denied());
    }
    let mut name: Vec<_> = path.as_os_str().encode_wide().collect();
    if name.contains(&0) {
        return Err(denied());
    }
    name.push(0);
    Ok(name)
}

pub fn verify_env() -> io::Result<()> {
    let path = config::env_file_path();
    if path.try_exists()? {
        let user = User::current()?;
        user.verify(path.parent().ok_or_else(denied)?)?;
        user.verify(&path)?;
    }
    Ok(())
}

pub fn prepare(create: bool) -> io::Result<()> {
    let user = User::current()?;
    let root = config::data_dir();
    if !root.try_exists()? && create {
        user.create(&root)?
    }
    user.verify(&root)?;
    for file in [config::env_file_path(), config::database_path()] {
        let parent = file.parent().ok_or_else(denied)?;
        if !parent.try_exists()? && create {
            user.create(parent)?
        }
        user.verify(parent)?;
        if file.try_exists()? {
            user.verify(&file)?
        }
    }
    Ok(())
}

pub(crate) async fn health(client: &reqwest::Client, origin: &str) -> Option<String> {
    let mut response = client.get(format!("{origin}/health")).send().await.ok()?;
    if response.status() != 200 {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() + bytes.len() > 16384 {
            return None;
        }
        bytes.extend(chunk);
    }
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    if value["product"] != "jmux" || value["status"] != "ok" {
        return None;
    }
    Some(value["bootId"].as_str()?.to_string())
}

pub async fn check_proxy(config: &config::DeploymentConfig) -> bool {
    let Some(origin) = &config.public_origin else {
        return false;
    };
    let mut builder = reqwest::Client::builder();
    // 仅为本次代理诊断添加明确配置的私有 CA。保留完整的主机名、有效期和证书链检查。
    if let Some(path) = std::env::var_os("JMUX_PROXY_CA_FILE").filter(|p| !p.is_empty()) {
        let path = Path::new(&path);
        let cert = path
            .is_absolute()
            .then(|| fs::read(path).ok())
            .flatten()
            .filter(|pem| pem.len() <= 65536 && !pem.windows(11).any(|s| s == b"PRIVATE KEY"))
            .and_then(|pem| reqwest::Certificate::from_pem(&pem).ok());
        let Some(cert) = cert else {
            eprintln!("error JMUX_PROXY_CA_FILE 必须指向有效的 PEM 公共 CA 证书");
            return false;
        };
        builder = builder.add_root_certificate(cert);
    }
    let Ok(client) = builder
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(6))
        .http1_only()
        .build()
    else {
        return false;
    };
    let host = match config.bind_host.as_str() {
        "0.0.0.0" | "localhost" => "127.0.0.1".into(),
        "::" => "[::1]".into(),
        h if h.contains(':') && !h.starts_with('[') => format!("[{h}]"),
        h => h.to_owned(),
    };
    let Some(local) = health(&client, &format!("http://{host}:{}", config.port)).await else {
        eprintln!("error 本地 JMux 健康检查失败，请先运行 start 并检查监听端口");
        return false;
    };
    if health(&client, origin).await.as_ref() != Some(&local) {
        eprintln!("error HTTPS 证书、代理或服务启动标识检查失败");
        return false;
    }
    for route in ["ws", "shell"] {
        let res = client
            .get(format!("{origin}/{route}"))
            .header("Origin", origin)
            .header("Connection", "Upgrade")
            .header("Upgrade", "websocket")
            .header("Sec-WebSocket-Version", "13")
            .header("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ==")
            .send()
            .await;
        if !res.is_ok_and(|r| r.status() == 401) {
            eprintln!("error /{route} 未返回预期的未登录响应，请检查 WebSocket Upgrade");
            return false;
        }
    }
    println!(
        "ok    HTTPS 指向本机服务，两个 Upgrade 请求均被要求登录。已登录 WSS 仍需配对后验证。"
    );
    true
}

/// Inno Setup 检测此标识，在当前桌面上的 JMux 停止前不替换文件。
pub fn running_marker() -> io::Result<OwnedHandle> {
    let name: Vec<_> = r"Local\JMux.Windows.x64.Running"
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: 名称以 NUL 结束，句柄不可继承，随进程生命周期关闭。
    unsafe {
        let h =
            windows_sys::Win32::System::Threading::CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(OwnedHandle::from_raw_handle(h))
    }
}

/// 同一数据库实例在当前登录会话只允许一个恢复宿主。
pub(crate) fn recovery_marker(instance: uuid::Uuid) -> io::Result<OwnedHandle> {
    use windows_sys::Win32::{
        Foundation::{GetLastError, ERROR_ALREADY_EXISTS},
        System::Threading::CreateMutexW,
    };
    let name: Vec<_> = format!(r"Local\JMux.Recovery.{instance}")
        .encode_utf16()
        .chain([0])
        .collect();
    with_user_acl(|attrs| {
        // SAFETY: 独立 DACL 和名称在调用时有效。句柄不可继承，只作生命周期标志。
        unsafe {
            let raw = CreateMutexW(attrs, 0, name.as_ptr());
            if raw.is_null() {
                return Err(io::Error::last_os_error());
            }
            let occupied = GetLastError() == ERROR_ALREADY_EXISTS;
            let handle = OwnedHandle::from_raw_handle(raw);
            if occupied {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            Ok(handle)
        }
    })
}

pub(crate) fn same_user(handle: &OwnedHandle) -> bool {
    use std::os::windows::io::AsRawHandle;
    let (Ok(me), Ok(peer)) = (User::current(), User::process(handle.as_raw_handle())) else {
        return false;
    };
    // SAFETY: 两侧的令牌缓冲区均保留至比较完成。
    unsafe { EqualSid(me.sid(), peer.sid()) != 0 }
}

/// 使用已经打开的文件句柄核对所有者，不按路径二次查询。
pub fn owns_file(file: &fs::File) -> bool {
    use std::os::windows::io::AsRawHandle;
    let Ok(user) = User::current() else {
        return false;
    };
    // SAFETY: 文件和当前用户令牌一直有效，owner 指针仅在描述符释放前使用。
    unsafe {
        let (mut owner, mut sd) = (null_mut(), null_mut());
        if GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut sd,
        ) != 0
        {
            return false;
        }
        let _sd = Local(sd);
        !owner.is_null() && EqualSid(owner, user.sid()) != 0
    }
}

/// Codex 控制目录与 AF_UNIX 对象须同时归当前用户独占。沿用固定句柄，
/// 不通过路径重新打开可能已被替换的对象，也不改写上游 ACL。
pub(crate) fn verify_private_control(file: &fs::File) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    let user = User::current()?;
    // SAFETY: owner、ACL 和 ACE 均由同一个自相对描述符持有，作用域结束时释放。
    unsafe {
        let (mut owner, mut acl, mut sd) = (null_mut(), null_mut(), null_mut());
        let result = GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut acl,
            null_mut(),
            &mut sd,
        );
        if result != 0 {
            return Err(io::Error::from_raw_os_error(result as i32));
        }
        let _sd = Local(sd);
        if owner.is_null()
            || EqualSid(owner, user.sid()) == 0
            || acl.is_null()
            || IsValidAcl(acl) == 0
        {
            return Err(denied());
        }
        let mut granted = 0u32;
        for index in 0..(*acl).AceCount {
            let mut ace = null_mut();
            check(GetAce(acl, index.into(), &mut ace))?;
            let header = &*ace.cast::<ACE_HEADER>();
            if header.AceType != 0 || (header.AceSize as usize) < size_of::<ACCESS_ALLOWED_ACE>() {
                return Err(denied());
            }
            let entry = &*ace.cast::<ACCESS_ALLOWED_ACE>();
            if EqualSid((&raw const entry.SidStart).cast_mut().cast(), user.sid()) == 0 {
                return Err(denied());
            }
            if header.AceFlags as u32 & INHERIT_ONLY_ACE == 0 {
                granted |= entry.Mask;
            }
        }
        use windows_sys::Win32::Storage::FileSystem::{FILE_READ_DATA, FILE_WRITE_DATA};
        let required = FILE_READ_DATA | FILE_WRITE_DATA;
        if granted & required != required {
            return Err(denied());
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn test_current_sid() -> io::Result<String> {
    User::current()?.sid_text()
}

/// 调用方须先固定父目录，验证私有 ACL，按需创建仅当前用户、系统和管理员可访问的目录。
pub(crate) fn verify_private_path(path: &Path, create_dir: bool) -> io::Result<()> {
    let user = User::current()?;
    if create_dir && !path.try_exists()? {
        user.create(path)?
    }
    user.verify(path)
}

pub(crate) fn current_sid() -> io::Result<String> {
    User::current()?.sid_text()
}
