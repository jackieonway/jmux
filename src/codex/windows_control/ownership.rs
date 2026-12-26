//! Windows 原生端点归属与令牌隔离。只创建随机临时 AF_UNIX 服务。
use super::*;
use std::{
    fs, io,
    os::windows::io::{
        AsRawHandle, AsRawSocket, FromRawHandle, FromRawSocket, OwnedHandle, OwnedSocket,
    },
    path::PathBuf,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{Security::*, System::Threading::*};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn system(file: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join("System32")
        .join(file)
}

#[test]
fn reject_foreign_owner() {
    let file = fs::File::open(system("kernel32.dll")).unwrap();
    assert!(!crate::windows_data::owns_file(&file));
    assert_eq!(
        crate::windows_data::verify_private_control(&file)
            .unwrap_err()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
}

fn restricted<T>(run: impl FnOnce() -> T) -> T {
    // SAFETY: 仅限制当前线程，附加 Guests SID 二次访问检查，不创建用户也不提升权限。
    unsafe {
        let mut token = null_mut();
        assert_ne!(
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_QUERY | TOKEN_DUPLICATE,
                &mut token
            ),
            0
        );
        let token = OwnedHandle::from_raw_handle(token);
        let mut len = SECURITY_MAX_SID_SIZE;
        let mut sid = [0u32; 17];
        assert_ne!(
            CreateWellKnownSid(
                WinBuiltinGuestsSid,
                null_mut(),
                sid.as_mut_ptr().cast(),
                &mut len
            ),
            0
        );
        let group = SID_AND_ATTRIBUTES {
            Sid: sid.as_mut_ptr().cast(),
            Attributes: 0,
        };
        let mut limited = null_mut();
        assert_ne!(
            CreateRestrictedToken(
                token.as_raw_handle(),
                0,
                0,
                null(),
                0,
                null(),
                1,
                &group,
                &mut limited
            ),
            0
        );
        let limited = OwnedHandle::from_raw_handle(limited);
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                assert_ne!(unsafe { RevertToSelf() }, 0)
            }
        }
        assert_ne!(ImpersonateLoggedOnUser(limited.as_raw_handle()), 0);
        let _reset = Reset;
        run()
    }
}

#[repr(C)]
struct Address {
    family: u16,
    path: [u8; 108],
}
impl Address {
    fn new(path: &Path) -> Self {
        let bytes = path.to_str().unwrap().as_bytes();
        assert!(bytes.len() < 108);
        let mut addr = Address {
            family: 1,
            path: [0; 108],
        };
        addr.path[..bytes.len()].copy_from_slice(bytes);
        addr
    }
    fn socket(&self) -> OwnedSocket {
        // SAFETY: Winsock 由下方标准库回环套接字初始化，成功句柄只移交一次。
        unsafe {
            let handle = libc::socket(self.family.into(), 1, 0);
            assert_ne!(handle, usize::MAX);
            OwnedSocket::from_raw_socket(handle as _)
        }
    }
    fn listen(&self) -> OwnedSocket {
        let socket = self.socket();
        // SAFETY: 地址遵循 Windows SOCKADDR_UN 的布局，套接字和地址在调用期间存活。
        unsafe {
            let raw = socket.as_raw_socket() as _;
            assert_eq!(
                libc::bind(raw, (&raw const *self).cast(), size_of::<Self>() as _),
                0
            );
            assert_eq!(libc::listen(raw, 4), 0);
        }
        socket
    }
    fn connect(&self) -> io::Result<()> {
        let socket = self.socket();
        // SAFETY: 仅访问本测试创建的本地 AF_UNIX 地址。
        if unsafe {
            libc::connect(
                socket.as_raw_socket() as _,
                (&raw const *self).cast(),
                size_of::<Self>() as _,
            )
        } != 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[test]
fn private_socket_rejects_restricted_token() {
    let _winsock = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let base = Temp(std::env::temp_dir().join(format!("jc{:016x}", rand::random::<u64>())));
    fs::create_dir(&base.0).unwrap();
    let acl = |path: &Path, args: &[&str]| {
        let result = std::process::Command::new(system("icacls.exe"))
            .arg(path)
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success());
    };
    let sid = crate::windows_data::test_current_sid().unwrap();
    acl(
        &base.0,
        &["/inheritance:r", "/grant:r", &format!("*{sid}:(OI)(CI)F")],
    );
    let path = base.0.join("test.sock");
    let address = Address::new(&path);
    let _server = address.listen();
    let held = pin(&path).unwrap();
    assert!(fs::rename(&path, base.0.join("moved")).is_err());
    assert!(fs::rename(&base.0, base.0.with_extension("moved")).is_err());
    address.connect().unwrap();
    let (open, denied) = restricted(|| (pin(&path), address.connect()));
    assert_eq!(
        open.unwrap_err().code.as_deref(),
        Some("CODEX_UNTRUSTED_ENDPOINT")
    );
    assert!(matches!(
        denied.unwrap_err().raw_os_error(),
        Some(5 | 10013)
    ));
    address.connect().unwrap();
    drop(held);
    // 只加 OWNER RIGHTS 未知 ACE，不给第三方授予任何权限。
    acl(&path, &["/L", "/grant", "*S-1-3-4:R"]);
    assert_eq!(
        pin(&path).unwrap_err().code.as_deref(),
        Some("CODEX_UNTRUSTED_ENDPOINT")
    );
}
