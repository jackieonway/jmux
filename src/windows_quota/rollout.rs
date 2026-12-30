//! 只在控制端所使用的 CODEX_HOME 下遍历固定的日期目录。绝不按项目路径寻找其他转录。
use super::*;
use crate::{
    codex::quota::{latest_codex_event, read_tail_text, snapshot, MAX_DAYS, MAX_FILES},
    windows_data::owns_file,
    workspace::windows::{quota_file, quota_folder, quota_path, read_file},
};
use std::{
    fs::{self, File, OpenOptions},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::SystemTime,
};
use windows_sys::Win32::Storage::FileSystem::*;

const ENTRY_LIMIT: usize = 8192;
const DIRECTORY_LIMIT: usize = 96;

fn home(client: &CodexTasks) -> Option<PathBuf> {
    let socket = &client.socket_path;
    if socket.file_name()? != "app-server-control.sock"
        || socket.parent()?.file_name()? != "app-server-control"
    {
        return None;
    }
    let path = socket.parent()?.parent()?;
    if path.file_name()? == ".codex" {
        return Some(quota_path(path.parent()?)?.join(".codex"));
    }
    quota_path(path)
}

// 调用者已固定父目录。通过同一句柄查所有者与重解析属性，全程禁止共享删除。
fn pin_directory(path: &Path) -> Option<File> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    (meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0).then_some(file)
}

fn rollout_name(name: &str) -> bool {
    let Some(s) = name
        .strip_prefix("rollout-")
        .and_then(|s| s.strip_suffix(".jsonl"))
    else {
        return false;
    };
    if !s.is_ascii() || s.len() != 56 || s.as_bytes()[19] != b'-' {
        return false;
    }
    chrono::NaiveDateTime::parse_from_str(&s[..19], "%Y-%m-%dT%H-%M-%S").is_ok()
        && uuid::Uuid::parse_str(&s[20..]).is_ok()
}

#[derive(Default)]
struct Scan {
    entries: usize,
    dirs: Vec<File>,
    days: usize,
    candidates: Vec<(SystemTime, PathBuf)>,
}

impl Scan {
    fn collect(&mut self, dir: &Path, depth: usize) {
        if self.entries >= ENTRY_LIMIT || self.dirs.len() >= DIRECTORY_LIMIT {
            return;
        }
        let Some(pin) = pin_directory(dir).filter(owns_file) else {
            return;
        };
        self.dirs.push(pin);
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        if depth == 3 {
            self.days += 1;
        }
        let mut children = Vec::new();
        for entry in entries.take(ENTRY_LIMIT - self.entries) {
            self.entries += 1;
            let Ok(entry) = entry else { continue };
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if depth < 3 {
                let length = if depth == 0 { 4 } else { 2 };
                if name.len() == length && name.bytes().all(|b| b.is_ascii_digit()) {
                    children.push(name);
                }
            } else if rollout_name(&name) {
                let Ok(meta) = entry.metadata() else { continue };
                if meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
                    if let Ok(at) = meta.modified() {
                        self.candidates.push((at, entry.path()));
                    }
                }
            }
        }
        children.sort_unstable();
        for child in children.into_iter().rev() {
            if self.days >= MAX_DAYS
                || self.candidates.len() >= MAX_FILES
                || self.entries >= ENTRY_LIMIT
                || self.dirs.len() >= DIRECTORY_LIMIT
            {
                break;
            }
            self.collect(&dir.join(child), depth + 1);
        }
    }
}

fn local(home: &Path) -> Option<Value> {
    let _parent = quota_folder(home.parent()?)?;
    let root = pin_directory(home)?;
    // 安装器创建的 CODEX_HOME 可能不归普通用户。此时须由同根的私有控制目录
    // 与 AF_UNIX 套接字共同确认归属，保留所有句柄直到读取结束。
    let _endpoint = if owns_file(&root) {
        None
    } else {
        let client = CodexTasks::new();
        if client.socket_path
            != home
                .join("app-server-control")
                .join("app-server-control.sock")
        {
            return None;
        }
        Some(client.resume_endpoint().ok()?)
    };
    let mut scan = Scan::default();
    scan.collect(&home.join("sessions"), 0);
    scan.candidates
        .sort_unstable_by_key(|(at, _)| std::cmp::Reverse(*at));
    let mut events = Vec::new();
    for (_, path) in scan.candidates.iter().take(MAX_FILES) {
        let Some(file) = read_file(path, Some(".codex")) else {
            continue;
        };
        if !quota_file(&file, path) {
            continue;
        }
        let Ok(meta) = file.metadata() else { continue };
        if let Some(text) = read_tail_text(file, meta.len()) {
            if let Some(event) = latest_codex_event(&text) {
                events.push(event);
            }
        }
    }
    #[cfg(test)]
    if std::env::var_os("JMUX_TEST_LOCAL_QUOTA_METADATA").is_some() {
        println!(
            "存在候选文件 {}，存在 token_count {}，存在可读额度字段 {}",
            !scan.candidates.is_empty(),
            !events.is_empty(),
            events.iter().any(|v: &Value| v["rateLimits"].is_object())
        );
    }
    let quota = snapshot(events);
    (quota["state"] == "ok").then_some(quota)
}

pub(super) async fn read(client: &CodexTasks) -> Option<Value> {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let root = home(client)?;
    let permit = SLOTS.try_acquire().ok()?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        local(&root)
    })
    .await
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;
    fn filename() -> String {
        format!("rollout-2026-12-26T10-20-30-{}.jsonl", Uuid::new_v4())
    }
    fn fixture() -> String {
        json!({"timestamp":"2026-12-26T10:20:30Z","type":"event_msg","payload":{"type":"token_count",
            "rate_limits":{"primary":{"used_percent":38.0,"resets_at":1},"secondary":{"used_percent":100,"window_minutes":10080}},
            "info":"private"}}).to_string()
    }

    #[tokio::test]
    async fn windows_rollout_contract() {
        let base = std::env::temp_dir().join(format!("jmux-rollout-{}", Uuid::new_v4()));
        let root = base.join(".codex");
        let day = root.join("sessions").join("2026").join("12").join("26");
        fs::create_dir_all(&day).unwrap();
        let mut client = CodexTasks::new();
        client.socket_path = root.join("app-server-control/app-server-control.sock");
        let target = day.join(filename());
        let outside = base.join("outside.jsonl");
        fs::write(&outside, fixture()).unwrap();
        fs::hard_link(&outside, &target).unwrap();
        assert!(read(&client).await.is_none());
        fs::remove_file(&target).unwrap();
        fs::write(day.join("unexpected.jsonl"), fixture()).unwrap();
        assert!(read(&client).await.is_none());
        fs::write(&target, fixture()).unwrap();
        let result = codex(&client, false).await;
        assert_eq!(result["state"], "ok");
        assert_eq!(result["source"], "rollout");
        assert_eq!(result["windows"][0]["usedPercent"], 38.0);
        assert_eq!(result["windows"][0]["expired"], true);
        assert_eq!(result["windows"][1]["exhausted"], true);
        assert!(!result.to_string().contains("private"));
        fs::write(
            &target,
            format!("{}\n{}", fixture(), "x".repeat(2 * 1024 * 1024)),
        )
        .unwrap();
        assert!(read(&client).await.is_none());
        fs::remove_file(&target).unwrap();
        let linked = day.parent().unwrap().join("27");
        let external = base.join("external");
        fs::create_dir(&external).unwrap();
        fs::write(external.join(filename()), fixture()).unwrap();
        let status = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&linked)
            .arg(&external)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        assert!(read(&client).await.is_none());
        fs::remove_dir(&linked).unwrap();
        fs::remove_dir_all(&base).unwrap();
    }

    #[tokio::test]
    #[ignore = "仅在已明确授权只读检查本机额度元数据时运行"]
    async fn local_windows_metadata() {
        assert_eq!(
            std::env::var("JMUX_TEST_LOCAL_QUOTA_METADATA").as_deref(),
            Ok("1")
        );
        let present = read(&CodexTasks::new()).await.is_some();
        println!("本机近期 token_count 事件含可用额度窗口 {present}");
    }
}
