//! 账号模式只在选中盘符时打开目录。显式授权根和私有配置继续限定在固定盘。
use super::*;
use crate::errors::AppError;
use std::{collections::HashMap, sync::OnceLock, time::Duration};
use windows_sys::Win32::{
    NetworkManagement::WNet::WNetGetConnectionW,
    System::WindowsProgramming::{
        DRIVE_CDROM, DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOTE, DRIVE_REMOVABLE,
    },
};

fn mapped_target(path: &Path) -> Option<String> {
    let name = path.to_str()?.get(..2)?;
    let key = [name.as_bytes()[0] as u16, b':' as u16, 0];
    let mut buf = vec![0u16; 32768];
    let mut n = buf.len() as u32;
    // SAFETY: 本地盘符和返回的 UNC 路径按 NUL 结尾的 UTF-16 处理。
    if unsafe { WNetGetConnectionW(key.as_ptr(), buf.as_mut_ptr(), &mut n) } != 0 {
        return None;
    }
    let unc = String::from_utf16(&buf[..buf.iter().position(|v| *v == 0)?]).ok()?;
    Some(unc.strip_prefix(r"\\")?.trim_end_matches('\\').to_owned())
}

pub(super) fn matches_handle(path: &Path, final_name: &str) -> bool {
    let Some(actual) = final_name.strip_prefix(r"\\?\") else {
        return false;
    };
    let Some(requested) = path.to_str() else {
        return false;
    };
    if let Some(remote) = actual.strip_prefix(r"UNC\") {
        let Some(target) = mapped_target(path) else {
            return false;
        };
        let Some(suffix) = requested.get(2..) else {
            return false;
        };
        return remote
            .trim_end_matches('\\')
            .eq_ignore_ascii_case(format!("{target}{suffix}").trim_end_matches('\\'));
    }
    actual.eq_ignore_ascii_case(requested)
}

fn volume_access(
    kind: u32,
    account: bool,
    mapping: impl FnOnce() -> Option<String>,
    id: &mut Sha256,
) -> Option<()> {
    match kind {
        DRIVE_FIXED => (),
        DRIVE_REMOVABLE | DRIVE_CDROM | DRIVE_RAMDISK if account => (),
        DRIVE_REMOTE if account => {
            id.update(b"JMux mapped drive\0");
            id.update(mapping()?.as_bytes());
            id.update([0]);
        }
        _ => return None,
    }
    Some(())
}

pub(super) fn check_volume(root: &Path, account: bool, id: &mut Sha256) -> Option<()> {
    let drive: Vec<_> = root.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: 已解析为以 NUL 结束的盘符根。
    volume_access(
        unsafe { GetDriveTypeW(drive.as_ptr()) },
        account,
        || mapped_target(root),
        id,
    )
}

fn changed() -> AppError {
    AppError::new(409, "WORKSPACE_CHANGED", "盘符或目录已改变，请重新选择。")
}
fn invalid() -> AppError {
    AppError::new(400, "INVALID_DIRECTORY", "请输入当前盘符下的完整目录路径。")
}

fn volume(letter: &str) -> Option<PathBuf> {
    let b = letter.as_bytes();
    if !matches!(b, [_, b':'] | [_, b':', b'\\']) || !b[0].is_ascii_alphabetic() {
        return None;
    }
    Some(PathBuf::from(format!(
        "{}:\\",
        b[0].to_ascii_uppercase() as char
    )))
}

fn drive_id(root: &Directory) -> String {
    format!("drive:{}:{}", &root.path.to_string_lossy()[..1], root.id)
}

// 每个盘最多两个未完成的系统调用，超时后由实际工作线程释放名额。
// 网络共享阻塞时不占用 Tokio 调度线程，也不挤掉其他盘符的请求。
async fn probe<T: Send + 'static>(
    letter: u8,
    wait: Duration,
    read: impl FnOnce() -> Result<T, AppError> + Send + 'static,
) -> Result<T, AppError> {
    use tokio::sync::{oneshot, Semaphore};
    static SLOTS: OnceLock<[Semaphore; 26]> = OnceLock::new();
    let unavailable = || AppError::new(503, "DRIVE_BUSY", "盘符暂时无响应，请稍后重试。");
    let permit = SLOTS.get_or_init(|| std::array::from_fn(|_| Semaphore::new(2)))
        [(letter - b'A') as usize]
        .try_acquire()
        .map_err(|_| unavailable())?;
    let (tx, rx) = oneshot::channel();
    std::thread::Builder::new()
        .name("jmux-directory".into())
        .spawn(move || {
            let _permit = permit;
            let _ = tx.send(read());
        })
        .map_err(|_| unavailable())?;
    tokio::time::timeout(wait, rx)
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())?
}

impl Roots {
    /// 仅新建与初始引用可用动态盘根，已有任务和镜像仍用原显式授权。
    pub fn launch_root(&self, id: Option<&str>) -> Option<Directory> {
        if let Some(encoded) = id.and_then(|s| s.strip_prefix("drive:")) {
            if self.1 != WorkspaceMode::Account {
                return None;
            }
            let (letter, expected) = encoded.split_once(':')?;
            let path = volume(&format!("{letter}:"))?;
            return open_shared(&path, path.clone(), Some(expected), FILE_SHARE_READ, true);
        }
        self.select(id)
    }

    pub async fn account_page(&self, params: HashMap<String, String>) -> Result<Value, AppError> {
        if self.1 != WorkspaceMode::Account {
            return Err(AppError::new(
                403,
                "WORKSPACE_RESTRICTED",
                "请在已授权的工作区内选择。",
            ));
        }
        if let Some(view) = params.get("view") {
            if view != "drives" || params.contains_key("drive") || params.contains_key("rootId") {
                return Err(invalid());
            }
            let home = std::env::var("USERPROFILE").ok().as_deref().and_then(local);
            return Ok(
                json!({"home":home.unwrap_or_default(),"drives":drives(),"suggestions":[],"roots":[]}),
            );
        }
        let root = params
            .get("drive")
            .and_then(|s| volume(s))
            .ok_or_else(invalid)?;
        let letter = root.to_str().ok_or_else(invalid)?.as_bytes()[0];
        probe(letter, Duration::from_secs(5), move || {
            let expected = params.get("rootId");
            let prefix = params.get("prefix").map(String::as_str).unwrap_or("");
            let path = match prefix {
                "" | "~" => root.clone(),
                _ => local(prefix)
                    .filter(|p| p.starts_with(&root))
                    .ok_or_else(invalid)?,
            };
            let target =
                open_shared(&root, root.clone(), None, FILE_SHARE_READ, true).ok_or_else(|| {
                    if expected.is_some() {
                        changed()
                    } else {
                        AppError::new(404, "DRIVE_UNAVAILABLE", "盘符离线、无介质或无法访问。")
                    }
                })?;
            let id = drive_id(&target);
            if expected.is_some_and(|v| v != &id) {
                return Err(changed());
            }
            if files::protected(&path) {
                return Err(AppError::new(
                    403,
                    "PRIVATE_DIRECTORY",
                    "不能选择私有目录。",
                ));
            }
            let dir = open_shared(&root, path, Some(&target.id), FILE_SHARE_READ, true)
                .ok_or_else(changed)?;
            if params
                .get("directoryId")
                .is_some_and(|expected| expected != &dir.id)
            {
                return Err(changed());
            }
            let mut data = list_page(
                &root,
                &dir,
                params.get("page").and_then(|v| v.parse().ok()).unwrap_or(0),
                params.get("hidden").is_some_and(|v| v == "1"),
                params.get("q").map(String::as_str).unwrap_or(""),
            )
            .ok_or_else(|| AppError::new(403, "DIRECTORY_UNAVAILABLE", "无法列出此文件夹。"))?;
            // 核验读取期间的盘符重映射，丢弃指向旧卷的结果。
            let checked = open_shared(
                &root,
                dir.path.clone(),
                Some(&target.id),
                FILE_SHARE_READ,
                true,
            )
            .ok_or_else(changed)?;
            if checked.id != dir.id {
                return Err(changed());
            }
            data["rootId"] = json!(id);
            Ok(data)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> Roots {
        Roots(Vec::new(), WorkspaceMode::Account)
    }
    #[test]
    fn volume_policy_and_mapping_identity() {
        use windows_sys::Win32::System::WindowsProgramming::DRIVE_NO_ROOT_DIR;
        let identity = |kind, account, target: Option<&str>| {
            let mut id = Sha256::new();
            volume_access(kind, account, || target.map(str::to_owned), &mut id)?;
            Some(id.finalize())
        };
        assert!(identity(DRIVE_NO_ROOT_DIR, true, None).is_none());
        assert!(identity(DRIVE_REMOVABLE, false, None).is_none());
        assert!(identity(DRIVE_REMOVABLE, true, None).is_some());
        assert!(identity(DRIVE_REMOTE, true, None).is_none());
        assert!(identity(DRIVE_REMOTE, false, Some(r"server\one")).is_none());
        assert_ne!(
            identity(DRIVE_REMOTE, true, Some(r"server\one")),
            identity(DRIVE_REMOTE, true, Some(r"server\two"))
        );
    }

    #[tokio::test]
    async fn account_drives() {
        let root = std::env::temp_dir().join(format!("jmux-drives-{}", uuid::Uuid::new_v4()));
        let name = root.to_str().unwrap();
        let drive = &name[..2];
        fs::create_dir_all(root.join("中文 项目")).unwrap();
        fs::create_dir(root.join(".ssh")).unwrap();
        let disk = account()
            .account_page(HashMap::from([("view".into(), "drives".into())]))
            .await
            .unwrap();
        assert!(disk["drives"]
            .as_array()
            .unwrap()
            .contains(&json!(format!("{drive}\\"))));
        let mut request = HashMap::from([
            ("drive".into(), drive.to_lowercase()),
            ("prefix".into(), name.to_owned()),
        ]);
        let first = account().account_page(request.clone()).await.unwrap();
        assert_eq!(first["current"], name);
        assert_eq!(first["entries"][0]["name"], "中文 项目");
        assert_eq!(first["entries"].as_array().unwrap().len(), 1);
        request.insert("rootId".into(), first["rootId"].as_str().unwrap().into());
        let mut stale = request.clone();
        stale.insert(
            "directoryId".into(),
            first["directoryId"].as_str().unwrap().to_owned(),
        );
        let old = root.with_extension("old");
        fs::rename(&root, &old).unwrap();
        fs::create_dir(&root).unwrap();
        assert_eq!(account().account_page(stale).await.unwrap_err().status, 409);
        fs::remove_dir_all(old).unwrap();
        request.insert("prefix".into(), "~".into());
        let top = account().account_page(request.clone()).await.unwrap();
        assert_eq!(top["current"], format!("{drive}\\"));
        assert!(top["parent"].is_null());
        request.insert("rootId".into(), "drive:C:old".into());
        assert_eq!(
            account()
                .account_page(request.clone())
                .await
                .unwrap_err()
                .status,
            409
        );
        let limited = Roots::parse(Some(name), None).unwrap();
        assert_eq!(
            limited
                .account_page(request.clone())
                .await
                .unwrap_err()
                .status,
            403
        );
        for invalid in [
            r"\\server\share",
            r"\\?\C:\",
            r"1:",
            r"C:\fake",
            r"C:.",
            r"C:/../",
        ] {
            request.insert("drive".into(), invalid.into());
            assert_eq!(
                account()
                    .account_page(request.clone())
                    .await
                    .unwrap_err()
                    .status,
                400
            );
        }
        request.remove("rootId");
        request.insert("drive".into(), drive.into());
        for invalid in [r"\\share\foo", r"\\.\C:\", r"C:\folder\..\x", r"C:\.ssh"] {
            request.insert("prefix".into(), invalid.into());
            assert!(account().account_page(request.clone()).await.is_err());
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn slow_disk_does_not_block_others() {
        let (done, mut pending) = tokio::sync::oneshot::channel();
        let slow = probe(b'Z', Duration::from_millis(100), move || {
            std::thread::sleep(Duration::from_secs(30));
            let _ = done.send(());
            Ok("old")
        })
        .await;
        assert_eq!(slow.unwrap_err().status, 503);
        let fast = probe(b'Y', Duration::from_secs(1), || Ok("selected"))
            .await
            .unwrap();
        assert!(pending.try_recv().is_err());
        pending.await.unwrap();
        assert_eq!(fast, "selected");
    }
}
