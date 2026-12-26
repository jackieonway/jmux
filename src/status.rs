// SPDX-License-Identifier: MIT
//! Status page backend: /proc machine metrics, disk usage, Claude status-line
//! capture state and Codex rollout usage limits.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};

use crate::routes::status_metrics::{Interfaces, NetworkSampler};
use crate::util::now_ms;

#[derive(Debug, Clone, Copy)]
struct CpuTimes {
    idle: f64,
    total: f64,
}

#[derive(Debug, Clone)]
struct Sample {
    at: i64,
    cpu: Option<CpuTimes>,
}

#[derive(Default)]
pub struct StatusSampler {
    network: NetworkSampler,
    previous: Mutex<Option<Sample>>,
}

fn parse_proc_stat(text: &str) -> Option<CpuTimes> {
    let line = text.lines().find(|l| l.starts_with("cpu "))?;
    let fields: Vec<f64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|v| v.parse::<f64>().ok())
        .collect();
    if fields.len() < 4 || fields.iter().any(|v| !v.is_finite() || *v < 0.0) {
        return None;
    }
    let idle = fields[3] + fields.get(4).copied().unwrap_or(0.0);
    let total: f64 = fields.iter().take(8).sum();
    Some(CpuTimes { idle, total })
}

fn cpu_usage_percent(previous: CpuTimes, current: CpuTimes) -> Option<f64> {
    let total = current.total - previous.total;
    let idle = current.idle - previous.idle;
    if total <= 0.0 || idle < 0.0 {
        return None;
    }
    Some(((total - idle) / total * 100.0 * 10.0).round() / 10.0)
}

struct MemInfo {
    total: f64,
    available: f64,
}

fn parse_meminfo(text: &str) -> Option<MemInfo> {
    let mut map = std::collections::HashMap::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else { continue };
        let Some(value) = parts.next() else { continue };
        let Ok(num) = value.parse::<f64>() else {
            continue;
        };
        let key = key.trim_end_matches(':');
        map.insert(key.to_string(), num * 1024.0);
    }
    let total = *map.get("MemTotal")?;
    let available = map
        .get("MemAvailable")
        .copied()
        .or_else(|| Some(map.get("MemFree")? + map.get("Buffers")? + map.get("Cached")?))?;
    if !total.is_finite() || total <= 0.0 || !available.is_finite() || available < 0.0 {
        return None;
    }
    Some(MemInfo {
        total,
        available: available.min(total),
    })
}

fn parse_netdev(text: &str) -> Interfaces {
    fn virtual_iface(name: &str) -> bool {
        const PREFIXES: [&str; 13] = [
            "lo",
            "veth",
            "docker",
            "br-",
            "virbr",
            "cni",
            "flannel",
            "cali",
            "vxlan",
            "tun",
            "tap",
            "wg",
            "tailscale",
        ];
        PREFIXES.iter().any(|p| name.starts_with(p)) || name.starts_with("zt")
    }
    let mut interfaces = Interfaces::new();
    for line in text.lines() {
        let Some((name, counters)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() || name.contains('|') || virtual_iface(name) {
            continue;
        }
        let mut counters = counters.split_whitespace();
        let rx = counters.next().and_then(|n| n.parse::<u64>().ok());
        let tx = counters.nth(7).and_then(|n| n.parse::<u64>().ok());
        if let (Some(rx), Some(tx)) = (rx, tx) {
            interfaces.insert(name.to_owned(), (rx, tx));
        }
    }
    interfaces
}

#[test]
fn network_linux_skips_loopback_and_malformed_counters() {
    let counters = parse_netdev(
        "lo: 10 0 0 0 0 0 0 0 21
eth0: 30 0 0 0 0 0 0 0 41
eth1: x 10 0 0 0 0 0 0 0 21
veth2: 10 0 0 0 0 0 0 0 21",
    );
    assert_eq!(counters, Interfaces::from([("eth0".into(), (30, 41))]));
}

fn clamp_percent(value: f64) -> f64 {
    ((value * 10.0).round() / 10.0).clamp(0.0, 100.0)
}

#[cfg(unix)]
fn statvfs_info(path: &str) -> Option<(f64, f64, f64, f64, f64)> {
    use std::ffi::CString;
    let c_path = CString::new(path).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let code = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
    if code != 0 {
        return None;
    }
    let bsize = stat.f_frsize as f64;
    let blocks = stat.f_blocks as f64;
    let bfree = stat.f_bfree as f64;
    let bavail = stat.f_bavail as f64;
    Some((bsize, blocks, bfree, bavail, 0.0))
}

#[cfg(not(unix))]
fn statvfs_info(_path: &str) -> Option<(f64, f64, f64, f64, f64)> {
    None
}

fn disk_json(id: &str, path: &str) -> Option<Value> {
    let (bsize, blocks, bfree, bavail, _) = statvfs_info(path)?;
    let total_bytes = blocks * bsize;
    if !total_bytes.is_finite() || total_bytes <= 0.0 {
        return None;
    }
    let used_bytes = (blocks - bfree) * bsize;
    let free_bytes = bavail * bsize;
    let usable = used_bytes + free_bytes;
    let used_percent = if usable > 0.0 {
        clamp_percent(used_bytes / usable * 100.0)
    } else {
        0.0
    };
    Some(json!({
        "id": id,
        "totalBytes": total_bytes.round() as i64,
        "usedBytes": used_bytes.round() as i64,
        "freeBytes": free_bytes.round() as i64,
        "usedPercent": used_percent,
    }))
}

#[cfg(unix)]
fn device_of(path: &str) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).ok().map(|m| m.dev())
}

#[cfg(not(unix))]
fn device_of(_path: &str) -> Option<u64> {
    None
}

async fn take_sample() -> Sample {
    let stat = fs::read_to_string("/proc/stat").ok();
    Sample {
        at: now_ms(),
        cpu: stat.as_deref().and_then(parse_proc_stat),
    }
}

impl StatusSampler {
    async fn read_rates(&self) -> (Option<f64>, Option<Value>) {
        let existing = { self.previous.lock().unwrap().clone() };
        let base = match existing {
            Some(sample) if now_ms() - sample.at <= 30_000 => sample,
            _ => {
                let first = take_sample().await;
                tokio::time::sleep(Duration::from_millis(250)).await;
                first
            }
        };
        let current = take_sample().await;
        let cpu = match (base.cpu, current.cpu) {
            (Some(a), Some(b)) => cpu_usage_percent(a, b),
            _ => None,
        };
        let interfaces = fs::read_to_string("/proc/net/dev")
            .map(|net| parse_netdev(&net))
            .unwrap_or_default();
        let network = self.network.sample(interfaces);
        *self.previous.lock().unwrap() = Some(current);
        (cpu, network)
    }

    pub async fn read_system(&self, rates: bool) -> Value {
        let (cpu_usage, network) = if rates {
            self.read_rates().await
        } else {
            (None, None)
        };
        let meminfo = fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|t| parse_meminfo(&t));
        let memory = meminfo.map(|m| {
            let used = m.total - m.available;
            json!({
                "totalBytes": m.total.round() as i64,
                "availableBytes": m.available.round() as i64,
                "usedBytes": used.round() as i64,
                "usedPercent": clamp_percent(used / m.total * 100.0),
            })
        });
        let mut disks = Vec::new();
        if let Some(system) = disk_json("system", "/") {
            disks.push(system);
        }
        let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
        if let (Some(root_dev), Some(home_dev)) = (device_of("/"), device_of(&home)) {
            if root_dev != home_dev {
                if let Some(home_disk) = disk_json("home", &home) {
                    disks.push(home_disk);
                }
            }
        }
        let mut load: Vec<f64> = fs::read_to_string("/proc/loadavg")
            .ok()
            .map(|t| {
                t.split_whitespace()
                    .take(3)
                    .filter_map(|v| v.parse::<f64>().ok())
                    .collect()
            })
            .unwrap_or_default();
        while load.len() < 3 {
            load.push(0.0);
        }
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        let uptime = fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|t| {
                t.split_whitespace()
                    .next()
                    .and_then(|v| v.parse::<f64>().ok())
            })
            .map(|n| n.floor() as i64);
        let release = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
        let environment = if cfg!(not(target_os = "linux")) {
            "other"
        } else if release.to_ascii_lowercase().contains("microsoft")
            || release.to_ascii_lowercase().contains("wsl")
        {
            "wsl"
        } else {
            "linux"
        };
        json!({
            "cpu": {
                "usagePercent": cpu_usage,
                "cores": cores,
                "loadAverage": [load[0], load[1], load[2]],
            },
            "memory": memory,
            "disks": disks,
            "network": network,
            "uptimeSeconds": uptime,
            "environment": environment,
        })
    }

    pub async fn read_all(&self) -> Value {
        let system = self.read_system(true).await;
        let claude = read_claude_quota();
        let codex = read_codex_quota();
        json!({
            "generatedAt": now_ms(),
            "system": system,
            "quotas": { "claude": claude, "codex": codex },
        })
    }
}

// ---------------------------------------------------------------------------
// Codex quota (rollout token_count events)
// ---------------------------------------------------------------------------

use crate::codex::quota::{latest_codex_event, read_tail_text, snapshot, MAX_DAYS, MAX_FILES};

fn recent_rollout_files(sessions_dir: &Path) -> Vec<(PathBuf, u64, i64)> {
    fn numeric_dirs_desc(dir: &Path) -> Vec<(i64, PathBuf)> {
        let Ok(entries) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut out: Vec<(i64, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                if !name.chars().all(|c| c.is_ascii_digit()) || name.is_empty() {
                    return None;
                }
                Some((name.parse::<i64>().ok()?, e.path()))
            })
            .collect();
        out.sort_by_key(|item| std::cmp::Reverse(item.0));
        out
    }
    let mut day_dirs: Vec<PathBuf> = Vec::new();
    'outer: for (_, year) in numeric_dirs_desc(sessions_dir) {
        for (_, month) in numeric_dirs_desc(&year) {
            for (_, day) in numeric_dirs_desc(&month) {
                day_dirs.push(day);
                if day_dirs.len() >= MAX_DAYS {
                    break 'outer;
                }
            }
        }
    }
    let mut files: Vec<(PathBuf, u64, i64)> = Vec::new();
    for dir in day_dirs {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with("rollout-") || !name.ends_with(".jsonl") {
                continue;
            }
            let path = entry.path();
            if let Ok(meta) = fs::metadata(&path) {
                if meta.is_file() {
                    let mtime = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    files.push((path, meta.len(), mtime));
                }
            }
        }
        if files.len() >= MAX_FILES {
            break;
        }
    }
    files.sort_by_key(|item| std::cmp::Reverse(item.2));
    files.truncate(MAX_FILES);
    files
}

pub fn read_codex_quota() -> Value {
    let codex_home = std::env::var("CODEX_HOME")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".codex"));
    let files = recent_rollout_files(&codex_home.join("sessions"));
    let mut events: Vec<Value> = Vec::new();
    for (path, size, _mtime) in files {
        if let Some(text) = fs::File::open(path)
            .ok()
            .and_then(|f| read_tail_text(f, size))
        {
            if let Some(event) = latest_codex_event(&text) {
                events.push(event);
            }
        }
    }
    snapshot(events)
}

// ---------------------------------------------------------------------------
// Claude status-line capture
// ---------------------------------------------------------------------------

fn claude_settings_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    Path::new(&home).join(".claude").join("settings.json")
}

fn jmux_quota_dir() -> PathBuf {
    crate::config::data_dir().join("claude-quota")
}

fn capture_script_path() -> PathBuf {
    jmux_quota_dir().join("capture.sh")
}

fn quota_data_path() -> PathBuf {
    jmux_quota_dir().join("latest.json")
}

fn previous_settings_backup_path() -> PathBuf {
    jmux_quota_dir().join("previous-statusline.json")
}

fn script_installed_in_settings() -> bool {
    let Ok(text) = fs::read_to_string(claude_settings_path()) else {
        return false;
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    let Some(command) = value
        .get("statusLine")
        .and_then(|v| v.get("command"))
        .and_then(|v| v.as_str())
    else {
        return false;
    };
    command == capture_script_path().to_string_lossy()
}

fn capture_state() -> &'static str {
    let settings = claude_settings_path();
    if !settings.is_file() {
        return "off";
    }
    let Ok(text) = fs::read_to_string(&settings) else {
        return "unknown";
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return "unknown";
    };
    let has_ours = value
        .get("statusLine")
        .and_then(|sl| sl.get("command"))
        .and_then(|c| c.as_str())
        .map(|c| c.contains("jmux") || c == capture_script_path().to_string_lossy())
        .unwrap_or(false);
    if has_ours {
        "on"
    } else {
        "off"
    }
}

pub fn read_claude_quota() -> Value {
    let capture = capture_state();
    if capture == "off" {
        return json!({ "provider": "claude", "state": "disabled", "capture": capture, "capturedAt": null, "windows": [] });
    }
    if capture == "unknown" {
        return json!({ "provider": "claude", "state": "unreadable", "capture": capture, "capturedAt": null, "windows": [] });
    }
    let Ok(text) = fs::read_to_string(quota_data_path()) else {
        return json!({ "provider": "claude", "state": "waiting", "capture": capture, "capturedAt": null, "windows": [] });
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return json!({ "provider": "claude", "state": "unreadable", "capture": capture, "capturedAt": null, "windows": [] });
    };
    let captured_at = value.get("capturedAt").and_then(|v| v.as_i64());
    let now = now_ms();
    let mut windows = Vec::new();
    for (id, window_minutes, period) in [
        ("five_hour", Some(5.0 * 60.0), None::<&str>),
        ("seven_day", Some(7.0 * 60.0), None::<&str>),
    ] {
        let Some(raw) = value.get(id) else { continue };
        let Some(util) = raw.get("utilization").and_then(|v| v.as_f64()) else {
            continue;
        };
        let resets_at = raw.get("resets_at").and_then(|v| v.as_i64());
        windows.push(json!({
            "id": id,
            "windowMinutes": window_minutes,
            "period": period,
            "usedPercent": util.clamp(0.0, 1000.0),
            "resetsAt": resets_at,
            "expired": resets_at.map(|r| r <= now).unwrap_or(false),
            "exhausted": util >= 100.0,
        }));
    }
    if let Some(spend) = value.get("spend_limit").and_then(|v| v.as_object()) {
        if let Some(used) = spend.get("usedPercent").and_then(|v| v.as_f64()) {
            let period = spend
                .get("period")
                .and_then(|v| v.as_str())
                .unwrap_or("monthly");
            windows.push(json!({
                "id": "spend_limit",
                "windowMinutes": null,
                "period": period,
                "usedPercent": used,
                "resetsAt": spend.get("resetsAt").and_then(|v| v.as_i64()),
                "expired": false,
                "exhausted": used >= 100.0,
            }));
        }
    }
    if windows.is_empty() {
        // Capture ran but reported no limits (API-key billing).
        let supported = value
            .get("unreadable")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        return json!({
            "provider": "claude",
            "state": if supported { "unreadable" } else { "unsupported" },
            "capture": capture,
            "capturedAt": captured_at,
            "windows": [],
        });
    }
    json!({
        "provider": "claude",
        "state": "ok",
        "capture": capture,
        "capturedAt": captured_at,
        "windows": windows,
    })
}

const CAPTURE_SCRIPT: &str = r#"#!/bin/sh
# JMux Claude status-line capture bridge.
input="$(cat)"
out_dir="__OUT_DIR__"
file="$out_dir/latest.json"
export JMUX_STATUSLINE_INPUT="$input" JMUX_STATUSLINE_OUT="$file"
python3 - <<'PY'
import json, os, time
raw = os.environ.get("JMUX_STATUSLINE_INPUT", "")
out = os.environ.get("JMUX_STATUSLINE_OUT", "")
try:
    data = json.loads(raw) if raw else {}
except Exception:
    data = {}
payload = {"capturedAt": int(time.time() * 1000)}
rl = data.get("rate_limits") or data.get("rateLimits")
if isinstance(rl, dict):
    for key in ("five_hour", "seven_day"):
        win = rl.get(key)
        if isinstance(win, dict):
            entry = {}
            if isinstance(win.get("utilization"), (int, float)):
                entry["utilization"] = win["utilization"]
            if isinstance(win.get("used_percent"), (int, float)):
                entry["utilization"] = win["used_percent"]
            reset = win.get("resets_at")
            if isinstance(reset, (int, float)):
                entry["resets_at"] = int(reset * 1000) if reset < 100000000000 else int(reset)
            if entry:
                payload[key] = entry
if out:
    try:
        tmp = out + ".tmp"
        with open(tmp, "w") as fh:
            json.dump(payload, fh)
        os.replace(tmp, out)
    except Exception:
        pass
PY
"#;

pub fn enable_claude_quota() -> Result<(), crate::errors::AppError> {
    let dir = jmux_quota_dir();
    fs::create_dir_all(&dir).map_err(|_| {
        crate::errors::AppError::new(
            500,
            "CLAUDE_QUOTA_FAILED",
            "The Claude usage capture could not be changed.",
        )
    })?;
    let script = capture_script_path();
    let script_text = CAPTURE_SCRIPT.replace("__OUT_DIR__", &dir.to_string_lossy());
    fs::write(&script, script_text).map_err(|_| {
        crate::errors::AppError::new(
            500,
            "CLAUDE_QUOTA_FAILED",
            "The Claude usage capture could not be changed.",
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&script, fs::Permissions::from_mode(0o700));
    }
    let settings_path = claude_settings_path();
    if let Some(parent) = settings_path.parent() {
        fs::create_dir_all(parent).map_err(|_| {
            crate::errors::AppError::new(
                500,
                "CLAUDE_QUOTA_FAILED",
                "The Claude usage capture could not be changed.",
            )
        })?;
    }
    let existing_text = fs::read_to_string(&settings_path).unwrap_or_default();
    let mut settings: Value = if existing_text.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(&existing_text).map_err(|_| {
            crate::errors::AppError::new(
                422,
                "CLAUDE_SETTINGS_INVALID",
                "The Claude Code settings file is not valid JSON.",
            )
        })?
    };
    let obj = settings.as_object_mut().ok_or_else(|| {
        crate::errors::AppError::new(
            422,
            "CLAUDE_SETTINGS_INVALID",
            "The Claude Code settings file is not valid JSON.",
        )
    })?;
    if !script_installed_in_settings() {
        let backup = obj.get("statusLine").cloned().unwrap_or(Value::Null);
        let _ = fs::write(previous_settings_backup_path(), backup.to_string());
    }
    obj.insert(
        "statusLine".into(),
        json!({ "type": "command", "command": script.to_string_lossy(), "padding": 0 }),
    );
    let serialized = serde_json::to_string_pretty(&settings).unwrap_or_else(|_| "{}".into());
    let tmp = settings_path.with_extension("json.jmux-tmp");
    fs::write(&tmp, serialized).map_err(|_| {
        crate::errors::AppError::new(
            500,
            "CLAUDE_QUOTA_FAILED",
            "The Claude usage capture could not be changed.",
        )
    })?;
    fs::rename(&tmp, &settings_path).map_err(|_| {
        crate::errors::AppError::new(
            500,
            "CLAUDE_QUOTA_FAILED",
            "The Claude usage capture could not be changed.",
        )
    })?;
    Ok(())
}

pub fn disable_claude_quota() -> Result<(), crate::errors::AppError> {
    let settings_path = claude_settings_path();
    if !settings_path.is_file() {
        return Ok(());
    }
    let existing_text = fs::read_to_string(&settings_path).map_err(|_| {
        crate::errors::AppError::new(
            500,
            "CLAUDE_QUOTA_FAILED",
            "The Claude usage capture could not be changed.",
        )
    })?;
    let mut settings: Value = serde_json::from_str(&existing_text).map_err(|_| {
        crate::errors::AppError::new(
            422,
            "CLAUDE_SETTINGS_INVALID",
            "The Claude Code settings file is not valid JSON.",
        )
    })?;
    let Some(obj) = settings.as_object_mut() else {
        return Err(crate::errors::AppError::new(
            422,
            "CLAUDE_SETTINGS_INVALID",
            "The Claude Code settings file is not valid JSON.",
        ));
    };
    let ours = obj
        .get("statusLine")
        .and_then(|sl| sl.get("command"))
        .and_then(|c| c.as_str())
        .map(|c| c.contains("jmux") || c == capture_script_path().to_string_lossy())
        .unwrap_or(false);
    if ours {
        let backup_text = fs::read_to_string(previous_settings_backup_path()).unwrap_or_default();
        let restore: Value = serde_json::from_str(&backup_text).unwrap_or(Value::Null);
        if restore.is_null() {
            obj.remove("statusLine");
        } else {
            obj.insert("statusLine".into(), restore);
        }
        let serialized = serde_json::to_string_pretty(&settings).unwrap_or_else(|_| "{}".into());
        let tmp = settings_path.with_extension("json.jmux-tmp");
        fs::write(&tmp, serialized).map_err(|_| {
            crate::errors::AppError::new(
                500,
                "CLAUDE_QUOTA_FAILED",
                "The Claude usage capture could not be changed.",
            )
        })?;
        fs::rename(&tmp, &settings_path).map_err(|_| {
            crate::errors::AppError::new(
                500,
                "CLAUDE_QUOTA_FAILED",
                "The Claude usage capture could not be changed.",
            )
        })?;
    }
    Ok(())
}

pub fn repair_claude_quota() {
    if script_installed_in_settings() {
        let _ = enable_claude_quota();
    }
}
