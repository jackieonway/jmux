//! Pin each component before traversing it. Never validate a path then reopen it by name.
use crate::errors::AppError;
use std::{
    fs::File,
    io,
    path::{Component, Path},
};
fn unavailable() -> AppError {
    AppError::new(404, "DIRECTORY_UNAVAILABLE", "Workspace entry unavailable.")
}
pub fn allowed(s: &str) -> bool {
    !matches!(
        s,
        "" | "." | ".." | ".ssh" | ".codex" | ".claude" | ".jmux" | ".gnupg" | ".env" | ".aws"
    ) && !s.chars().any(char::is_control)
}
pub fn open(path: &Path, directory: bool) -> Result<File, AppError> {
    pinned(path, directory, None)
}
#[cfg(target_os = "linux")]
pub fn pinned(path: &Path, directory: bool, private: Option<&str>) -> Result<File, AppError> {
    use std::os::fd::{AsRawFd, FromRawFd};
    if !path.is_absolute() {
        return Err(unavailable());
    }
    let mut cursor = File::open("/").map_err(|_| unavailable())?;
    let mut parts = path.components().skip(1).peekable();
    while let Some(part) = parts.next() {
        let Component::Normal(name) = part else {
            return Err(unavailable());
        };
        let name = name
            .to_str()
            .filter(|s| allowed(s) || Some(*s) == private)
            .ok_or_else(unavailable)?;
        let c = std::ffi::CString::new(name).map_err(|_| unavailable())?;
        let mut flags = libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_RDONLY;
        if directory || parts.peek().is_some() {
            flags |= libc::O_DIRECTORY;
        }
        // SAFETY: live directory fd, NUL-terminated single component, no creation mode.
        let fd = unsafe { libc::openat(cursor.as_raw_fd(), c.as_ptr(), flags) };
        if fd < 0 {
            return Err(unavailable());
        }
        // SAFETY: openat returned a unique, owned fd.
        cursor = unsafe { File::from_raw_fd(fd) };
    }
    Ok(cursor)
}
#[cfg(not(target_os = "linux"))]
pub fn pinned(_: &Path, _: bool, _: Option<&str>) -> Result<File, AppError> {
    Err(unavailable())
}
#[cfg(target_os = "linux")]
pub fn entries(file: &File) -> io::Result<std::fs::ReadDir> {
    use std::os::fd::AsRawFd;
    std::fs::read_dir(format!("/proc/self/fd/{}", file.as_raw_fd()))
}
#[cfg(not(target_os = "linux"))]
pub fn entries(_: &File) -> io::Result<std::fs::ReadDir> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Open a direct child directory from an already-pinned directory fd.
/// Unlike `pinned`, this never reopens any parent path by name.
#[cfg(target_os = "linux")]
pub fn open_child(parent: &File, name: &str) -> Result<File, AppError> {
    use std::os::fd::{AsRawFd, FromRawFd};
    if !allowed(name) {
        return Err(unavailable());
    }
    let c = std::ffi::CString::new(name).map_err(|_| unavailable())?;
    let flags =
        libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_RDONLY | libc::O_DIRECTORY;
    // SAFETY: live directory fd, NUL-terminated single component, O_DIRECTORY.
    let fd = unsafe { libc::openat(parent.as_raw_fd(), c.as_ptr(), flags) };
    if fd < 0 {
        return Err(unavailable());
    }
    // SAFETY: openat returned a unique, owned fd.
    Ok(unsafe { File::from_raw_fd(fd) })
}
pub fn read_text(root: &str, expected: &str, relative: &str) -> Result<String, AppError> {
    use std::io::Read;
    if root != expected
        || !Path::new(root).is_absolute()
        || relative.is_empty()
        || relative.len() > 4096
    {
        return Err(unavailable());
    }
    let path = Path::new(relative);
    if !path
        .components()
        .all(|c| matches!(c, Component::Normal(n) if n.to_str().is_some_and(allowed)))
    {
        return Err(unavailable());
    }
    let f = open(&Path::new(root).join(path), false)?;
    let meta = f.metadata().map_err(|_| unavailable())?;
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::nlink(&meta) != 1 {
        return Err(unavailable());
    }
    if !meta.is_file() || meta.len() > 1_048_576 {
        return Err(unavailable());
    }
    let mut bytes = Vec::new();
    f.take(1_048_577)
        .read_to_end(&mut bytes)
        .map_err(|_| unavailable())?;
    if bytes.len() > 1_048_576 || bytes.contains(&0) {
        return Err(unavailable());
    }
    String::from_utf8(bytes).map_err(|_| unavailable())
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn replace_after_open() {
    use crate::transcript::list_workspace_files;
    use std::{fs, os::unix::fs::symlink};
    let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let safe = base.join("safe");
    let other = base.join("outside");
    fs::create_dir_all(&safe).unwrap();
    fs::create_dir(&other).unwrap();
    fs::write(other.join("foreign"), b"private").unwrap();
    fs::write(safe.join("fixture"), b"ok").unwrap();
    let pinned = open(&safe, true).unwrap();
    fs::rename(&safe, base.join("old")).unwrap();
    symlink(&other, &safe).unwrap();
    assert_eq!(
        entries(&pinned)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .file_name(),
        "fixture"
    );
    assert!(list_workspace_files(base.to_str(), base.to_str(), Some("safe"), None).is_err());
    assert!(list_workspace_files(base.to_str(), other.to_str(), Some(""), None).is_err());
    assert_eq!(
        read_text(
            base.to_str().unwrap(),
            base.to_str().unwrap(),
            "old/fixture"
        )
        .unwrap(),
        "ok"
    );
    assert!(read_text(
        base.to_str().unwrap(),
        base.to_str().unwrap(),
        "../outside/foreign"
    )
    .is_err());
    assert!(read_text(
        base.to_str().unwrap(),
        base.to_str().unwrap(),
        "safe/foreign"
    )
    .is_err());
    assert!(list_workspace_files(base.to_str(), base.to_str(), Some(".."), None).is_err());
    assert_eq!(
        list_workspace_files(base.to_str(), base.to_str(), Some("old"), Some(i64::MAX)).unwrap()
            ["entries"],
        serde_json::json!([])
    );
    fs::remove_dir_all(base).unwrap();
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn recursive_search_rejects_escape_and_symlink() {
    use crate::transcript::search_workspace_files;
    use std::{fs, os::unix::fs::symlink};
    let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let root = base.join("root");
    let outside = base.join("outside");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret.txt"), b"no").unwrap();
    symlink(&outside, root.join("link")).unwrap();
    let base_str = base.to_str().unwrap();
    assert!(search_workspace_files(base_str, "../outside", "secret", 10).is_err());
    let found = search_workspace_files(base_str, "root", "secret", 10).unwrap();
    assert_eq!(found["entries"], serde_json::json!([]));
    fs::remove_dir_all(base).unwrap();
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn recursive_search_finds_nested_entries() {
    use crate::transcript::search_workspace_files;
    use std::fs;
    let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let nested = base.join("alpha/beta");
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join("deep.txt"), b"ok").unwrap();
    fs::write(base.join("other.md"), b"no").unwrap();
    let root = base.to_str().unwrap();
    let found = search_workspace_files(root, "", "deep", 100).unwrap();
    assert_eq!(found["entries"][0]["path"], "alpha/beta/deep.txt");
    assert_eq!(found["entries"][0]["kind"], "file");
    assert_eq!(
        search_workspace_files(root, "", "Dpt", 1).unwrap()["entries"][0]["path"],
        "alpha/beta/deep.txt"
    );
    assert_eq!(
        search_workspace_files(root, "", "bt", 1).unwrap()["entries"][0]["kind"],
        "directory"
    );
    assert!(search_workspace_files(root, "", "..", 10).is_err());
    fs::remove_dir_all(base).unwrap();
}
