use crate::{
    config,
    errors::AppError,
    transcript::{ValidatedUploadImage, UPLOAD_TTL_MS},
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};
static LOCK: Mutex<()> = Mutex::new(());
const BUDGET: u64 = 256 * 1024 * 1024;
fn unavailable() -> AppError {
    AppError::new(503, "UPLOAD_FAILED", "Image storage unavailable or full.")
}
pub fn bucket(thread: &str) -> PathBuf {
    config::data_dir()
        .join("uploads")
        .join(format!("{:x}", Sha256::digest(thread.as_bytes())))
}
#[cfg(unix)]
fn secure(path: &Path) -> Result<(), AppError> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|_| unavailable())?;
    let m = fs::symlink_metadata(path).map_err(|_| unavailable())?;
    // SAFETY: geteuid has no arguments or preconditions.
    if !m.is_dir() || m.mode() & 0o077 != 0 || m.uid() != unsafe { libc::geteuid() } {
        return Err(unavailable());
    }
    Ok(())
}
#[cfg(not(any(unix, windows)))]
fn secure(_: &Path) -> Result<(), AppError> {
    Err(unavailable())
}
#[cfg(windows)]
pub mod windows;
#[cfg(windows)]
fn secure(path: &Path) -> Result<crate::workspace::windows::Directory, AppError> {
    crate::workspace::windows::upload_directory(path, true).ok_or_else(unavailable)
}
fn prune(root: &Path, now: i64) -> Result<u64, AppError> {
    let mut used = 0u64;
    for dir in fs::read_dir(root).map_err(|_| unavailable())? {
        let dir = dir.map_err(|_| unavailable())?;
        let name = dir.file_name();
        let name = name.to_string_lossy();
        if name.len() != 64
            || !name.chars().all(|c| c.is_ascii_hexdigit())
            || !dir.file_type().is_ok_and(|t| t.is_dir())
        {
            continue;
        }
        #[cfg(windows)]
        let pin = crate::workspace::windows::upload_directory(&dir.path(), false)
            .ok_or_else(unavailable)?;
        for file in fs::read_dir(dir.path()).map_err(|_| unavailable())? {
            let file = file.map_err(|_| unavailable())?;
            let path = file.path();
            if !file.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            #[cfg(windows)]
            if crate::windows_data::verify_private_path(&path, false).is_err() {
                return Err(unavailable());
            }
            let meta = file.metadata().map_err(|_| unavailable())?;
            let created = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64);
            let ours = path
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| uuid::Uuid::parse_str(s).is_ok());
            if ours
                && created.is_some_and(|t| now.saturating_sub(t) >= UPLOAD_TTL_MS)
                && fs::remove_file(path).is_ok()
            {
                continue;
            }
            used = used.saturating_add(meta.len());
        }
        #[cfg(windows)]
        drop(pin);
        let _ = fs::remove_dir(dir.path());
    }
    Ok(used)
}
pub fn cleanup() {
    let _guard = LOCK.lock().unwrap();
    let path = config::data_dir().join("uploads");
    #[cfg(windows)]
    let Some(_pin) = crate::workspace::windows::upload_directory(&path, false) else {
        return;
    };
    if path.exists() && secure(&path).is_ok() {
        let _ = prune(&path, crate::util::now_ms());
    }
}
#[derive(Default)]
pub struct Staged(
    pub Vec<PathBuf>,
    #[cfg(windows)] Option<crate::workspace::windows::Directory>,
    #[cfg(windows)] Vec<fs::File>,
);
impl Staged {
    pub fn create(path: &Path, images: &[ValidatedUploadImage]) -> Result<Self, AppError> {
        if images.is_empty() {
            return Ok(Self::default());
        }
        let _guard = LOCK.lock().unwrap();
        let root = path.parent().ok_or_else(unavailable)?;
        #[cfg(windows)]
        let _pin = secure(root)?;
        #[cfg(not(windows))]
        secure(root)?;
        let used = prune(root, crate::util::now_ms())?;
        if used.saturating_add(images.iter().map(|i| i.bytes.len() as u64).sum::<u64>()) > BUDGET {
            return Err(unavailable());
        }
        let mut files = Self::default();
        #[cfg(windows)]
        {
            files.1 = Some(secure(path)?);
        }
        #[cfg(not(windows))]
        secure(path)?;
        for image in images {
            let p = path.join(format!("{}.{}", uuid::Uuid::new_v4(), image.extension));
            let mut options = fs::OpenOptions::new();
            options.create_new(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ);
            }
            let mut f = options.open(&p).map_err(|_| unavailable())?;
            files.0.push(p.clone());
            f.write_all(&image.bytes).map_err(|_| unavailable())?;
            #[cfg(windows)]
            crate::windows_data::verify_private_path(&p, false).map_err(|_| unavailable())?;
            #[cfg(windows)]
            files.2.push(f);
        }
        Ok(files)
    }
    pub fn add_files(
        &mut self,
        path: &Path,
        items: &[(String, Vec<u8>)],
    ) -> Result<Vec<(String, PathBuf)>, AppError> {
        if items.is_empty() {
            return Ok(vec![]);
        }
        let _guard = LOCK.lock().unwrap();
        let root = path.parent().ok_or_else(unavailable)?;
        #[cfg(windows)]
        let _pin = secure(root)?;
        #[cfg(not(windows))]
        secure(root)?;
        let used = prune(root, crate::util::now_ms())?;
        if used.saturating_add(items.iter().map(|(_, b)| b.len() as u64).sum::<u64>()) > BUDGET {
            return Err(unavailable());
        }
        #[cfg(windows)]
        {
            self.1 = Some(secure(path)?);
        }
        #[cfg(not(windows))]
        secure(path)?;
        let mut result = Vec::new();
        for (name, bytes) in items {
            let extension = Path::new(name)
                .extension()
                .and_then(|e| e.to_str())
                .filter(|e| e.len() <= 12 && e.chars().all(|c| c.is_ascii_alphanumeric()))
                .unwrap_or("bin");
            let p = path.join(format!("{}.{}", uuid::Uuid::new_v4(), extension));
            let mut options = fs::OpenOptions::new();
            options.create_new(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ);
            }
            let mut f = options.open(&p).map_err(|_| unavailable())?;
            self.0.push(p.clone());
            f.write_all(bytes).map_err(|_| unavailable())?;
            #[cfg(windows)]
            crate::windows_data::verify_private_path(&p, false).map_err(|_| unavailable())?;
            #[cfg(windows)]
            self.2.push(f);
            result.push((name.clone(), p));
        }
        Ok(result)
    }
    pub fn dispatched(&mut self) {
        #[cfg(windows)]
        self.2.clear();
        self.0.clear();
    }
}
impl Drop for Staged {
    fn drop(&mut self) {
        #[cfg(windows)]
        self.2.clear();
        for p in &self.0 {
            let _ = fs::remove_file(p);
        }
    }
}
pub fn decodable(bytes: &[u8]) -> bool {
    let Ok(reader) = image::io::Reader::new(std::io::Cursor::new(bytes)).with_guessed_format()
    else {
        return false;
    };
    let Ok((w, h)) = reader.into_dimensions() else {
        return false;
    };
    if w == 0 || h == 0 || w > 8192 || h > 8192 || u64::from(w) * u64::from(h) > 16_000_000 {
        return false;
    }
    let Ok(mut reader) = image::io::Reader::new(std::io::Cursor::new(bytes)).with_guessed_format()
    else {
        return false;
    };
    let mut limits = image::io::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().is_ok()
}
#[cfg(all(test, unix))]
#[test]
fn staging_lifecycle() {
    use std::os::unix::fs::MetadataExt;
    assert!(!decodable(b"\x89PNG\r\n\x1a\ninvalid"));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(3, 4)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    assert!(decodable(out.get_ref()));
    let images = [ValidatedUploadImage {
        bytes: out.into_inner(),
        extension: "png",
    }];
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let dir = root.join("1".repeat(64));
    let mut files = Staged::create(&dir, &images).unwrap();
    let ordinary = files
        .add_files(&dir, &[("notes.txt".into(), b"hello".to_vec())])
        .unwrap();
    assert_eq!(fs::read(&ordinary[0].1).unwrap(), b"hello");
    assert_eq!(fs::metadata(&ordinary[0].1).unwrap().mode() & 0o777, 0o600);
    let staged_document = ordinary[0].1.clone();
    let first = files.0[0].clone();
    assert_eq!(fs::metadata(&first).unwrap().mode() & 0o777, 0o600);
    assert_eq!(fs::metadata(&dir).unwrap().mode() & 0o777, 0o700);
    drop(files);
    assert!(!first.exists());
    assert!(!staged_document.exists());
    let mut files = Staged::create(&dir, &images).unwrap();
    let path = files.0[0].clone();
    files.dispatched();
    drop(files);
    assert_eq!(fs::read(&path).unwrap(), images[0].bytes);
    prune(&root, crate::util::now_ms() + UPLOAD_TTL_MS + 1000).unwrap();
    assert!(!path.exists());
    fs::remove_dir(root).unwrap();
}
