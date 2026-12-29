//! 文件访问只接受由已绑定的会话或已核验的新建目录传入的工作目录。
use super::*;
use crate::errors::AppError;
use crate::workspace::unavailable;

// 配置目录可能移到工作区内，即使名称不是点目录也不能从文件接口访问。
fn protected(path: &Path) -> bool {
    static PRIVATE: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let normalize = |p: &Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    let roots = PRIVATE.get_or_init(|| {
        let mut paths = vec![
            crate::config::data_dir(),
            crate::config::database_path(),
            crate::config::env_file_path(),
        ];
        for key in ["CODEX_HOME", "CLAUDE_CONFIG_DIR"] {
            if let Some(p) = std::env::var_os(key).filter(|s| !s.is_empty()) {
                paths.push(PathBuf::from(p));
            }
        }
        paths
            .iter()
            .filter(|p| p.is_absolute())
            .map(|p| normalize(p))
            .collect()
    });
    let path = normalize(path);
    roots
        .iter()
        .any(|p| path == *p || path.strip_prefix(p).is_some_and(|s| s.starts_with('\\')))
}

// 启动时绑定额外 APK 目录。后续仅认可同一目录，且不授予列目录、预览其他格式或写入权限。
pub(super) fn apk_roots() -> &'static [Root] {
    static ROOTS: std::sync::OnceLock<Vec<Root>> = std::sync::OnceLock::new();
    ROOTS.get_or_init(|| {
        let Some(value) = std::env::var_os("JMUX_APK_ROOTS") else {
            return vec![];
        };
        std::env::split_paths(&value)
            .filter_map(|raw| {
                let path = local(raw.to_str()?)?;
                if path.parent().is_none() || protected(&path) {
                    return None;
                }
                let id = open(&path, "")?.id;
                Some(Root { path, id })
            })
            .collect()
    })
}

pub(crate) fn transfer_path(
    cwd: &str,
    input: &str,
) -> Result<(PathBuf, Option<Directory>), AppError> {
    if let Ok(full) = within(cwd, input) {
        return Ok((full, None));
    }
    let full = local(input).ok_or_else(unavailable)?;
    if protected(&full)
        || !full
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("apk"))
    {
        return Err(unavailable());
    }
    let root = apk_roots()
        .iter()
        .filter(|r| full.starts_with(&r.path))
        .max_by_key(|r| r.path.components().count())
        .ok_or_else(unavailable)?;
    let pin = recheck(&root.path, "", &root.id).ok_or_else(unavailable)?;
    Ok((full, Some(pin)))
}

pub(crate) fn same_asset(file: &File, path: &Path) -> bool {
    let Some(name) = path.to_str() else {
        return false;
    };
    identify(
        file,
        Path::new(&name.replace('/', "\\")),
        &mut Sha256::new(),
        false,
    )
    .is_some()
}

pub fn within(cwd: &str, input: &str) -> Result<PathBuf, AppError> {
    let base = local(cwd).ok_or_else(unavailable)?;
    let path = Path::new(input);
    if protected(path)
        || input.len() > 4096
        || !path.starts_with(&base)
        || input.split(['/', '\\']).any(|n| matches!(n, "." | ".."))
    {
        return Err(unavailable());
    }
    Ok(path.to_owned())
}

// 整个递归期间保留所有祖先句柄。读目录时不会跟随联接或重解析点。
pub fn browse_directory(root: &str, relative: &str) -> Result<Directory, AppError> {
    let root = local(root).ok_or_else(unavailable)?;
    let path = root.join(relative);
    let valid = path
        .to_str()
        .and_then(local)
        .filter(|p| p.starts_with(&root))
        .ok_or_else(unavailable)?;
    if protected(&valid) {
        return Err(unavailable());
    }
    open_checked(&root, valid, None).ok_or_else(unavailable)
}

pub fn workspace_entries(dir: &Directory) -> std::io::Result<fs::ReadDir> {
    fs::read_dir(&dir.path)
}

pub fn workspace_child(dir: &Directory, name: &str) -> Result<Directory, AppError> {
    if !valid(name) {
        return Err(unavailable());
    }
    let path = dir.path.join(name);
    let mut id = Sha256::new();
    id.update(&dir.id);
    let handle = pin(&path, &mut id).ok_or_else(unavailable)?;
    Ok(Directory {
        path,
        id: format!("{:x}", id.finalize()),
        _pins: vec![handle],
    })
}

fn leaf(path: &Path, shared: bool) -> Option<File> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(if shared {
            FILE_SHARE_READ | FILE_SHARE_WRITE
        } else {
            FILE_SHARE_READ
        })
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?;
    identify(&file, path, &mut Sha256::new(), false)?;
    Some(file)
}

pub fn visible_entry(entry: &fs::DirEntry, name: &str, dir: bool) -> bool {
    use std::os::windows::fs::MetadataExt;
    !protected(&entry.path())
        && (valid(name) || (!dir && name == ".env"))
        && entry
            .metadata()
            .is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
        && (dir || leaf(&entry.path(), false).is_some())
}

pub fn read_file(path: &Path, private: Option<&str>) -> Option<File> {
    let input = path.to_str()?.replace('/', "\\");
    let bytes = input.as_bytes();
    if bytes.len() > 4096
        || bytes.len() < 4
        || !bytes[0].is_ascii_alphabetic()
        || &bytes[1..3] != b":\\"
    {
        return None;
    }
    let path = Path::new(&input);
    if private.is_none() && protected(path) {
        return None;
    }
    let parent = path.parent()?;
    let name = path.file_name()?.to_str()?;
    if !valid(name) && !(name == ".env" && private.is_none()) {
        return None;
    }
    if input[3..]
        .split('\\')
        .any(|n| n.is_empty() || n == "." || n == "..")
    {
        return None;
    }
    let mut exceptions = 0;
    for part in parent.iter().skip(2) {
        let n = part.to_str()?;
        if !valid(n) {
            if private != Some(n) || exceptions > 0 {
                return None;
            }
            exceptions += 1;
        }
    }
    let _pin = open_checked(parent, parent.to_owned(), None)?;
    leaf(path, private == Some(".codex"))
}

pub async fn listing(cwd: &str, path: &str, body: &Value) -> Result<Value, AppError> {
    let full = within(cwd, path)?;
    let relative = full
        .strip_prefix(cwd)
        .ok()
        .and_then(Path::to_str)
        .ok_or_else(unavailable)?
        .replace('\\', "/");
    if let Some(q) = body["query"].as_str().filter(|s| !s.is_empty()) {
        crate::transcript::search_under(cwd, &relative, q).await
    } else {
        crate::transcript::list_workspace_files(
            Some(cwd),
            Some(cwd),
            Some(&relative),
            body["page"].as_i64(),
        )
    }
}

#[cfg(test)]
#[tokio::test]
async fn preview_contract() {
    use crate::workspace::{file_response, PREVIEW_LIMIT};
    use axum::body::to_bytes;
    let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let root = base.join("工作区 甲");
    let a = root.join("测试 甲");
    let b = root.join("测试 乙");
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    let cwd = root.to_str().unwrap();
    assert!(protected(&crate::config::data_dir().join("private.db")));
    assert!(protected(&crate::config::env_file_path()));
    let preview = |p: &Path| file_response(cwd, p.to_str().unwrap(), false);
    let name = "同名 文档.txt";
    let path = a.join(name);
    fs::write(&path, "甲").unwrap();
    fs::write(b.join(name), "乙").unwrap();
    let result = listing(cwd, cwd, &json!({"query":"同名"})).await.unwrap();
    assert_eq!(
        result["entries"][0]["path"],
        format!("测试 甲/{name}").min(format!("测试 乙/{name}"))
    );
    assert_eq!(result["entries"].as_array().unwrap().len(), 2);
    let bytes = |r: axum::response::Response| async move {
        to_bytes(r.into_body(), 6 << 20).await.unwrap()
    };
    assert!(preview(&base.join(name)).is_err());
    assert!(preview(&a.join("..").join("测试 乙").join(name)).is_err());
    fs::hard_link(&path, root.join("link")).unwrap();
    assert!(preview(&path).is_err());
    assert_eq!(
        listing(cwd, cwd, &json!({"query":"同名"})).await.unwrap()["entries"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    fs::remove_file(root.join("link")).unwrap();
    let protected = root.join(".SSH");
    fs::create_dir(&protected).unwrap();
    fs::write(protected.join("key"), "private").unwrap();
    assert!(preview(&protected.join("key")).is_err());
    let original = open(&root, a.to_str().unwrap()).unwrap();
    let saved = original.id.clone();
    assert!(fs::rename(&a, root.join("old")).is_err());
    drop(original);
    fs::rename(&a, root.join("old")).unwrap();
    fs::create_dir(&a).unwrap();
    assert!(recheck(&root, a.to_str().unwrap(), &saved).is_none());
    fs::write(&path, vec![b'x'; PREVIEW_LIMIT as usize]).unwrap();
    let response = preview(&path).unwrap();
    assert_eq!(response.headers()["cache-control"], "no-store");
    let value: Value = serde_json::from_slice(&bytes(response).await).unwrap();
    assert_eq!(
        value["content"].as_str().unwrap().len(),
        PREVIEW_LIMIT as usize
    );
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(PREVIEW_LIMIT + 1)
        .unwrap();
    let value: Value = serde_json::from_slice(&bytes(preview(&path).unwrap()).await).unwrap();
    assert_eq!(value["previewUnavailable"], true);
    fs::write(&path, "%PDF-1.7").unwrap();
    assert_eq!(
        preview(&path).unwrap().headers()["content-type"],
        "application/pdf"
    );
    fs::remove_dir_all(base).unwrap();
}

/// 数据目录可使用 .jmux 名称。只接受实例数据根及其上传子目录。
pub fn upload_directory(path: &Path, create: bool) -> Option<Directory> {
    let base = crate::config::data_dir();
    let root = base.join("uploads");
    if path != base
        && path != root
        && !(path.parent() == Some(&root)
            && path.file_name()?.to_str()?.len() == 64
            && path
                .file_name()?
                .to_str()?
                .bytes()
                .all(|b| b.is_ascii_hexdigit()))
    {
        return None;
    }
    let parent = path.parent()?;
    let _pins = open_checked(parent, parent.to_owned(), None)?;
    crate::windows_data::verify_private_path(path, create).ok()?;
    let dir = open_checked(path, path.to_owned(), None)?;
    crate::windows_data::verify_private_path(path, false).ok()?;
    Some(dir)
}
