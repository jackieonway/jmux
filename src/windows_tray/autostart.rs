//! 只维护与当前程序及实例匹配的 Run 值。
use super::*;
use windows_sys::Win32::System::Registry::*;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "JMux";

fn command() -> io::Result<String> {
    let exe = std::env::current_exe()?;
    let path = exe.to_str().ok_or(io::ErrorKind::InvalidData)?;
    let host = console_host()?;
    let host = host.to_str().ok_or(io::ErrorKind::InvalidData)?;
    Ok(format!(r#""{host}" --headless "{path}" tray --autostart"#))
}

fn read(key: &[u16]) -> io::Result<Option<String>> {
    read_value(key, NAME)
}

pub(super) fn read_value(key: &[u16], name: &str) -> io::Result<Option<String>> {
    let mut buf = vec![0u16; 32768];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: 返回长度单位为字节，缓冲区在调用期间有效。
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut len,
        )
    };
    match status {
        ERROR_FILE_NOT_FOUND => Ok(None),
        ERROR_SUCCESS => Ok(Some(String::from_utf16_lossy(
            &buf[..(len as usize / 2).saturating_sub(1)],
        ))),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

pub(super) fn active() -> bool {
    command().is_ok_and(|cmd| read(&wide(RUN)).is_ok_and(|v| v.as_ref() == Some(&cmd)))
}
pub(super) fn toggle() -> io::Result<()> {
    for key in ["JMUX_DATA_DIR", "JMUX_ENV_FILE", "DATABASE_PATH"] {
        if std::env::var_os(key).is_some() {
            return Err(io::Error::other(
                "检测到自定义数据路径，请在相同启动环境中管理自启。",
            ));
        }
    }
    change(RUN, &command()?, !active())
}
fn change(key: &str, cmd: &str, on: bool) -> io::Result<()> {
    let key = wide(key);
    let before = read(&key)?;
    if before.as_deref().is_some_and(|v| v != cmd) {
        return Err(io::Error::other("启动项属于其他安装路径，已保留。"));
    }
    if on == before.is_some() {
        return Ok(());
    }
    let value = wide(cmd);
    // SAFETY: 名称和内容均为以 NUL 结尾的 UTF-16，只操作当前用户的指定值。
    let status = unsafe {
        if on {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                wide(NAME).as_ptr(),
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            )
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), wide(NAME).as_ptr())
        }
    };
    if status != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    Ok(())
}

#[test]
fn tray_startup_owns_only_its_value() {
    let key = format!(r"Software\JMux-test-{}", uuid::Uuid::new_v4());
    let cmd = command().unwrap();
    assert_eq!(
        cmd,
        format!(
            r#""{}" --headless "{}" tray --autostart"#,
            console_host().unwrap().display(),
            std::env::current_exe().unwrap().display()
        )
    );
    change(&key, &cmd, true).unwrap();
    assert!(change(&key, "other", false).is_err());
    assert_eq!(read(&wide(&key)).unwrap().as_deref(), Some(cmd.as_str()));
    change(&key, &cmd, false).unwrap();
    assert_eq!(read(&wide(&key)).unwrap(), None);
    // SAFETY: 只删除本次测试唯一的空键。
    assert_eq!(
        unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, wide(&key).as_ptr()) },
        ERROR_SUCCESS
    );
}
