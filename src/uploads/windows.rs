//! Claude 暂存票据只在当前进程、账号、设备及专用会话内有效。
use super::*;
use crate::auth::Session;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use uuid::Uuid;

struct Pending {
    user: i64,
    version: i64,
    device: Option<String>,
    terminal: String,
    expires: Instant,
    files: Staged,
    manifest: Value,
}
#[derive(Default)]
pub struct Transfers(Arc<Mutex<HashMap<Uuid, Pending>>>);
impl Transfers {
    pub fn stage(
        &self,
        session: &Session,
        id: &str,
        files: Staged,
        manifest: Value,
    ) -> Result<Value, AppError> {
        if files.0.is_empty() {
            return Err(AppError::bare(400, "Empty upload"));
        }
        let mut all = self.0.lock().unwrap();
        if all.len() >= 64 {
            return Err(unavailable());
        }
        let key = Uuid::new_v4();
        let ttl = Duration::from_secs(60);
        all.insert(
            key,
            Pending {
                user: session.user.id,
                version: session.version,
                device: session.credential_id.clone(),
                terminal: id.to_owned(),
                expires: Instant::now() + ttl,
                files,
                manifest,
            },
        );
        let weak = Arc::downgrade(&self.0);
        tokio::spawn(async move {
            tokio::time::sleep(ttl).await;
            if let Some(table) = weak.upgrade() {
                table.lock().unwrap().remove(&key);
            }
        });
        Ok(json!({"stageId":key.to_string()}))
    }
    pub fn finish(&self, session: &Session, id: &str, body: &Value) -> Result<Value, AppError> {
        let stale = || AppError::new(409, "UPLOAD_STALE", "附件已失效，请重新选择。");
        let key = body["stageId"]
            .as_str()
            .and_then(|s| s.parse::<Uuid>().ok())
            .ok_or_else(stale)?;
        let mut all = self.0.lock().unwrap();
        let pending = all.get(&key).ok_or_else(stale)?;
        if pending.user != session.user.id
            || pending.terminal != id
            || pending.device != session.credential_id
            || pending.version != session.version
        {
            return Err(stale());
        }
        let mut pending = all.remove(&key).ok_or_else(stale)?;
        if body["action"] == "cancel" {
            return Ok(json!({"cancelled":true}));
        }
        if body["action"] != "dispatch" || pending.expires <= Instant::now() {
            return Err(stale());
        }
        for path in &pending.files.0 {
            crate::windows_data::verify_private_path(path, false).map_err(|_| stale())?;
        }
        pending.files.dispatched();
        Ok(pending.manifest)
    }
}

#[cfg(test)]
pub fn fixture() -> Value {
    use base64::Engine;
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(3, 4)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    json!({"operationId":Uuid::new_v4().to_string(),"images":[{"mediaType":"image/png","data":base64::engine::general_purpose::STANDARD.encode(png.into_inner())}],"attachments":[{"name":"中文 文件.txt","data":"YWJj"},{"name":"B.md","data":"ZA=="},{"name":"C.txt","data":"ZQ=="}]})
}

#[test]
fn private_staging() {
    if std::env::var_os("JMUX_TEST_UPLOAD_CHILD").is_none() {
        let path = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let done = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "uploads::windows::private_staging"])
            .env("JMUX_TEST_UPLOAD_CHILD", "1")
            .env("JMUX_DATA_DIR", &path)
            .status()
            .unwrap();
        fs::remove_dir_all(path).unwrap();
        assert!(done.success());
        return;
    }
    let root = config::data_dir();
    crate::windows_data::verify_private_path(&root, true).unwrap();
    let bucket_a = bucket("a");
    let bucket_b = bucket("b");
    let body = fixture();
    let images = crate::transcript::validate_incoming_images(body.get("images")).unwrap();
    let mut first = Staged::create(&bucket_a, &images).unwrap();
    let png = first.0[0].clone();
    assert!(fs::rename(&png, bucket_a.join("replaced")).is_err());
    let data = first
        .add_files(
            &bucket_a,
            &[("甲.txt".to_owned(), vec![1; 10 * 1024 * 1024])],
        )
        .unwrap()[0]
        .1
        .clone();
    assert_eq!(fs::metadata(&data).unwrap().len(), 10 * 1024 * 1024);
    crate::windows_data::verify_private_path(&png, false).unwrap();
    first.dispatched();
    drop(first);
    let mut second = Staged::create(&bucket_b, &images).unwrap();
    let other = second.0[0].clone();
    second.dispatched();
    drop(second);
    let remaining = BUDGET - 2 * fs::metadata(&other).unwrap().len();
    let file = fs::OpenOptions::new().write(true).open(&data).unwrap();
    file.set_len(remaining - 1).unwrap();
    let mut tmp = Staged::default();
    let last = tmp
        .add_files(&bucket_b, &[("last".into(), vec![1])])
        .unwrap()[0]
        .1
        .clone();
    assert!(tmp
        .add_files(&bucket_b, &[("over".into(), vec![2])])
        .is_err());
    drop(tmp);
    assert!(!last.exists());
    file.set_modified(std::time::SystemTime::now() - Duration::from_secs(24 * 3600 + 5))
        .unwrap();
    drop(file);
    cleanup();
    assert!(!data.exists() && png.exists() && other.exists());
    let future = crate::util::now_ms() + UPLOAD_TTL_MS + 1000;
    assert_eq!(prune(&root.join("uploads"), future).unwrap(), 0);
    assert!(!png.exists() && !other.exists());
}
