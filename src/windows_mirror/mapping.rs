//! 本地桌面命名对象。写端从不等待观察者，读端仅映射 FILE_MAP_READ。
use crate::windows_data;
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr,
};
use windows_sys::Win32::{
    Foundation::*,
    System::{Memory::*, Threading::*},
};

pub const LIMIT: usize = 40 * 1024;
const SIZE: usize = LIMIT + 4;
pub(super) struct Mapping {
    _file: OwnedHandle,
    mutex: OwnedHandle,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
}
impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: 仅持有一次 MapViewOfFile 成功返回的视图。
        unsafe {
            UnmapViewOfFile(self.view);
        }
    }
}
struct Guard<'a>(&'a OwnedHandle);
impl Drop for Guard<'_> {
    fn drop(&mut self) {
        // SAFETY: 等待和释放位于同一同步函数中，锁仍由当前线程持有。
        unsafe {
            ReleaseMutex(self.0.as_raw_handle());
        }
    }
}

fn owned(handle: HANDLE, creating: bool) -> io::Result<OwnedHandle> {
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: 仅接收下方创建或打开成功的新句柄，包括命名冲突时须关闭的句柄。
    unsafe {
        let handle = OwnedHandle::from_raw_handle(handle);
        if creating && GetLastError() == ERROR_ALREADY_EXISTS {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        Ok(handle)
    }
}

impl Mapping {
    pub(super) fn open(name: &str, create: bool) -> io::Result<Self> {
        let wide = |v: &str| v.encode_utf16().chain([0]).collect::<Vec<_>>();
        let lock = wide(&format!("{name}-lock"));
        let file = wide(name);
        // SAFETY: 名称以 NUL 终止，安全描述符在两个对象创建完后释放。拒绝复用既有对象。
        let (mutex, handle) = unsafe {
            if create {
                windows_data::with_user_acl(|attrs| {
                    let mutex = owned(CreateMutexW(attrs, 0, lock.as_ptr()), true)?;
                    let handle = owned(
                        CreateFileMappingW(
                            INVALID_HANDLE_VALUE,
                            attrs,
                            PAGE_READWRITE,
                            0,
                            SIZE as u32,
                            file.as_ptr(),
                        ),
                        true,
                    )?;
                    Ok((mutex, handle))
                })?
            } else {
                let mutex = owned(
                    OpenMutexW(PROCESS_SYNCHRONIZE | MUTEX_MODIFY_STATE, 0, lock.as_ptr()),
                    false,
                )?;
                let handle = owned(OpenFileMappingW(FILE_MAP_READ, 0, file.as_ptr()), false)?;
                (mutex, handle)
            }
        };
        // SAFETY: 视图至少为 SIZE 字节，若对象过小或权限不匹配则失败。
        let access = if create {
            FILE_MAP_WRITE
        } else {
            FILE_MAP_READ
        };
        let view = unsafe { MapViewOfFile(handle.as_raw_handle(), access, 0, 0, SIZE) };
        if view.Value.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            _file: handle,
            mutex,
            view,
        })
    }

    fn lock(&self, wait: u32) -> Option<Guard<'_>> {
        // SAFETY: 在借用期间句柄保持有效。遗弃的锁也需释放，本轮内容作废。
        match unsafe { WaitForSingleObject(self.mutex.as_raw_handle(), wait) } {
            WAIT_OBJECT_0 => Some(Guard(&self.mutex)),
            WAIT_ABANDONED => {
                drop(Guard(&self.mutex));
                None
            }
            _ => None,
        }
    }

    fn read(&self) -> Option<String> {
        let _guard = self.lock(5)?;
        // SAFETY: 读写均持有同一命名锁，长度受映射范围限制。数据复制后才释放锁。
        unsafe {
            let len = self.view.Value.cast::<u32>().read() as usize;
            if len > LIMIT {
                return None;
            }
            let bytes = std::slice::from_raw_parts(self.view.Value.cast::<u8>().add(4), len);
            Some(String::from_utf8_lossy(bytes).into_owned())
        }
    }
}

pub(super) struct Publisher(Mapping);
impl Publisher {
    pub(super) fn new(name: &str) -> io::Result<Self> {
        Ok(Self(Mapping::open(name, true)?))
    }
    pub(super) fn write(&self, data: &[u8]) {
        let Some(_guard) = self.0.lock(0) else { return };
        let data = &data[data.len().saturating_sub(LIMIT)..];
        // SAFETY: Publisher 只能持有新建的可写映射，数据和长度位于 SIZE 字节内。
        unsafe {
            ptr::copy_nonoverlapping(
                data.as_ptr(),
                self.0.view.Value.cast::<u8>().add(4),
                data.len(),
            );
            self.0.view.Value.cast::<u32>().write(data.len() as u32);
        }
    }
}
pub(super) fn snapshot(name: &str) -> Option<String> {
    Mapping::open(name, false).ok()?.read()
}

#[test]
fn mirror_mapping_permissions() {
    use windows_sys::Win32::Security::{Authorization::*, *};
    let name = format!(r"Local\JMux.Mirror.{}", uuid::Uuid::new_v4());
    let publisher = Publisher::new(&name).unwrap();
    assert!(Publisher::new(&name).is_err());
    publisher.write(b"readonly");
    let reader = Mapping::open(&name, false).unwrap();
    assert_eq!(reader.read().unwrap(), "readonly");
    // SAFETY: 查询本次测试新建对象的描述符，ACE 在 LocalFree 前有效。
    unsafe {
        for object in [&publisher.0._file, &publisher.0.mutex] {
            let (mut owner, mut acl, mut sd) = (ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
            assert_eq!(
                GetSecurityInfo(
                    object.as_raw_handle(),
                    SE_KERNEL_OBJECT,
                    OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                    &mut owner,
                    ptr::null_mut(),
                    &mut acl,
                    ptr::null_mut(),
                    &mut sd
                ),
                0
            );
            assert!(!owner.is_null() && !acl.is_null());
            assert_eq!((*acl).AceCount, 1);
            let mut ace = ptr::null_mut();
            assert_ne!(GetAce(acl, 0, &mut ace), 0);
            let entry = &*ace.cast::<ACCESS_ALLOWED_ACE>();
            assert_eq!(entry.Header.AceType, 0);
            assert_ne!(
                EqualSid(owner, (&raw const entry.SidStart).cast_mut().cast()),
                0
            );
            LocalFree(sd);
        }
        let denied = MapViewOfFile(reader._file.as_raw_handle(), FILE_MAP_WRITE, 0, 0, SIZE);
        assert!(denied.Value.is_null());
    }
}
