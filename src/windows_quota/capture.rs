//! Windows Claude 状态栏。仅在用户确认后写入。既有自定义状态栏始终保持原样。
use super::*;
use crate::{
    config,
    windows_data::verify_private_path,
    workspace::windows::{quota_file, quota_folder, Directory},
};
use serde::{Deserialize, Serialize};
use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use uuid::Uuid;
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};

const RECORD: &str = "claude-quota-owner.json";
const SETTINGS: &str = "settings.json";
const LIMIT: u64 = 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Owner {
    id: [u8; 16],
    folder: String,
    command: String,
    created_file: bool,
}

impl Owner {
    fn id(&self) -> Uuid {
        Uuid::from_bytes(self.id)
    }
}

fn failed() -> AppError {
    AppError::new(
        422,
        "CLAUDE_QUOTA_UNSAFE",
        "请核对本机 Claude 配置路径、文件格式和目录权限。",
    )
}
fn changed() -> AppError {
    AppError::new(
        409,
        "CLAUDE_STATUSLINE_CHANGED",
        "状态栏已自定义或被更改。请保留原配置，清除冲突后再手动启用。",
    )
}

fn directory(path: &Path, create: bool) -> Result<Directory, AppError> {
    let verified = crate::workspace::windows::quota_path(path).ok_or_else(failed)?;
    let path = verified.as_path();
    let parent = quota_folder(path.parent().ok_or_else(failed)?).ok_or_else(failed)?;
    // 只有显式启用才会创建缺失的 Claude 配置目录。先验证父目录已固定。
    if create && !path.try_exists().map_err(|_| failed())? {
        let name = path
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or_else(failed)?;
        if name.contains(':') || name.ends_with([' ', '.']) {
            return Err(failed());
        }
        verify_private_path(&parent.path.join(name), true).map_err(|_| failed())?;
    }
    let pinned = quota_folder(path).ok_or_else(failed)?;
    verify_private_path(&pinned.path, false).map_err(|_| failed())?;
    Ok(pinned)
}
fn config_dir(create: bool) -> Result<Directory, AppError> {
    let path = env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| config::home_dir().join(".claude"));
    directory(&path, create)
}

fn read(path: &Path) -> Result<Option<Vec<u8>>, AppError> {
    let file = match OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(failed()),
    };
    if !quota_file(&file, path) {
        return Err(failed());
    }
    verify_private_path(path, false).map_err(|_| failed())?;
    let mut bytes = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| failed())?;
    if bytes.len() as u64 > LIMIT {
        return Err(failed());
    }
    Ok(Some(bytes))
}

// 同目录独占临时文件。更新前复核读取时的内容，拒绝静默覆盖外部编辑。
fn replace(path: &Path, previous: Option<&[u8]>, bytes: &[u8]) -> Result<(), AppError> {
    if bytes.len() as u64 > LIMIT {
        return Err(failed());
    }
    let tmp = path.with_file_name(format!(".jmux-{}.tmp", Uuid::new_v4()));
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|_| failed())?;
    let written = output.write_all(bytes).and_then(|_| output.sync_all());
    drop(output);
    let result = (|| {
        written.map_err(|_| failed())?;
        verify_private_path(&tmp, false).map_err(|_| failed())?;
        if read(path)?.as_deref() != previous {
            return Err(changed());
        }
        if previous.is_none() {
            // 不以覆盖式 rename 安装新文件。
            use std::os::windows::ffi::OsStrExt;
            let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
            let (from, to) = (wide(&tmp), wide(path));
            // SAFETY: 两个路径均由固定目录下的文件构成，均以 NUL 结尾。
            if unsafe {
                windows_sys::Win32::Storage::FileSystem::MoveFileW(from.as_ptr(), to.as_ptr())
            } == 0
            {
                return Err(failed());
            }
        } else {
            fs::rename(&tmp, path).map_err(|_| failed())?;
        }
        Ok(())
    })();
    let _ = fs::remove_file(&tmp);
    result
}

fn settings(dir: &Directory) -> Result<(Option<Vec<u8>>, Value), AppError> {
    let bytes = read(&dir.path.join(SETTINGS))?;
    let value = match bytes.as_deref() {
        None => json!({}),
        Some(raw) => serde_json::from_slice(raw.strip_prefix(&[239, 187, 191]).unwrap_or(raw))
            .map_err(|_| failed())?,
    };
    if !value.is_object() {
        return Err(failed());
    }
    Ok((bytes, value))
}

fn owner(raw: &[u8]) -> Result<Owner, AppError> {
    serde_json::from_slice(raw).map_err(|_| failed())
}
fn line(owner: &Owner) -> Value {
    json!({"type":"command","command":owner.command})
}
fn command(data: &Directory, id: Uuid) -> Result<String, AppError> {
    fn quoted(path: &Path) -> Result<String, AppError> {
        let value = path.to_str().ok_or_else(failed)?.replace('\\', "/");
        // Claude 可能选择不同的本机 shell，拒绝变量展开、替换和控制字符。
        if !value
            .chars()
            .all(|c| c.is_alphanumeric() || " -_./:()".contains(c))
        {
            return Err(failed());
        }
        Ok(format!("\"{value}\""))
    }
    let exe = env::current_exe().map_err(|_| failed())?;
    Ok(format!(
        "{} --claude-quota {} {id}",
        quoted(&exe)?,
        quoted(&data.path)?
    ))
}
fn sample_path(data: &Directory, id: Uuid) -> PathBuf {
    data.path.join(format!("claude-quota-{id}.json"))
}

fn current(data: &Directory, owner: &Owner) -> Result<bool, AppError> {
    let config = config_dir(false)?;
    if config.id != owner.folder {
        return Err(failed());
    }
    let (_, value) = settings(&config)?;
    if value["statusLine"] != line(owner) {
        return Err(changed());
    }
    Ok(owner.command == command(data, owner.id())?)
}

fn lock(data: &Directory) -> Result<fs::File, AppError> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(data.path.join("claude-quota.lock"))
        .map_err(|_| AppError::new(409, "CLAUDE_QUOTA_BUSY", "正在更新采集设置，请稍后刷新。"))
}

// 仅添加或移除自己的首字段。外部未重排时保留 UTF-8 BOM、空格和键顺序，
// 不需要把可能包含用户令牌的完整配置复制到回退记录。
fn patch(
    raw: &[u8],
    old: Option<&Owner>,
    new: Option<&Owner>,
    mut settings: Value,
) -> Result<Vec<u8>, AppError> {
    let mut bytes = raw.to_vec();
    let at = bytes.iter().position(|&b| b == b'{').ok_or_else(failed)? + 1;
    settings
        .as_object_mut()
        .ok_or_else(failed)?
        .remove("statusLine");
    let sep = if settings == json!({}) { "" } else { "," };
    let fragment = |owner: &Owner| format!("\"statusLine\":{}{sep}", line(owner));
    let previous = old.map(fragment).unwrap_or_default();
    let next = new.map(fragment).unwrap_or_default();
    if let Some(new) = new {
        settings["statusLine"] = line(new);
    }
    if bytes[at..].starts_with(previous.as_bytes()) {
        bytes.splice(at..at + previous.len(), next.bytes());
        if serde_json::from_slice::<Value>(bytes.strip_prefix(&[239, 187, 191]).unwrap_or(&bytes))
            .ok()
            .as_ref()
            == Some(&settings)
        {
            return Ok(bytes);
        }
    }
    // 用户已重新排版或编辑其他字段，按刚刚重新读取的对象保留其变更。
    serde_json::to_vec_pretty(&settings).map_err(|_| failed())
}

pub fn change(enable: bool) -> Result<(), AppError> {
    let data = directory(&config::data_dir(), false)?;
    let _lock = lock(&data)?;
    let record = data.path.join(RECORD);
    let previous = read(&record)?;
    let prior = previous.as_deref().map(owner).transpose()?;
    if !enable && prior.is_none() {
        return Ok(());
    }
    let config = config_dir(enable && prior.is_none())?;
    if prior.as_ref().is_some_and(|p| p.folder != config.id) {
        return Err(failed());
    }
    let file = config.path.join(SETTINGS);
    let (raw, value) = settings(&config)?;
    if let Some(old) = prior.as_ref() {
        if value["statusLine"] != line(old) {
            return Err(changed());
        }
        if !enable {
            if old.created_file && value.as_object().is_some_and(|v| v.len() == 1) {
                if read(&file)? != raw {
                    return Err(changed());
                }
                fs::remove_file(&file).map_err(|_| failed())?;
            } else {
                let restored = patch(raw.as_deref().ok_or_else(failed)?, Some(old), None, value)?;
                replace(&file, raw.as_deref(), &restored)?;
            }
            fs::remove_file(&record).map_err(|_| failed())?;
            let _ = fs::remove_file(sample_path(&data, old.id()));
            return Ok(());
        }
        if old.command == command(&data, old.id())? {
            return Ok(());
        }
    } else if value.get("statusLine").is_some() {
        return Err(changed());
    }
    // 仅在原条目不存在时接入，回退记录只保存本实例写入的值和原文件存在性。
    let id = Uuid::new_v4();
    let next = Owner {
        id: id.into_bytes(),
        folder: config.id.clone(),
        command: command(&data, id)?,
        created_file: prior.as_ref().map_or(raw.is_none(), |v| v.created_file),
    };
    let installed = patch(
        raw.as_deref().unwrap_or(b"{}"),
        prior.as_ref(),
        Some(&next),
        value,
    )?;
    let backup = serde_json::to_vec(&next).map_err(|_| failed())?;
    replace(&record, previous.as_deref(), &backup)?;
    if let Err(err) = replace(&file, raw.as_deref(), &installed) {
        if let Some(ref old) = previous {
            replace(&record, Some(&backup), old)?
        } else {
            fs::remove_file(&record).map_err(|_| failed())?
        }
        return Err(err);
    }
    if let Some(old) = prior {
        let _ = fs::remove_file(sample_path(&data, old.id()));
    }
    Ok(())
}

fn normalize(input: &Value, at: i64) -> Value {
    let mut output = json!({"capturedAt":at});
    let limits = input.get("rate_limits").or_else(|| input.get("rateLimits"));
    let mut invalid = !input.is_object() || limits.is_some_and(|v| !v.is_null() && !v.is_object());
    for key in ["five_hour", "seven_day"] {
        let Some(item) = limits.and_then(|v| v.get(key)).filter(|v| !v.is_null()) else {
            continue;
        };
        let used = item.get("used_percent").unwrap_or(&item["utilization"]);
        if let Some(win) = window(key, used, &item["resets_at"], None, at) {
            output[key] = json!({"utilization":win["usedPercent"],"resets_at":win["resetsAt"]});
        } else {
            invalid = true;
        }
    }
    output["unreadable"] = json!(invalid);
    output
}

pub fn capture(args: &[String]) -> Result<(), AppError> {
    let [_, root, id] = args else {
        return Err(failed());
    };
    let id = Uuid::parse_str(id).map_err(|_| failed())?;
    let mut bytes = Vec::new();
    io::stdin()
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| failed())?;
    if bytes.len() as u64 > LIMIT {
        return Err(failed());
    }
    let payload = normalize(
        &serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        now_ms(),
    );
    let data = directory(Path::new(root), false)?;
    let _lock = lock(&data)?;
    let record = owner(&read(&data.path.join(RECORD))?.ok_or_else(failed)?)?;
    if record.id() != id || !current(&data, &record)? {
        return Err(failed());
    }
    let target = sample_path(&data, id);
    replace(
        &target,
        read(&target)?.as_deref(),
        &serde_json::to_vec(&payload).map_err(|_| failed())?,
    )
}

fn snapshot() -> Result<(&'static str, Value), AppError> {
    let folder = config::data_dir();
    if !folder.join(RECORD).try_exists().map_err(|_| failed())? {
        return Ok(("off", empty("claude", "disabled")));
    }
    let data = directory(&folder, false)?;
    let record = owner(&read(&data.path.join(RECORD))?.ok_or_else(failed)?)?;
    if !current(&data, &record)? {
        return Ok(("moved", empty("claude", "disabled")));
    }
    sample(&data, record.id()).or_else(|_| Ok(("on", empty("claude", "unreadable"))))
}
fn sample(data: &Directory, id: Uuid) -> Result<(&'static str, Value), AppError> {
    let Some(bytes) = read(&sample_path(data, id))? else {
        return Ok(("on", empty("claude", "waiting")));
    };
    let raw: Value = serde_json::from_slice(&bytes).map_err(|_| failed())?;
    let at = raw["capturedAt"].as_i64().ok_or_else(failed)?;
    let mut windows = Vec::new();
    for (key, minutes) in [("five_hour", 300), ("seven_day", 10080)] {
        if let Some(item) = raw.get(key) {
            windows.push(
                window(
                    key,
                    &item["utilization"],
                    &item["resets_at"],
                    Some(minutes),
                    now_ms(),
                )
                .ok_or_else(failed)?,
            );
        }
    }
    let state = if raw["unreadable"] == true {
        "unreadable"
    } else if windows.is_empty() {
        "unsupported"
    } else {
        "ok"
    };
    Ok((
        "on",
        json!({"provider":"claude","state":state,"capturedAt":at,"windows":windows}),
    ))
}

pub fn claude() -> Value {
    let (capture, mut value) = snapshot().unwrap_or_else(|e| {
        if e.code.as_deref() == Some("CLAUDE_STATUSLINE_CHANGED") {
            ("custom", empty("claude", "disabled"))
        } else {
            ("unknown", empty("claude", "unreadable"))
        }
    });
    value["capture"] = json!(capture);
    value
}
