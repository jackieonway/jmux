//! 显式授权的本地工作区。逐级以不跟随重解析点的方式打开，浏览或创建进程期间一直持有所有祖先。
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
};
use windows_sys::Win32::Storage::FileSystem::*;

pub struct Directory {
    pub path: PathBuf,
    pub id: String,
    _pins: Vec<File>,
}

fn valid(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    super::allowed(&name.to_ascii_lowercase())
        && !name.contains([':', '/', '\\', '*', '?', '"', '<', '>', '|'])
        && !name.ends_with(['.', ' '])
        && !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !["COM", "LPT"].iter().any(|p| {
            stem.strip_prefix(p)
                .is_some_and(|s| s.chars().count() == 1 && "0123456789¹²³".contains(s))
        })
}

mod drives;
mod files;
pub use files::*;

fn local(input: &str) -> Option<PathBuf> {
    local_path(input, false)
}

fn local_path(input: &str, private_config: bool) -> Option<PathBuf> {
    let s = input.replace('/', "\\");
    let b = s.as_bytes();
    if b.len() < 3 || b.len() > 4096 || !b[0].is_ascii_alphabetic() || &b[1..3] != b":\\" {
        return None;
    }
    let mut path = PathBuf::from(s[..3].to_ascii_uppercase());
    let tail = s[3..].strip_suffix('\\').unwrap_or(&s[3..]);
    if !tail.is_empty() {
        for name in tail.split('\\') {
            if !valid(name) && !(private_config && name.eq_ignore_ascii_case(".claude")) {
                return None;
            }
            path.push(name);
        }
    }
    Some(path)
}

fn pin(path: &Path, identity: &mut Sha256) -> Option<File> {
    pin_shared(path, identity, FILE_SHARE_READ)
}
fn pin_shared(path: &Path, identity: &mut Sha256, share: u32) -> Option<File> {
    let file = OpenOptions::new()
        .read(true)
        .access_mode(FILE_READ_ATTRIBUTES | FILE_LIST_DIRECTORY)
        .share_mode(share)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
        .ok()?;
    identify(&file, path, identity, true)?;
    Some(file)
}

fn identify(file: &File, path: &Path, identity: &mut Sha256, directory: bool) -> Option<()> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: file 持有此次查询的目录句柄，输出缓冲区有效。
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != directory
        || (!directory && info.nNumberOfLinks != 1)
    {
        return None;
    }
    let mut buffer = vec![0u16; 32768];
    // SAFETY: 容量单位为 UTF-16 码元，返回值超界时拒绝使用结果。
    let n = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            buffer.as_mut_ptr(),
            buffer.len() as u32,
            0,
        )
    } as usize;
    if n == 0 || n >= buffer.len() {
        return None;
    }
    let final_name = String::from_utf16(&buffer[..n]).ok()?;
    if !drives::matches_handle(path, &final_name) {
        return None;
    }
    // 同一对象被改名后，旧选择也应失效。使用句柄返回的名称，拒绝短路径别名。
    identity.update(final_name.as_bytes());
    identity.update([0]);
    for v in [
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
        info.ftCreationTime.dwHighDateTime,
        info.ftCreationTime.dwLowDateTime,
    ] {
        identity.update(v.to_le_bytes());
    }
    Some(())
}

/// 配额采集只接受私有固定盘路径，父目录由返回值持续固定。
pub(crate) fn quota_path(dir: &Path) -> Option<PathBuf> {
    local_path(dir.to_str()?, true)
}
pub(crate) fn quota_folder(dir: &Path) -> Option<Directory> {
    let dir = quota_path(dir)?;
    open_shared(
        &dir,
        dir.clone(),
        None,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
        false,
    )
}

pub(crate) fn quota_file(file: &File, path: &Path) -> bool {
    identify(file, path, &mut Sha256::new(), false).is_some()
        && crate::windows_data::owns_file(file)
}

/// 只允许按固定布局打开本机 CLI 的确切 UUID。绝不扫描相邻项目或导入私人历史。
pub fn claude_transcript(cwd: &str, session: uuid::Uuid) -> Option<(File, String)> {
    let config = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::config::home_dir().join(".claude"));
    let config = local_path(config.to_str()?, true)?;
    let project: String = cwd
        .encode_utf16()
        .map(|unit| {
            u8::try_from(unit)
                .ok()
                .filter(u8::is_ascii_alphanumeric)
                .map(char::from)
                .unwrap_or('-')
        })
        .collect();
    let parent = config.join("projects").join(project);
    let pinned = open(&parent, "")?;
    let path = pinned.path.join(format!("{session}.jsonl"));
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&path)
        .ok()?;
    let mut identity = Sha256::new();
    identity.update(pinned.id.as_bytes());
    identify(&file, &path, &mut identity, false)?;
    if !crate::windows_data::owns_file(&file) {
        return None;
    }
    Some((file, format!("{:x}", identity.finalize())))
}

fn open(root: &Path, input: &str) -> Option<Directory> {
    let path = match input {
        "" | "~" => root.to_owned(),
        _ => local(input)?,
    };
    if !path.starts_with(root) {
        return None;
    }
    open_checked(root, path, None)
}

fn open_checked(root: &Path, path: PathBuf, expected_root: Option<&str>) -> Option<Directory> {
    open_shared(root, path, expected_root, FILE_SHARE_READ, false)
}
fn open_shared(
    root: &Path,
    path: PathBuf,
    expected_root: Option<&str>,
    share: u32,
    account: bool,
) -> Option<Directory> {
    let mut pins = vec![];
    let mut id = Sha256::new();
    for part in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if pins.is_empty() {
            drives::check_volume(part, account, &mut id)?;
        }
        // 替换配置文件需要父目录共享写入，所有祖先和目标目录都禁止共享删除。
        pins.push(pin_shared(
            part,
            &mut id,
            if part == path { share } else { FILE_SHARE_READ },
        )?);
        // 嵌套根指向同一目录时，选择凭据仍绑定当次授权的根。
        if part == root {
            id.update(b"\0JMux workspace root\0");
            if expected_root
                .is_some_and(|expected| format!("{:x}", id.clone().finalize()) != expected)
            {
                return None;
            }
        }
    }
    Some(Directory {
        path,
        id: format!("{:x}", id.finalize()),
        _pins: pins,
    })
}

#[derive(serde::Serialize)]
struct Root {
    path: PathBuf,
    id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceMode {
    Account,
    Configured,
}

/// 保留显式授权根列表供旧客户端和历史过滤，账号模式不隐式添加盘根。
pub struct Roots(Vec<Root>, WorkspaceMode);

impl Roots {
    pub fn mode(&self) -> &'static str {
        match self.1 {
            WorkspaceMode::Account => "account",
            WorkspaceMode::Configured => "configured",
        }
    }

    pub fn from_config(env: &std::collections::HashMap<String, String>) -> Option<Self> {
        let value = |key: &str| env.get(key).map(String::as_str);
        let mode = match value("JMUX_WORKSPACE_MODE") {
            Some("account") => WorkspaceMode::Account,
            None | Some("configured") => WorkspaceMode::Configured,
            _ => return None,
        };
        let home = value("JMUX_WORKSPACE_HOME");
        let extra = value("JMUX_WORKSPACE_ROOTS");
        if mode == WorkspaceMode::Account && home.is_none() {
            // 不允许用孤立的附加根或通配符替代主根。
            if !serde_json::from_str::<Vec<String>>(extra.unwrap_or("[]"))
                .ok()?
                .is_empty()
                || value("JMUX_WORKSPACE_DRIVES").is_some_and(|s| !s.trim().is_empty())
            {
                return None;
            }
            return Some(Self(Vec::new(), mode));
        }
        let mut roots = Self::parse(home, extra)?.with_drives(value("JMUX_WORKSPACE_DRIVES"))?;
        roots.1 = mode;
        Some(roots)
    }

    pub fn parse(home: Option<&str>, extra: Option<&str>) -> Option<Self> {
        let additional: Vec<String> = serde_json::from_str(extra.unwrap_or("[]")).ok()?;
        let mut roots = Vec::new();
        for raw in std::iter::once(home?).chain(additional.iter().map(String::as_str)) {
            let path = local(raw)?;
            if !roots.is_empty() && path.parent().is_none() {
                return None;
            }
            let id = open(&path, "")?.id;
            if roots.iter().any(|r: &Root| r.id == id) {
                return None;
            }
            roots.push(Root { path, id });
        }
        Some(Self(roots, WorkspaceMode::Configured))
    }

    fn with_drives(mut self, setting: Option<&str>) -> Option<Self> {
        let Some(setting) = setting else {
            return Some(self);
        };
        let all = setting.trim() == "*";
        for drive in drives() {
            if !all
                && !setting
                    .split(',')
                    .any(|d| d.trim().eq_ignore_ascii_case(&drive[..2]))
            {
                continue;
            }
            let path = PathBuf::from(drive);
            if self.0.iter().any(|r| r.path == path) {
                continue;
            }
            if let Some(dir) = open(&path, "") {
                self.0.push(Root { path, id: dir.id });
            }
        }
        Some(self)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    // 仅旧客户端省略 rootId 时回到主根。未知标识绝不降级。
    pub fn select(&self, id: Option<&str>) -> Option<Directory> {
        let root = match id {
            Some(id) => self.0.iter().find(|r| r.id == id)?,
            None => self.0.first()?,
        };
        recheck(&root.path, "", &root.id)
    }

    pub fn browse(
        &self,
        id: Option<&str>,
        input: &str,
        index: usize,
        hidden: bool,
        query: &str,
    ) -> Option<Value> {
        let root = self.select(id)?;
        let mut data = page(&root.path, input, index, hidden, query)?;
        data["rootId"] = json!(root.id);
        data["roots"] = json!(self.0);
        data["drives"] = json!(drives());
        Some(data)
    }
}

// 进程启动时记录根身份，不持有长期目录锁。每次浏览及启动均重新核对。
fn drives() -> Vec<String> {
    // SAFETY: 无输入指针。列出系统盘符，能否进入仍由固定盘与授权根校验决定。
    let bits = unsafe { GetLogicalDrives() };
    (0..26)
        .filter(|i| bits & (1 << i) != 0)
        .map(|i| format!("{}:\\", (b'A' + i) as char))
        .collect()
}

pub fn workspaces() -> Option<&'static Roots> {
    static ROOTS: std::sync::OnceLock<Option<Roots>> = std::sync::OnceLock::new();
    ROOTS
        .get_or_init(|| Roots::from_config(&crate::config::env_map()))
        .as_ref()
}

/// 外部 Codex 线程仅提供绝对 cwd；从已授权根中选择最具体的匹配。
/// 持有根和项目祖先句柄，不能在校验与使用之间将其替换为联接。
pub fn open_thread(cwd: &str) -> Option<Directory> {
    let roots = workspaces()?;
    let path = local(cwd)?;
    let root = roots
        .0
        .iter()
        .filter(|root| path.starts_with(&root.path))
        .max_by_key(|root| root.path.components().count())?;
    open_checked(&root.path, path, Some(&root.id))
}

pub fn account_mode() -> bool {
    workspaces().is_some_and(|r| r.1 == WorkspaceMode::Account)
}

/// 只允许使用先前核验并绑定到具体线程的目录身份。
pub fn open_bound(cwd: &str, expected: &str) -> Option<Directory> {
    if let Some(dir) = open_thread(cwd).filter(|dir| dir.id == expected) {
        return Some(dir);
    }
    if !account_mode() {
        return None;
    }
    let path = local(cwd)?;
    recheck(path.ancestors().last()?, cwd, expected)
}

pub fn configured() -> Option<PathBuf> {
    Some(workspaces()?.select(None)?.path)
}

pub fn recheck(root: &Path, input: &str, expected: &str) -> Option<Directory> {
    let dir = if !input.is_empty() && root.parent().is_none() && account_mode() {
        let path = local(input)?;
        if !path.starts_with(root) || files::protected(&path) {
            return None;
        }
        open_shared(root, path, None, FILE_SHARE_READ, true)?
    } else {
        open(root, input)?
    };
    (dir.id == expected).then_some(dir)
}

pub fn page(root: &Path, input: &str, page: usize, hidden: bool, query: &str) -> Option<Value> {
    let dir = open(root, input)?;
    list_page(root, &dir, page, hidden, query)
}

fn list_page(
    root: &Path,
    dir: &Directory,
    page: usize,
    hidden: bool,
    query: &str,
) -> Option<Value> {
    let parent = if dir.path == root {
        None
    } else {
        dir.path.parent()
    };
    let needle = query.trim().to_lowercase();
    let mut entries = Vec::new();
    for entry in fs::read_dir(&dir.path).ok()?.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !valid(&name)
            || (!hidden && name.starts_with('.'))
            || !name.to_lowercase().contains(&needle)
            || !entry.file_type().is_ok_and(|t| t.is_dir())
        {
            continue;
        }
        let path = dir.path.join(&name);
        if !files::protected(&path) && pin(&path, &mut Sha256::new()).is_some() {
            entries.push((name, path))
        }
    }
    entries.sort();
    let start = page.saturating_mul(50);
    let end = start.saturating_add(50);
    let children = &entries[start.min(entries.len())..end.min(entries.len())];
    Some(json!({
        "home":root,"current":dir.path,"parent":parent,"directoryId":dir.id,"exact":true,
        "entries":children.iter().map(|(name,path)|json!({"name":name,"path":path})).collect::<Vec<_>>(),
        "suggestions":children.iter().map(|(_,path)|path).collect::<Vec<_>>(),
        "hasMore":entries.len()>end,"fullAccessEnabled":true
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_paths() {
        for s in [
            "",
            "..",
            r"C:relative",
            r"C:\work\..\other",
            r"\\server\share",
            r"\\?\C:\dir",
            r"\\.\C:\",
            r"C:\con.txt",
            r"C:\work. ",
            r"C:\work:stream",
            r"C:\.SSH",
        ] {
            assert!(local(s).is_none(), "{s}");
        }
        assert!(open(Path::new(r"C:\work"), r"D:\work").is_none());
        assert!(open(Path::new(r"C:\work"), r"C:\work2").is_none());
    }
    #[test]
    fn workspace_mode_requires_explicit_opt_in() {
        let mut env = std::collections::HashMap::new();
        assert!(Roots::from_config(&env).is_none());
        for mode in ["", "configured", "all", "Account"] {
            env.insert("JMUX_WORKSPACE_MODE".into(), mode.into());
            assert!(Roots::from_config(&env).is_none());
        }
        env.insert("JMUX_WORKSPACE_MODE".into(), "account".into());
        let empty = Roots::from_config(&env).unwrap();
        assert_eq!(empty.mode(), "account");
        assert_eq!(empty.len(), 0);
        assert!(empty.select(None).is_none());
        env.insert("JMUX_WORKSPACE_DRIVES".into(), "*".into());
        assert!(Roots::from_config(&env).is_none());
        env.remove("JMUX_WORKSPACE_DRIVES");
        let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&path).unwrap();
        env.insert("JMUX_WORKSPACE_HOME".into(), path.to_str().unwrap().into());
        let account = Roots::from_config(&env).unwrap();
        assert_eq!(account.len(), 1);
        env.remove("JMUX_WORKSPACE_MODE");
        let legacy = Roots::from_config(&env).unwrap();
        assert_eq!(legacy.mode(), "configured");
        assert_eq!(
            account.select(None).unwrap().id,
            legacy.select(None).unwrap().id
        );
        fs::remove_dir(path).unwrap();
    }

    #[test]
    fn multiple_workspace_roots() {
        let parent = std::env::temp_dir().join(format!("jmux-{}", uuid::Uuid::new_v4()));
        let a = parent.join("工作区 甲");
        let b = parent.join("工作区 乙");
        for base in [&a, &b] {
            fs::create_dir_all(base.join("同名 项目")).unwrap();
        }
        for i in 0..50 {
            fs::create_dir(b.join(format!("p{i:02}"))).unwrap();
        }
        fs::create_dir(b.join(".隐藏")).unwrap();
        let home = a.to_str();
        let extra = json!([b]).to_string();
        assert!(Roots::parse(None, Some(&extra)).is_none());
        for invalid in [
            json!([a]),
            json!([b, b]),
            json!([b.join("missing")]),
            json!([r"\\server\dir"]),
            json!([r"\\?\C:\dir"]),
            json!([r"C:\"]),
            json!([1]),
            json!("not an array"),
        ] {
            assert!(Roots::parse(home, Some(&invalid.to_string())).is_none());
        }
        let roots = Roots::parse(home, Some(&extra)).unwrap();
        let drive = &home.unwrap()[..2];
        let all = Roots::parse(home, None)
            .unwrap()
            .with_drives(Some(drive))
            .unwrap();
        let volume = all.0.iter().find(|r| r.path.parent().is_none()).unwrap();
        assert!(all.select(Some(&volume.id)).is_some());
        assert_eq!(roots.len(), 2);
        let first = roots.browse(None, "~", 0, false, "").unwrap();
        assert!(first["drives"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == &format!("{drive}\\")));
        assert_eq!(first["home"], json!(a));
        assert_eq!(first["roots"].as_array().unwrap().len(), 2);
        assert_ne!(first["rootId"], first["roots"][1]["id"]);
        let id = first["roots"][1]["id"].as_str();
        let second = roots.browse(id, "~", 0, false, "").unwrap();
        assert_eq!(second["home"], json!(b));
        assert_eq!(second["entries"].as_array().unwrap().len(), 50);
        assert_eq!(second["hasMore"], true);
        let next = roots.browse(id, "~", 1, false, "").unwrap();
        assert_eq!(next["entries"].as_array().unwrap().len(), 1);
        assert_eq!(next["entries"][0]["name"], "同名 项目");
        assert_eq!(
            roots.browse(id, "~", 0, true, "隐藏").unwrap()["entries"][0]["name"],
            ".隐藏"
        );
        let project = b.join("同名 项目");
        let path = project.to_str().unwrap();
        assert!(roots.browse(None, path, 0, false, "").is_none());
        assert!(roots
            .browse(id, a.to_str().unwrap(), 0, false, "")
            .is_none());
        assert!(roots.browse(Some("unknown"), "~", 0, false, "").is_none());
        let selected = roots.browse(id, path, 0, false, "").unwrap();
        let sid = selected["directoryId"].as_str().unwrap();
        assert_eq!(recheck(&b, path, sid).unwrap().path, project);
        assert!(recheck(&project, path, sid).is_none());
        assert!(recheck(&a, a.join("同名 项目").to_str().unwrap(), sid).is_none());
        assert!(Roots::parse(home, None).unwrap().select(id).is_none());
        assert!(Roots::parse(home, Some("[]")).unwrap().select(id).is_none());
        fs::rename(&b, parent.join("old")).unwrap();
        fs::create_dir_all(&project).unwrap();
        assert!(roots.select(id).is_none());
        assert!(recheck(&b, path, sid).is_none());
        assert!(roots.select(None).is_some());
        fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn workspace_identity() {
        let root = std::env::temp_dir().join(format!("工作 空间-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        let project = root.join("项目 甲");
        fs::create_dir(&project).unwrap();
        for i in 0..52 {
            fs::create_dir(root.join(format!("p{i:02}"))).unwrap()
        }
        let top = page(&root, "~", 0, false, "").unwrap();
        assert!(top["parent"].is_null());
        assert_eq!(top["entries"].as_array().unwrap().len(), 50);
        assert_eq!(top["hasMore"], true);
        assert_eq!(
            page(&root, "", 1, false, "").unwrap()["suggestions"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        assert_eq!(
            page(&root, "", 0, false, "甲").unwrap()["entries"][0]["path"],
            json!(project)
        );
        let path = project.to_str().unwrap();
        let selected = page(&root, path, 0, false, "").unwrap();
        assert_eq!(selected["parent"], json!(root));
        let id = selected["directoryId"].as_str().unwrap();
        let held = recheck(&root, path, id).unwrap();
        assert!(fs::rename(&project, root.join("old")).is_err());
        drop(held);
        fs::rename(&project, root.join("old")).unwrap();
        assert!(recheck(&root, path, id).is_none());
        fs::create_dir(&project).unwrap();
        assert!(recheck(&root, path, id).is_none());
        fs::remove_dir(&project).unwrap();
        // 命令与参数均为固定夹具，不接收用户输入。
        let status = std::process::Command::new("cmd.exe")
            .current_dir(&root)
            .args(["/d", "/c", "mklink", "/J", "junction", ".."])
            .output()
            .unwrap();
        assert!(status.status.success());
        fs::rename(root.join("junction"), &project).unwrap();
        assert!(recheck(&root, path, id).is_none());
        assert!(page(&root, path, 0, false, "").is_none());
        assert!(page(&root, "", 0, false, "甲").unwrap()["entries"]
            .as_array()
            .unwrap()
            .is_empty());
        fs::remove_dir(&project).unwrap();
        fs::remove_dir_all(root).unwrap();
    }
}

/// 技能与命令只读取已授权项目或本机 Claude 配置内的 Markdown 元数据。
pub fn skill_metadata(path: &Path, limit: usize) -> Vec<(String, String)> {
    use std::io::Read;
    let Some(root) = path.to_str().and_then(|s| local_path(s, true)) else {
        return Vec::new();
    };
    let Some(pinned) = open(&root, "") else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(&pinned.path) else {
        return Vec::new();
    };
    let mut names = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| valid(name))
        .collect::<Vec<_>>();
    names.sort();
    names
        .into_iter()
        .filter_map(|name| {
            let entry = root.join(&name);
            let folder = pin(&entry, &mut Sha256::new());
            let path = if folder.is_some() {
                entry.join("SKILL.md")
            } else if name.ends_with(".md") {
                entry
            } else {
                return None;
            };
            let file = OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&path)
                .ok()?;
            identify(&file, &path, &mut Sha256::new(), false)?;
            if !crate::windows_data::owns_file(&file) {
                return None;
            }
            let mut text = String::new();
            file.take(64 * 1024).read_to_string(&mut text).ok()?;
            Some((name, text))
        })
        .take(limit)
        .collect()
}
