//! Pin each component before traversing it. Never validate a path then reopen it by name.
#[cfg(all(test, any(windows, target_os = "linux")))]
mod download_tests;
#[cfg(windows)]
pub mod windows;
use crate::errors::AppError;
#[cfg(not(windows))]
use std::path::Component;
use std::{fs::File, io, path::Path};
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
#[cfg(not(any(target_os = "linux", windows)))]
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
#[cfg(not(any(target_os = "linux", windows)))]
pub fn open_child(_: &File, _: &str) -> Result<File, AppError> {
    Err(unavailable())
}

const PREVIEW_LIMIT: u64 = 5 * 1024 * 1024;

#[cfg(unix)]
fn read_chunk(file: &File, pos: u64, size: usize) -> io::Result<Vec<u8>> {
    let mut buf = vec![0; size];
    std::os::unix::fs::FileExt::read_exact_at(file, &mut buf, pos)?;
    Ok(buf)
}
#[cfg(windows)]
fn read_chunk(file: &File, pos: u64, size: usize) -> io::Result<Vec<u8>> {
    use std::os::windows::fs::FileExt;
    // seek_read 给每次 ReadFile 指定绝对偏移，短读后继续使用显式偏移。
    let mut buf = vec![0; size];
    let mut n = 0;
    while n < size {
        match file.seek_read(&mut buf[n..], pos + n as u64) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(count) => n += count,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(buf)
}
#[cfg(not(any(unix, windows)))]
fn read_chunk(_: &File, _: u64, _: usize) -> io::Result<Vec<u8>> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(not(windows))]
fn regular_file(root: &str, relative: &str) -> Result<(File, u64), AppError> {
    let path = Path::new(relative);
    if !Path::new(root).is_absolute()
        || relative.is_empty()
        || relative.len() > 4096
        || !path.components().all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(unavailable());
    }
    let full = Path::new(root).join(path);
    // Only the final regular file may be .env, never a parent directory.
    let env = full.ends_with(".env");
    if env
        && full
            .parent()
            .is_none_or(|p| p.components().any(|c| c.as_os_str() == ".env"))
    {
        return Err(unavailable());
    }
    let f = pinned(&full, false, env.then_some(".env"))?;
    let meta = f.metadata().map_err(|_| unavailable())?;
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::nlink(&meta) != 1 {
        return Err(unavailable());
    }
    if !meta.is_file() {
        return Err(unavailable());
    }
    Ok((f, meta.len()))
}

fn preview(f: File, len: u64) -> Result<Vec<u8>, AppError> {
    use std::io::Read;
    if len > PREVIEW_LIMIT {
        return Err(unavailable());
    }
    let mut bytes = Vec::new();
    f.take(PREVIEW_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| unavailable())?;
    if bytes.len() as u64 > PREVIEW_LIMIT {
        return Err(unavailable());
    }
    Ok(bytes)
}

// Release artifacts may be built outside the current repository. Only APKs
// under explicitly configured directories are eligible for this exception.
#[cfg(not(windows))]
fn artifact_allowed(path: &Path, roots: &std::ffi::OsStr) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("apk"))
        && std::env::split_paths(roots)
            .any(|root| root.is_absolute() && root.parent().is_some() && path.starts_with(root))
}

pub fn file_response(
    cwd: &str,
    relative: &str,
    download: bool,
) -> Result<axum::response::Response, AppError> {
    use axum::response::IntoResponse;
    #[cfg(not(windows))]
    let full = Path::new("/").join(relative);
    #[cfg(windows)]
    let (full, _artifact_root) = windows::transfer_path(cwd, relative)?;
    let in_workspace = Path::new(cwd).is_absolute() && full.starts_with(cwd);
    #[cfg(not(windows))]
    let can_download = in_workspace
        || std::env::var_os("JMUX_APK_ROOTS").is_some_and(|roots| artifact_allowed(&full, &roots));
    #[cfg(windows)]
    let can_download = in_workspace || _artifact_root.is_some();
    if (download && !can_download) || (full.ends_with(".env") && !in_workspace) {
        return Err(unavailable());
    }
    #[cfg(not(windows))]
    let (f, len) = regular_file("/", relative)?;
    #[cfg(windows)]
    let (f, len) = {
        let f = windows::read_file(&full, None).ok_or_else(unavailable)?;
        let len = f.metadata().map_err(|_| unavailable())?.len();
        (f, len)
    };
    let mut response = if download {
        let name = full
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(unavailable)?
            .to_owned();
        let asset = Asset {
            file: Arc::new(f),
            #[cfg(windows)]
            original: full,
            name,
            len,
        };
        let mut response = asset.send(None)?;
        response.extensions_mut().insert(asset);
        response
    } else if len > PREVIEW_LIMIT
        || full
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("apk"))
    {
        axum::Json(serde_json::json!({"previewUnavailable":true})).into_response()
    } else {
        let bytes = preview(f, len)?;
        let mime = match image::guess_format(&bytes) {
            Ok(image::ImageFormat::Png) => Some("image/png"),
            Ok(image::ImageFormat::Jpeg) => Some("image/jpeg"),
            Ok(image::ImageFormat::Gif) => Some("image/gif"),
            Ok(image::ImageFormat::WebP) => Some("image/webp"),
            _ => None,
        };
        if bytes.starts_with(b"%PDF-") {
            (
                [
                    ("Content-Type", "application/pdf"),
                    ("Content-Disposition", "attachment"),
                ],
                bytes,
            )
                .into_response()
        } else if let Some(mime) = mime {
            ([("Content-Type", mime)], bytes).into_response()
        } else {
            match String::from_utf8(bytes) {
                Ok(content) if !content.contains('\0') => {
                    axum::Json(serde_json::json!({"path":full,"content":content})).into_response()
                }
                _ => axum::Json(serde_json::json!({"previewUnavailable":true})).into_response(),
            }
        }
    };
    if !download && can_download {
        response
            .headers_mut()
            .insert("x-jmux-download-size", len.into());
    }
    response.headers_mut().insert(
        "cache-control",
        axum::http::HeaderValue::from_static("no-store"),
    );
    Ok(response)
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
    let root = base.to_str().unwrap();
    assert!(regular_file(root, "old/fixture").is_ok());
    assert!(regular_file(root, "../outside/foreign").is_err());
    assert!(regular_file(root, "safe/foreign").is_err());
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

#[cfg(all(test, target_os = "linux"))]
#[tokio::test]
async fn workspace_preview_download_limits_and_private_files() {
    use std::{fs, os::unix::fs::symlink};
    let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&base).unwrap();
    let cwd = base.to_str().unwrap();
    let get = |name: &str, download| {
        file_response(
            cwd,
            &format!("{}/{name}", cwd.trim_start_matches('/')),
            download,
        )
    };
    fs::write(base.join(".env"), "STAGE=test").unwrap();
    let response = get(".env", false).unwrap();
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert!(file_response(
        "/other",
        &format!("{}/.env", cwd.trim_start_matches('/')),
        false
    )
    .is_err());
    fs::create_dir(base.join(".ssh")).unwrap();
    fs::write(base.join(".ssh/.env"), "hidden").unwrap();
    assert!(get(".ssh/.env", false).is_err());
    symlink(base.join(".env"), base.join("link")).unwrap();
    assert!(get("link", true).is_err());
    fs::hard_link(base.join(".env"), base.join("alias")).unwrap();
    assert!(get("alias", true).is_err());
    let mut bytes = vec![b'x'; PREVIEW_LIMIT as usize];
    fs::write(base.join("report"), &bytes).unwrap();
    assert!(get("report", false).is_ok());
    bytes.push(0);
    fs::write(base.join("report"), &bytes).unwrap();
    let meta = get("report", false).unwrap();
    assert_eq!(
        meta.headers()["x-jmux-download-size"],
        bytes.len().to_string()
    );
    assert_eq!(
        axum::body::to_bytes(meta.into_body(), 128).await.unwrap(),
        r#"{"previewUnavailable":true}"#
    );
    assert!(artifact_allowed(&base.join("out.apk"), base.as_os_str()));
    assert!(!artifact_allowed(&base.join(".env"), base.as_os_str()));
    assert!(!artifact_allowed(
        &base.join("out.apk"),
        Path::new("/").as_os_str()
    ));
    assert!(!artifact_allowed(
        &base.join("out.apk"),
        base.join("sub").as_os_str()
    ));
    assert!(file_response(
        "/other",
        &format!("{}/report", cwd.trim_start_matches('/')),
        true
    )
    .is_err());
    let response = get("report", true).unwrap();
    assert_eq!(
        response.headers()["content-disposition"],
        "attachment; filename=\"report\"; filename*=UTF-8''report"
    );
    assert_eq!(
        axum::body::to_bytes(response.into_body(), bytes.len())
            .await
            .unwrap(),
        bytes
    );
    fs::remove_dir_all(base).unwrap();
}

use crate::{auth::Session, state::AppState};
use axum::{
    body::Body,
    extract::{Path as RoutePath, State},
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone)]
struct Asset {
    file: Arc<File>,
    #[cfg(windows)]
    original: std::path::PathBuf,
    name: String,
    len: u64,
}
struct Ticket {
    asset: Asset,
    owner: i64,
    device: Option<String>,
    version: i64,
    expires: Instant,
}
#[derive(Default)]
pub struct Downloads(Arc<Mutex<HashMap<uuid::Uuid, Ticket>>>);

fn encoded(name: &str) -> String {
    let mut out = String::new();
    for byte in name.bytes() {
        use std::fmt::Write;
        if byte.is_ascii_alphanumeric() || b".-_".contains(&byte) {
            out.push(byte as char);
        } else {
            write!(out, "%{byte:02X}").unwrap();
        }
    }
    out
}
impl Downloads {
    #[cfg(windows)]
    pub fn invalidate(&self, device: Option<&str>) {
        self.0
            .lock()
            .unwrap()
            .retain(|_, t| device.is_some() && t.device.as_deref() != device);
    }
    pub fn prepare(
        &self,
        session: &Session,
        body: &serde_json::Value,
        mut response: Response,
    ) -> Response {
        if body["ticket"] != true {
            return response;
        }
        let Some(asset) = response.extensions_mut().remove::<Asset>() else {
            return response;
        };
        let mut tickets = self.0.lock().unwrap();
        let now = Instant::now();
        tickets.retain(|_, item| item.expires > now);
        if tickets.len() >= 128 {
            return axum::http::StatusCode::TOO_MANY_REQUESTS.into_response();
        }
        let id = uuid::Uuid::new_v4();
        let url = format!("/api/jmux/downloads/{id}/{}", encoded(&asset.name));
        let len = asset.len;
        tickets.insert(
            id,
            Ticket {
                asset,
                owner: session.user.id,
                device: session.credential_id.clone(),
                version: session.version,
                expires: now + Duration::from_secs(300),
            },
        );
        let weak = Arc::downgrade(&self.0);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(300)).await;
            if let Some(map) = weak.upgrade() {
                map.lock().unwrap().remove(&id);
            }
        });
        axum::Json(serde_json::json!({"url":url,"size":len})).into_response()
    }
}

pub async fn download(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    RoutePath((id, name)): RoutePath<(String, String)>,
) -> Response {
    let Ok(id) = uuid::Uuid::parse_str(&id) else {
        return unavailable().into_response();
    };
    let session = match crate::auth::require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let mut tickets = state.downloads.0.lock().unwrap();
    tickets.retain(|_, item| item.expires > Instant::now());
    let Some(t) = tickets.get(&id).filter(|t| {
        t.owner == session.user.id
            && t.device == session.credential_id
            && t.version == session.version
            && t.asset.name == name
    }) else {
        return unavailable().into_response();
    };
    let asset = t.asset.clone();
    drop(tickets);
    // 重复字段也属于多段请求，非法字节不能降级为全量下载。
    let mut ranges = headers.get_all("range").iter();
    let range = ranges.next().map(|r| {
        if ranges.next().is_some() {
            ""
        } else {
            r.to_str().unwrap_or("")
        }
    });
    asset.send(range).unwrap_or_else(|e| e.into_response())
}

fn byte_range(value: &str, len: u64) -> Option<(u64, u64)> {
    let (left, right) = value.strip_prefix("bytes=")?.split_once('-')?;
    if !left
        .bytes()
        .chain(right.bytes())
        .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let (start, end) = if left.is_empty() {
        (len.saturating_sub(right.parse().ok()?), len)
    } else {
        (
            left.parse().ok()?,
            if right.is_empty() {
                len
            } else {
                right.parse::<u64>().ok()?.saturating_add(1).min(len)
            },
        )
    };
    (start < end).then_some((start, end))
}
impl Asset {
    fn send(&self, range: Option<&str>) -> Result<Response, AppError> {
        #[cfg(windows)]
        if !windows::same_asset(&self.file, &self.original) {
            return Err(unavailable());
        }
        let len = self.len;
        let mut builder = Response::builder()
            .header("Accept-Ranges", "bytes")
            .header("Cache-Control", "private, no-store")
            .header("X-Accel-Buffering", "no");
        let (start, end) = if let Some(value) = range {
            let Some((start, end)) = byte_range(value, len) else {
                return Ok(builder
                    .status(416)
                    .header("Content-Range", format!("bytes */{len}"))
                    .body(Body::empty())
                    .unwrap());
            };
            builder = builder
                .status(206)
                .header("Content-Range", format!("bytes {start}-{}/{len}", end - 1));
            (start, end)
        } else {
            (0, len)
        };
        let ascii: String = self
            .name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || "._-".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let disposition = format!(
            "attachment; filename=\"{ascii}\"; filename*=UTF-8''{}",
            encoded(&self.name)
        );
        // A system downloader may probe, retry or request concurrent segments.
        // Positional reads never share a seek cursor between these requests.
        let stream = futures_util::stream::try_unfold(
            (self.file.clone(), start),
            move |(file, pos)| async move {
                if pos == end {
                    return Ok::<_, io::Error>(None);
                }
                tokio::task::spawn_blocking(move || {
                    let buf = read_chunk(&file, pos, (end - pos).min(256 * 1024) as usize)?;
                    let next = pos + buf.len() as u64;
                    Ok(Some((buf, (file, next))))
                })
                .await?
            },
        );
        builder
            .header("Content-Type", "application/octet-stream")
            .header("Content-Disposition", disposition)
            .header("Content-Length", end - start)
            .body(Body::from_stream(stream))
            .map_err(|_| unavailable())
    }
}

#[cfg(all(test, windows))]
#[test]
fn tray_download_revocation() {
    let downloads = Downloads::default();
    let file = Arc::new(File::open(std::env::current_exe().unwrap()).unwrap());
    for device in ["one", "two"] {
        downloads.0.lock().unwrap().insert(
            uuid::Uuid::new_v4(),
            Ticket {
                asset: Asset {
                    file: file.clone(),
                    original: std::env::current_exe().unwrap(),
                    name: "sample.txt".into(),
                    len: 0,
                },
                owner: 1,
                device: Some(device.into()),
                version: 0,
                expires: Instant::now() + Duration::from_secs(300),
            },
        );
    }
    downloads.invalidate(Some("one"));
    assert_eq!(downloads.0.lock().unwrap().len(), 1);
    assert!(downloads
        .0
        .lock()
        .unwrap()
        .values()
        .all(|v| v.device.as_deref() == Some("two")));
    downloads.invalidate(None);
    assert!(downloads.0.lock().unwrap().is_empty());
}
