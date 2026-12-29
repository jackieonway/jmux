// SPDX-License-Identifier: MIT
//! tmux discovery, process lineage, pane identity verification, transcript
//! binding, interactive prompt parsing and pane actions.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::errors::AppError;
use crate::screen::{looks_like_interactive_prompt, strip_ansi_sequences};
use crate::transcript::{load_session_messages, NormalizedMessage};
use crate::util::now_ms;

pub const MAX_LOCAL_TMUX_SOCKETS: usize = 8;
pub const MAX_LOCAL_TMUX_CONFIG_BYTES: usize = 32 * 1024;
pub const MAX_RAW_TEXT: usize = 4000;
pub const MAX_RAW_KEYS: usize = 32;
pub const DEFAULT_PANE_ALIAS_OPTION: &str = "@jmux_alias";
pub const PANE_TAG_OPTIONS: [&str; 2] = ["@jmux_cli_kind", "@jmux_full_access"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TmuxPaneIdentity {
    pub socket_path: String,
    pub session_id: String,
    pub window_id: String,
    pub pane_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TmuxProcessGeneration {
    pub pid: i64,
    pub started_at_ms: i64,
}

#[derive(Debug, Clone)]
pub struct VerifiedTmuxTarget {
    pub tmux: TmuxPaneIdentity,
    pub process: TmuxProcessGeneration,
    pub kind: String,
    pub cwd: Option<String>,
    pub transcript_path: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ExternalCliSession {
    pub kind: String,
    pub tmux: TmuxPaneIdentity,
    pub tmux_name: Option<String>,
    pub cwd: Option<String>,
    pub agent_pid: Option<i64>,
    pub started_at_ms: Option<i64>,
    pub connection_issue: bool,
    pub alias: Option<String>,
    pub binding_verified: bool,
    pub transcript_path: Option<String>,
}

pub struct TmuxRunResult {
    pub code: i32,
    pub output: String,
}

pub async fn run_tmux(args: &[String], stdin: Option<&str>) -> Result<TmuxRunResult, String> {
    if !cfg!(target_os = "linux") {
        return Err("当前平台不支持 tmux".into());
    }
    static LIMIT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(16);
    let _slot = LIMIT.try_acquire().map_err(|_| "tmux busy".to_string())?;
    let mut command = tokio::process::Command::new("tmux");
    command.kill_on_drop(true);
    command.args(args);
    command.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    command.stdout(Stdio::piped());
    command.stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    if let Some(input) = stdin {
        if let Some(mut sin) = child.stdin.take() {
            use tokio::io::AsyncWriteExt;
            tokio::time::timeout(Duration::from_secs(5), sin.write_all(input.as_bytes()))
                .await
                .map_err(|_| "tmux input timed out".to_string())?
                .map_err(|e| e.to_string())?;
            drop(sin);
        }
    }
    let output = tokio::time::timeout(Duration::from_secs(5), child.wait_with_output())
        .await
        .map_err(|_| "tmux timed out".to_string())?
        .map_err(|e| e.to_string())?;
    let mut combined = String::new();
    combined.push_str(&String::from_utf8_lossy(&output.stdout));
    combined.push_str(&String::from_utf8_lossy(&output.stderr));
    if combined.len() > 64 * 1024 {
        combined.truncate(64 * 1024);
    }
    Ok(TmuxRunResult {
        code: output.status.code().unwrap_or(1),
        output: combined.trim().to_string(),
    })
}

pub async fn is_tmux_available() -> bool {
    run_tmux(&["-V".to_string()], None)
        .await
        .map(|r| r.code == 0)
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Socket inventory
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocketSelector {
    Name(String),
    Path(String),
}

struct ResolvedSocket {
    args: Vec<String>,
    socket_path: String,
}

fn has_control_chars(value: &str) -> bool {
    value.chars().any(|c| c.is_control())
}

fn parse_inventory(value: &str) -> Result<Vec<SocketSelector>, String> {
    if value.len() > MAX_LOCAL_TMUX_CONFIG_BYTES {
        return Err("configuration_invalid".into());
    }
    let parsed: Value =
        serde_json::from_str(value).map_err(|_| "configuration_invalid".to_string())?;
    let Some(array) = parsed.as_array() else {
        return Err("configuration_invalid".into());
    };
    if array.is_empty() || array.len() > MAX_LOCAL_TMUX_SOCKETS {
        return Err("configuration_invalid".into());
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for entry in array {
        let Some(obj) = entry.as_object() else {
            return Err("configuration_invalid".into());
        };
        if obj.len() != 1 {
            return Err("configuration_invalid".into());
        }
        let selector = if let Some(Value::String(name)) = obj.get("name") {
            let mut chars = name.chars();
            let valid_first =
                matches!(chars.next(), Some(c) if c.is_ascii_alphanumeric() || c == '_');
            if !valid_first
                || name.len() > 64
                || !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
            {
                return Err("configuration_invalid".into());
            }
            SocketSelector::Name(name.clone())
        } else if let Some(Value::String(path)) = obj.get("path") {
            let p = Path::new(path);
            let normalized_ok = path == "/" || !path.ends_with('/');
            if !p.is_absolute()
                || !normalized_ok
                || path == "/"
                || path.len() > 4096
                || has_control_chars(path)
                || path.split('/').any(|seg| seg == ".." || seg == ".")
            {
                return Err("configuration_invalid".into());
            }
            SocketSelector::Path(path.clone())
        } else {
            return Err("configuration_invalid".into());
        };
        let key = format!("{selector:?}");
        if !seen.insert(key) {
            return Err("configuration_invalid".into());
        }
        out.push(selector);
    }
    Ok(out)
}

#[cfg(unix)]
fn uid() -> u32 {
    unsafe { libc::getuid() }
}

#[cfg(not(unix))]
fn uid() -> u32 {
    std::env::var("UID")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1000)
}

fn resolve_selector(selector: &SocketSelector) -> Result<ResolvedSocket, String> {
    match selector {
        SocketSelector::Path(path) => Ok(ResolvedSocket {
            args: vec!["-S".to_string(), path.clone()],
            socket_path: path.clone(),
        }),
        SocketSelector::Name(name) => {
            let root = std::env::var("TMUX_TMPDIR")
                .ok()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "/tmp".to_string());
            if !Path::new(&root).is_absolute() || root.contains(':') || has_control_chars(&root) {
                return Err("socket_unavailable".into());
            }
            let real = fs::canonicalize(&root).map_err(|_| "socket_unavailable".to_string())?;
            let socket_path = real.join(format!("tmux-{}", uid())).join(name);
            Ok(ResolvedSocket {
                args: vec!["-L".to_string(), name.clone()],
                socket_path: socket_path.to_string_lossy().to_string(),
            })
        }
    }
}

/// Returns the configured socket inventory, or None for the single default server.
fn configured_inventory() -> Result<Option<Vec<SocketSelector>>, String> {
    match crate::config::read_product_env("TMUX_SOCKETS") {
        None => Ok(None),
        Some(value) if value.is_empty() => Ok(None),
        Some(value) => parse_inventory(&value).map(Some),
    }
}

fn resolved_sockets() -> Result<Vec<ResolvedSocket>, String> {
    match configured_inventory()? {
        Some(inventory) => {
            let mut sockets = Vec::new();
            for selector in &inventory {
                sockets.push(
                    resolve_selector(selector).map_err(|_| "socket_unavailable".to_string())?,
                );
            }
            let mut paths = HashSet::new();
            for socket in &sockets {
                if !paths.insert(socket.socket_path.clone()) {
                    return Err("configuration_invalid".into());
                }
            }
            Ok(sockets)
        }
        None => {
            let root = std::env::var("TMUX_TMPDIR")
                .ok()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "/tmp".to_string());
            let real = fs::canonicalize(&root).unwrap_or_else(|_| PathBuf::from(&root));
            let socket_path = real.join(format!("tmux-{}", uid())).join("default");
            Ok(vec![ResolvedSocket {
                args: Vec::new(),
                socket_path: socket_path.to_string_lossy().to_string(),
            }])
        }
    }
}

// ---------------------------------------------------------------------------
// Process inspection (/proc)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct ProcInfo {
    pid: i64,
    ppid: i64,
    state: char,
    start_ticks: u64,
    comm: String,
    cmdline: Vec<String>,
}

fn boot_time_secs() -> u64 {
    if !cfg!(target_os = "linux") {
        return 0;
    }
    if let Ok(text) = fs::read_to_string("/proc/stat") {
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("btime ") {
                if let Ok(v) = rest.trim().parse::<u64>() {
                    return v;
                }
            }
        }
    }
    0
}

fn clock_ticks_per_second() -> libc::c_long {
    #[cfg(unix)]
    {
        unsafe { libc::sysconf(libc::_SC_CLK_TCK) }
    }
    #[cfg(not(unix))]
    {
        100
    }
}

fn proc_start_ms(info: &ProcInfo, boot: u64) -> i64 {
    let ticks_per_sec = clock_ticks_per_second();
    let hz = if ticks_per_sec > 0 {
        ticks_per_sec as u64
    } else {
        100
    };
    boot.saturating_mul(1000) as i64 + (info.start_ticks as i64) * 1000 / (hz as i64)
}

fn read_proc(pid: i64) -> Option<ProcInfo> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    let comm = stat[open + 1..close].to_string();
    let rest: Vec<&str> = stat[close + 2..].split_whitespace().collect();
    // rest[0] = state, rest[1] = ppid, rest[2] = pgrp, rest[19] = starttime (field 22)
    if rest.len() < 20 {
        return None;
    }
    let state = rest[0].chars().next().unwrap_or('?');
    let ppid = rest[1].parse().ok()?;
    // Field 5 (pgrp) is still parsed to reject malformed /proc entries, but
    // process-group lookup now reads /proc/<pid>/stat directly where needed.
    let _: i64 = rest[2].parse().ok()?;
    let start_ticks = rest[19].parse().ok()?;
    let cmdline_raw = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let cmdline: Vec<String> = cmdline_raw
        .split(|b| *b == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).to_string())
        .collect();
    Some(ProcInfo {
        pid,
        ppid,
        state,
        start_ticks,
        comm,
        cmdline,
    })
}

fn all_procs() -> HashMap<i64, ProcInfo> {
    if !cfg!(target_os = "linux") {
        return HashMap::new();
    }
    let mut map = HashMap::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return map;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(pid) = name.parse::<i64>() {
                if let Some(info) = read_proc(pid) {
                    map.insert(pid, info);
                }
            }
        }
    }
    map
}

fn basename(value: &str) -> &str {
    value.rsplit('/').next().unwrap_or(value)
}

fn classify_process(info: &ProcInfo) -> Option<&'static str> {
    let comm = info.comm.to_ascii_lowercase();
    let argv0 = info
        .cmdline
        .first()
        .map(|s| basename(s).to_ascii_lowercase())
        .unwrap_or_default();
    // Arguments can contain filenames like "codex" without the process being an agent.
    for kind in ["claude", "codex"] {
        if comm == kind
            || argv0 == kind
            || (matches!(argv0.as_str(), "node" | "bun")
                && info.cmdline.get(1).is_some_and(|s| basename(s) == kind))
        {
            return Some(kind);
        }
    }
    None
}

fn collect_descendants(procs: &HashMap<i64, ProcInfo>, root_pid: i64) -> Vec<ProcInfo> {
    let mut children: HashMap<i64, Vec<i64>> = HashMap::new();
    for proc in procs.values() {
        children.entry(proc.ppid).or_default().push(proc.pid);
    }
    let mut out = Vec::new();
    let mut queue: Vec<i64> = vec![root_pid];
    let mut seen: HashSet<i64> = HashSet::new();
    while let Some(pid) = queue.pop() {
        if !seen.insert(pid) {
            continue;
        }
        if let Some(info) = procs.get(&pid) {
            out.push(info.clone());
        }
        if let Some(kids) = children.get(&pid) {
            for kid in kids {
                queue.push(*kid);
            }
        }
    }
    out
}

fn extract_resume_id(cmdline: &[String]) -> Option<String> {
    let mut iter = cmdline.iter().skip(1);
    while let Some(arg) = iter.next() {
        if arg == "--resume" || arg == "-r" {
            if let Some(value) = iter.next() {
                if is_resume_id(value) {
                    return Some(value.clone());
                }
            }
        } else if let Some(value) = arg.strip_prefix("--resume=") {
            if is_resume_id(value) {
                return Some(value.to_string());
            }
        }
    }
    None
}

fn is_resume_id(value: &str) -> bool {
    let v = value.trim();
    v.len() >= 8
        && v.len() <= 128
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn claude_projects_dir() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    Some(Path::new(&home).join(".claude").join("projects"))
}

fn find_transcript_by_session(session_id: &str) -> Option<String> {
    let projects = claude_projects_dir()?;
    let entries = fs::read_dir(&projects).ok()?;
    for entry in entries.flatten() {
        let candidate = entry.path().join(format!("{session_id}.jsonl"));
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().to_string());
        }
    }
    None
}

fn find_transcript_by_cwd(cwd: &str, session_id: &str) -> Option<String> {
    let projects = claude_projects_dir()?;
    let encoded: String = cwd
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let candidate = projects.join(encoded).join(format!("{session_id}.jsonl"));
    if candidate.is_file() {
        return Some(candidate.to_string_lossy().to_string());
    }
    find_transcript_by_session(session_id)
}

fn open_jsonl_fd(pid: i64) -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let dir = format!("/proc/{pid}/fd");
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        if let Ok(target) = fs::read_link(entry.path()) {
            let s = target.to_string_lossy().to_string();
            if s.ends_with(".jsonl") && s.contains("/.claude/projects/") {
                return Some(s);
            }
        }
    }
    None
}

fn receipt_binding(
    pid: i64,
    tmux: &TmuxPaneIdentity,
    cwd: Option<&str>,
) -> Option<(String, Option<String>)> {
    let home = std::env::var("HOME").ok()?;
    let path = Path::new(&home)
        .join(".claude")
        .join("sessions")
        .join(format!("{pid}.json"));
    let text = fs::read_to_string(path).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let session_id = value
        .get("sessionId")
        .or_else(|| value.get("session_id"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())?;
    let location_ok = text.contains(&tmux.window_id) && text.contains(&tmux.pane_id);
    if !location_ok {
        return None;
    }
    if let Some(cwd_value) = value.get("cwd").and_then(|v| v.as_str()) {
        if let Some(expected) = cwd {
            if !cwd_value.is_empty() && cwd_value != expected {
                return None;
            }
        }
    }
    let transcript = find_transcript_by_cwd(cwd.unwrap_or(""), &session_id)
        .or_else(|| find_transcript_by_session(&session_id));
    Some((session_id, transcript))
}

fn claude_binding(
    proc: &ProcInfo,
    tmux: &TmuxPaneIdentity,
    cwd: Option<&str>,
) -> (Option<String>, bool, Option<String>) {
    let mut session_id: Option<String> = None;
    let mut transcript: Option<String> = None;

    if let Some(open) = open_jsonl_fd(proc.pid) {
        let stem = Path::new(&open)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string());
        session_id = stem;
        transcript = Some(open);
    }
    if transcript.is_none() {
        if let Some((id, path)) = receipt_binding(proc.pid, tmux, cwd) {
            session_id = Some(id);
            transcript = path;
        }
    }
    let resume = extract_resume_id(&proc.cmdline);
    if let Some(resume_id) = &resume {
        if transcript.is_none() {
            transcript = cwd
                .and_then(|c| find_transcript_by_cwd(c, resume_id))
                .or_else(|| find_transcript_by_session(resume_id));
        }
        if session_id.is_none() {
            session_id = Some(resume_id.clone());
        }
    }
    let binding_verified = resume.is_some() || session_id.is_some() || transcript.is_some();
    (transcript, binding_verified, resume)
}

fn stream_for_pid(info: &ProcInfo) -> String {
    info.cmdline.join(" ")
}

// ---------------------------------------------------------------------------
// Discovery
// ---------------------------------------------------------------------------

const LIST_FORMAT: &str = "#{session_id}\t#{window_id}\t#{pane_id}\t#{session_name}\t#{pane_current_path}\t#{pane_pid}\t#{window_panes}\t#{?@jmux_alias,#{@jmux_alias},}";

pub struct DiscoveryResult {
    pub ok: bool,
    pub sessions: Vec<ExternalCliSession>,
}

pub async fn discover_sessions() -> DiscoveryResult {
    if !is_tmux_available().await {
        return DiscoveryResult {
            ok: false,
            sessions: Vec::new(),
        };
    }
    let sockets = match resolved_sockets() {
        Ok(s) => s,
        Err(_) => {
            return DiscoveryResult {
                ok: false,
                sessions: Vec::new(),
            }
        }
    };
    let procs = all_procs();
    let boot = boot_time_secs();
    let mut sessions = Vec::new();
    let mut any_socket_read = false;

    for socket in sockets {
        let mut args = socket.args.clone();
        args.push("list-panes".into());
        args.push("-a".into());
        args.push("-F".into());
        args.push(LIST_FORMAT.into());
        let result = match run_tmux(&args, None).await {
            Ok(r) => r,
            Err(_) => {
                return DiscoveryResult {
                    ok: false,
                    sessions: Vec::new(),
                }
            }
        };
        if result.code != 0 {
            if !socket.args.is_empty() {
                return DiscoveryResult {
                    ok: false,
                    sessions: Vec::new(),
                };
            }
            // No server running on this socket is a valid empty inventory.
            if result.output.contains("no server running")
                || result.output.contains("error connecting")
            {
                any_socket_read = true;
            }
            continue;
        }
        any_socket_read = true;
        for line in result.output.lines() {
            let fields: Vec<&str> = line.split('\t').collect();
            if fields.len() < 7 {
                continue;
            }
            let session_id = fields[0].to_string();
            let window_id = fields[1].to_string();
            let pane_id = fields[2].to_string();
            let session_name = fields[3].to_string();
            let cwd = fields[4].to_string();
            let pane_pid: i64 = fields[5].parse().unwrap_or(0);
            let alias = fields
                .get(7)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if pane_pid <= 1 {
                continue;
            }
            let identity = TmuxPaneIdentity {
                socket_path: socket.socket_path.clone(),
                session_id,
                window_id,
                pane_id,
            };
            // GJC processes and their descendants are skipped entirely.
            let descendants = collect_descendants(&procs, pane_pid);
            let mut skip_gjc = false;
            let mut agent: Option<(&ProcInfo, &'static str)> = None;
            for info in &descendants {
                let lower = stream_for_pid(info).to_ascii_lowercase();
                if info.comm.to_ascii_lowercase().contains("gjc")
                    || lower.contains("/gjc")
                    || lower.split_whitespace().any(|a| basename(a) == "gjc")
                {
                    skip_gjc = true;
                    break;
                }
                if agent.is_none() {
                    if let Some(kind) = classify_process(info) {
                        agent = Some((info, kind));
                    }
                }
            }
            if skip_gjc {
                continue;
            }
            let (agent_info, kind) = match agent {
                Some(v) => v,
                None => {
                    sessions.push(ExternalCliSession {
                        kind: "shell".into(),
                        tmux: identity,
                        tmux_name: Some(session_name),
                        cwd: if cwd.is_empty() { None } else { Some(cwd) },
                        agent_pid: None,
                        started_at_ms: None,
                        connection_issue: false,
                        alias,
                        binding_verified: false,
                        transcript_path: None,
                    });
                    continue;
                }
            };
            let started_at_ms = proc_start_ms(agent_info, boot);
            let (transcript_path, binding_verified) = if kind == "claude" {
                let (transcript, verified, _resume) = claude_binding(
                    agent_info,
                    &identity,
                    if cwd.is_empty() { None } else { Some(&cwd) },
                );
                (transcript, verified)
            } else {
                (None, false)
            };
            sessions.push(ExternalCliSession {
                kind: kind.to_string(),
                tmux: identity,
                tmux_name: Some(session_name),
                cwd: if cwd.is_empty() { None } else { Some(cwd) },
                agent_pid: Some(agent_info.pid),
                started_at_ms: Some(started_at_ms),
                connection_issue: false,
                alias,
                binding_verified,
                transcript_path,
            });
        }
    }
    // False when tmux/ps could not be read: the sessions are unknown, not gone.
    DiscoveryResult {
        ok: any_socket_read,
        sessions,
    }
}

pub fn jmux_session_id(tmux: &TmuxPaneIdentity) -> String {
    let digest = Sha256::digest(tmux.socket_path.as_bytes());
    let sock: String = digest.iter().take(4).map(|b| format!("{b:02x}")).collect();
    let strip = |v: &str| v.trim_start_matches(['$', '@', '%']).to_string();
    format!(
        "{sock}-{}-{}-{}",
        strip(&tmux.session_id),
        strip(&tmux.window_id),
        strip(&tmux.pane_id)
    )
}

pub fn session_title(
    tmux_name: Option<&str>,
    cwd: Option<&str>,
    provider: &str,
    pane_id: &str,
    alias: Option<&str>,
) -> String {
    if let Some(alias) = alias {
        let trimmed = alias.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    let folder = cwd
        .map(|c| {
            c.trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_string()
        })
        .unwrap_or_default();
    let tmux_name = tmux_name.unwrap_or("");
    if !tmux_name.is_empty() && !tmux_name.chars().all(|c| c.is_ascii_digit()) {
        return tmux_name.to_string();
    }
    if !folder.is_empty() {
        return folder;
    }
    if !tmux_name.is_empty() {
        return tmux_name.to_string();
    }
    format!("{provider} ({pane_id})")
}

// ---------------------------------------------------------------------------
// Identity validation and fresh target assertion
// ---------------------------------------------------------------------------

fn is_session_id(v: &str) -> bool {
    v.strip_prefix('$')
        .map(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or(false)
}
fn is_window_id(v: &str) -> bool {
    v.strip_prefix('@')
        .map(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or(false)
}
fn is_pane_id(v: &str) -> bool {
    v.strip_prefix('%')
        .map(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or(false)
}

pub fn read_tmux_pane_identity(value: Option<&Value>) -> Result<TmuxPaneIdentity, AppError> {
    let Some(Value::Object(obj)) = value else {
        return Err(AppError::new(
            400,
            "TMUX_PANE_IDENTITY_REQUIRED",
            "tmux pane identity is required.",
        ));
    };
    let socket_path = obj.get("socketPath").and_then(|v| v.as_str()).unwrap_or("");
    let session_id = obj.get("sessionId").and_then(|v| v.as_str()).unwrap_or("");
    let window_id = obj.get("windowId").and_then(|v| v.as_str()).unwrap_or("");
    let pane_id = obj.get("paneId").and_then(|v| v.as_str()).unwrap_or("");
    if !Path::new(socket_path).is_absolute()
        || socket_path.contains('\0')
        || socket_path.len() > 4096
        || !is_session_id(session_id)
        || !is_window_id(window_id)
        || !is_pane_id(pane_id)
    {
        return Err(AppError::new(
            400,
            "INVALID_TMUX_PANE_IDENTITY",
            "invalid tmux pane identity.",
        ));
    }
    Ok(TmuxPaneIdentity {
        socket_path: socket_path.to_string(),
        session_id: session_id.to_string(),
        window_id: window_id.to_string(),
        pane_id: pane_id.to_string(),
    })
}

pub fn read_tmux_process_generation(
    value: Option<&Value>,
) -> Result<TmuxProcessGeneration, AppError> {
    let Some(Value::Object(obj)) = value else {
        return Err(AppError::new(
            400,
            "TMUX_PROCESS_GENERATION_REQUIRED",
            "agent process generation is required.",
        ));
    };
    let pid = obj.get("pid").and_then(|v| v.as_i64());
    let started_at_ms = obj.get("startedAtMs").and_then(|v| v.as_i64());
    let valid = matches!(pid, Some(p) if p > 1) && matches!(started_at_ms, Some(s) if s > 0);
    if !valid {
        return Err(AppError::new(
            400,
            "INVALID_TMUX_PROCESS_GENERATION",
            "invalid agent process generation.",
        ));
    }
    Ok(TmuxProcessGeneration {
        pid: pid.unwrap(),
        started_at_ms: started_at_ms.unwrap(),
    })
}

fn assert_socket_in_inventory(socket_path: &str) -> Result<(), AppError> {
    let sockets = resolved_sockets().map_err(|_| {
        AppError::new(
            409,
            "TMUX_PANE_GENERATION_MISMATCH",
            "The selected tmux socket is no longer available in the local inventory.",
        )
    })?;
    if !sockets.iter().any(|s| s.socket_path == socket_path) {
        return Err(AppError::new(
            409,
            "TMUX_PANE_GENERATION_MISMATCH",
            "The selected tmux socket is no longer available in the local inventory.",
        ));
    }
    Ok(())
}

/// Reads fields of a pane only if the exact session still holds the window and pane.
pub async fn read_tmux_pane_in_session(
    identity: &TmuxPaneIdentity,
    fields: &[&str],
) -> Option<Vec<String>> {
    if !is_session_id(&identity.session_id)
        || !is_window_id(&identity.window_id)
        || !is_pane_id(&identity.pane_id)
    {
        return None;
    }
    let row = format!(
        "#{{session_id}}\t#{{window_id}}\t#{{pane_id}}{}",
        fields.iter().map(|f| format!("\t{f}")).collect::<String>()
    );
    let args = vec![
        "-S".to_owned(),
        identity.socket_path.clone(),
        "list-panes".into(),
        "-s".into(),
        "-t".into(),
        identity.session_id.clone(),
        "-F".into(),
        row,
    ];
    let result = run_tmux(&args, None).await.ok()?;
    if result.code != 0 {
        return None;
    }
    for line in result.output.split('\n') {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() >= 3
            && parts[0] == identity.session_id
            && parts[1] == identity.window_id
            && parts[2] == identity.pane_id
        {
            let rest: Vec<String> = parts[3..].iter().map(|s| s.to_string()).collect();
            return if rest.len() == fields.len() {
                Some(rest)
            } else {
                None
            };
        }
    }
    None
}

pub async fn assert_tmux_pane_identity(identity: &TmuxPaneIdentity) -> Result<(), AppError> {
    assert_socket_in_inventory(&identity.socket_path)?;
    let found = read_tmux_pane_in_session(identity, &[]).await;
    assert_socket_in_inventory(&identity.socket_path)?;
    match found {
        Some(_) => Ok(()),
        None => Err(AppError::new(
            409,
            "TMUX_PANE_GENERATION_MISMATCH",
            "The selected tmux pane changed; reopen it from the session list.",
        )),
    }
}

pub async fn assert_fresh_external_tmux_target(
    tmux_value: Option<&Value>,
    process_value: Option<&Value>,
) -> Result<VerifiedTmuxTarget, AppError> {
    if !is_tmux_available().await {
        return Err(AppError::new(
            503,
            "TMUX_UNAVAILABLE",
            "tmux is not installed on this host, so there are no agent sessions to take over.",
        ));
    }
    let tmux = read_tmux_pane_identity(tmux_value)?;
    let process = read_tmux_process_generation(process_value)?;
    assert_socket_in_inventory(&tmux.socket_path)?;
    let fresh = discover_sessions().await;
    if !fresh.ok {
        return Err(AppError::new(
            503,
            "DISCOVERY_UNAVAILABLE",
            "The tmux sessions could not be read just now; their state is unknown.",
        ));
    }
    let target = fresh.sessions.into_iter().find(|session| {
        (session.kind == "claude" || session.kind == "codex")
            && session.tmux == tmux
            && session.agent_pid == Some(process.pid)
            && session.started_at_ms == Some(process.started_at_ms)
            && !session.connection_issue
    });
    let Some(target) = target else {
        return Err(AppError::new(
            409,
            "TMUX_PROCESS_GENERATION_MISMATCH",
            "The selected tmux pane now belongs to a different agent process.",
        ));
    };
    assert_tmux_pane_identity(&target.tmux).await?;
    Ok(VerifiedTmuxTarget {
        tmux: target.tmux,
        process,
        kind: target.kind,
        cwd: target.cwd,
        transcript_path: target.transcript_path,
    })
}

pub async fn read_window_size(identity: &TmuxPaneIdentity) -> Option<Value> {
    let fields = read_tmux_pane_in_session(
        identity,
        &[
            "#{window_width}",
            "#{window_height}",
            "#{pane_width}",
            "#{pane_height}",
            "#{window_panes}",
        ],
    )
    .await?;
    let nums: Vec<i64> = fields
        .iter()
        .map(|f| f.trim().parse::<i64>().unwrap_or(0))
        .collect();
    if nums.len() < 2 || nums[0] <= 0 || nums[1] <= 0 {
        return None;
    }
    let mut out = json!({ "cols": nums[0], "rows": nums[1] });
    if nums.len() >= 5 {
        if nums[2] > 0 {
            out["paneCols"] = json!(nums[2]);
        }
        if nums[3] > 0 {
            out["paneRows"] = json!(nums[3]);
        }
        if nums[4] > 0 {
            out["windowPanes"] = json!(nums[4]);
        }
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// Actions
// ---------------------------------------------------------------------------

pub fn sanitize_tmux_paste_text(message: &str) -> String {
    let normalized = message.replace("\r\n", "\n").replace('\r', "\n");
    normalized
        .chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect()
}

pub fn sanitize_tmux_raw_text(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

pub(crate) async fn require_tmux_success(
    identity: &TmuxPaneIdentity,
    args: &[String],
) -> Result<(), AppError> {
    assert_socket_in_inventory(&identity.socket_path)?;
    let mut full = vec!["-S".to_string(), identity.socket_path.clone()];
    full.extend(args.iter().cloned());
    let result = run_tmux(&full, None).await.map_err(|_| {
        AppError::new(
            503,
            "TMUX_UNAVAILABLE",
            "tmux is not installed on this host, so there are no agent sessions to take over.",
        )
    })?;
    if result.code != 0 {
        return Err(AppError::new(
            409,
            "TMUX_PANE_GENERATION_MISMATCH",
            "The selected tmux pane changed; reopen it from the session list.",
        ));
    }
    Ok(())
}

async fn paste_to_tmux_pane(target: &VerifiedTmuxTarget, message: &str) -> Result<(), AppError> {
    let text = sanitize_tmux_paste_text(message);
    if text.trim().is_empty() {
        return Err(AppError::new(400, "EMPTY_MESSAGE", "message is required."));
    }
    let identity = &target.tmux;
    // tmux paste buffers are global per socket, so a monotonic per-process
    // counter keeps concurrent sends from clobbering each other's buffer.
    let seq = {
        static COUNTER: Mutex<u64> = Mutex::new(0);
        let mut guard = COUNTER.lock().unwrap();
        *guard = guard.wrapping_add(1);
        *guard
    };
    let buffer_name = format!("jmux-pane-{}-{seq}", std::process::id());
    assert_tmux_pane_identity(identity).await?;
    let load_args = vec![
        "-S".to_string(),
        identity.socket_path.clone(),
        "load-buffer".into(),
        "-b".into(),
        buffer_name.clone(),
        "-".into(),
    ];
    let load = run_tmux(&load_args, Some(&text)).await.map_err(|_| {
        AppError::new(
            503,
            "TMUX_UNAVAILABLE",
            "tmux is not installed on this host, so there are no agent sessions to take over.",
        )
    })?;
    if load.code != 0 {
        return Err(AppError::new(
            409,
            "TMUX_PANE_SEND_FAILED",
            "tmux could not stage the message.",
        ));
    }
    require_tmux_success(
        identity,
        &[
            "paste-buffer".into(),
            "-d".into(),
            "-p".into(),
            "-b".into(),
            buffer_name,
            "-t".into(),
            identity.pane_id.clone(),
        ],
    )
    .await
}

pub async fn send_to_tmux_pane(target: &VerifiedTmuxTarget, message: &str) -> Result<(), AppError> {
    paste_to_tmux_pane(target, message).await?;
    require_tmux_success(
        &target.tmux,
        &[
            "send-keys".into(),
            "-t".into(),
            target.tmux.pane_id.clone(),
            "Enter".into(),
        ],
    )
    .await
}

pub async fn send_turn_to_tmux_pane(
    target: &VerifiedTmuxTarget,
    message: &str,
    image_paths: &[String],
) -> Result<(), AppError> {
    let text = sanitize_tmux_paste_text(message);
    let has_text = !text.trim().is_empty();
    if !has_text && image_paths.is_empty() {
        return Err(AppError::new(
            400,
            "EMPTY_MESSAGE",
            "A message or at least one image is required.",
        ));
    }
    for path in image_paths {
        if !Path::new(path).is_absolute() || path.chars().any(|c| c.is_control()) {
            return Err(AppError::new(
                400,
                "INVALID_IMAGE_PATH",
                "Invalid staged image path.",
            ));
        }
    }
    assert_tmux_pane_identity(&target.tmux).await?;
    for path in image_paths {
        paste_to_tmux_pane(target, path).await?;
        tokio::time::sleep(Duration::from_millis(80)).await;
    }
    if has_text {
        paste_to_tmux_pane(target, &text).await?;
        if !image_paths.is_empty() {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    }
    require_tmux_success(
        &target.tmux,
        &[
            "send-keys".into(),
            "-t".into(),
            target.tmux.pane_id.clone(),
            "Enter".into(),
        ],
    )
    .await
}

pub fn raw_key_token(name: &str) -> Option<&'static str> {
    Some(match name {
        "Escape" => "Escape",
        "Tab" => "Tab",
        "ShiftTab" => "BTab",
        "CtrlA" => "C-a",
        "CtrlB" => "C-b",
        "CtrlC" => "C-c",
        "CtrlD" => "C-d",
        "CtrlE" => "C-e",
        "CtrlF" => "C-f",
        "CtrlG" => "C-g",
        "CtrlH" => "C-h",
        "CtrlI" => "C-i",
        "CtrlJ" => "C-j",
        "CtrlK" => "C-k",
        "CtrlL" => "C-l",
        "CtrlM" => "C-m",
        "CtrlN" => "C-n",
        "CtrlO" => "C-o",
        "CtrlP" => "C-p",
        "CtrlQ" => "C-q",
        "CtrlR" => "C-r",
        "CtrlS" => "C-s",
        "CtrlT" => "C-t",
        "CtrlU" => "C-u",
        "CtrlV" => "C-v",
        "CtrlW" => "C-w",
        "CtrlX" => "C-x",
        "CtrlY" => "C-y",
        "CtrlZ" => "C-z",
        "Up" => "Up",
        "Down" => "Down",
        "Left" => "Left",
        "Right" => "Right",
        "Enter" => "Enter",
        "Backspace" => "BSpace",
        "Space" => "Space",
        "PageUp" => "PPage",
        "PageDown" => "NPage",
        "Home" => "Home",
        "End" => "End",
        _ => return None,
    })
}

pub async fn send_tmux_raw_input(
    target: &VerifiedTmuxTarget,
    text: Option<&str>,
    keys: &[String],
) -> Result<(), AppError> {
    let clean_text = text.map(sanitize_tmux_raw_text).unwrap_or_default();
    if (clean_text.is_empty() && keys.is_empty())
        || clean_text.len() > MAX_RAW_TEXT
        || keys.len() > MAX_RAW_KEYS
    {
        return Err(AppError::new(
            400,
            "INVALID_TMUX_RAW_INPUT",
            "Send some text or up to 32 known keys.",
        ));
    }
    let mut tokens = Vec::new();
    for key in keys {
        let Some(token) = raw_key_token(key) else {
            return Err(AppError::new(
                400,
                "INVALID_TMUX_RAW_INPUT",
                "Send some text or up to 32 known keys.",
            ));
        };
        tokens.push(token.to_string());
    }
    assert_tmux_pane_identity(&target.tmux).await?;
    if !clean_text.is_empty() {
        require_tmux_success(
            &target.tmux,
            &[
                "send-keys".into(),
                "-t".into(),
                target.tmux.pane_id.clone(),
                "-l".into(),
                "--".into(),
                clean_text,
            ],
        )
        .await?;
    }
    for token in tokens {
        require_tmux_success(
            &target.tmux,
            &[
                "send-keys".into(),
                "-t".into(),
                target.tmux.pane_id.clone(),
                token,
            ],
        )
        .await?;
    }
    Ok(())
}

/// Bounded lock striping also serializes the same pane linked into multiple sessions.
pub async fn coordinate(
    identity: &TmuxPaneIdentity,
) -> Result<tokio::sync::MutexGuard<'static, ()>, AppError> {
    static LANES: [tokio::sync::Mutex<()>; 64] = [const { tokio::sync::Mutex::const_new(()) }; 64];
    let key = Sha256::digest(format!("{}:{}", identity.socket_path, identity.pane_id));
    tokio::time::timeout(Duration::from_secs(3), LANES[key[0] as usize % 64].lock())
        .await
        .map_err(|_| AppError::new(409, "PANE_BUSY", "Pane has another pending action."))
}

pub async fn revalidate(target: &VerifiedTmuxTarget) -> Result<(), AppError> {
    let current =
        assert_fresh_external_tmux_target(Some(&json!(target.tmux)), Some(&json!(target.process)))
            .await?;
    if current.kind != target.kind || current.transcript_path != target.transcript_path {
        return Err(AppError::new(409, "SHELL_TARGET_CHANGED", "Pane changed."));
    }
    Ok(())
}

pub async fn capture_tmux_pane(target: &VerifiedTmuxTarget) -> Result<String, AppError> {
    let identity = &target.tmux;
    assert_socket_in_inventory(&identity.socket_path)?;
    let result = run_tmux(
        &[
            "-S".into(),
            identity.socket_path.clone(),
            "capture-pane".into(),
            "-p".into(),
            "-e".into(),
            "-N".into(),
            "-S".into(),
            "-80".into(),
            "-t".into(),
            identity.pane_id.clone(),
        ],
        None,
    )
    .await
    .map_err(|_| {
        AppError::new(
            503,
            "TMUX_UNAVAILABLE",
            "tmux is not installed on this host, so there are no agent sessions to take over.",
        )
    })?;
    assert_socket_in_inventory(&identity.socket_path)?;
    if result.code != 0 {
        return Err(AppError::new(
            409,
            "TMUX_PANE_GENERATION_MISMATCH",
            "The selected tmux pane changed; reopen it from the session list.",
        ));
    }
    if process_start_ms(target.process.pid) != Some(target.process.started_at_ms)
        || is_zombie_process(target.process.pid)
    {
        return Err(AppError::new(
            409,
            "SHELL_TARGET_CHANGED",
            "Process changed during capture.",
        ));
    }
    Ok(result.output)
}

pub async fn kill_tmux_pane(target: &VerifiedTmuxTarget) -> Result<(), AppError> {
    revalidate(target).await?;
    require_tmux_success(
        &target.tmux,
        &["kill-pane".into(), "-t".into(), target.tmux.pane_id.clone()],
    )
    .await
}

pub async fn kill_tmux_session(
    target: &VerifiedTmuxTarget,
    allow_other_panes: bool,
) -> Result<(), AppError> {
    let identity = &target.tmux;
    assert_tmux_pane_identity(&target.tmux).await?;
    let listed = run_tmux(
        &[
            "-S".into(),
            identity.socket_path.clone(),
            "list-panes".into(),
            "-s".into(),
            "-t".into(),
            identity.session_id.clone(),
            "-F".into(),
            "#{pane_id}".into(),
        ],
        None,
    )
    .await
    .map_err(|_| {
        AppError::new(
            503,
            "TMUX_UNAVAILABLE",
            "tmux is not installed on this host, so there are no agent sessions to take over.",
        )
    })?;
    if listed.code != 0 {
        return Err(AppError::new(
            409,
            "TMUX_PANE_GENERATION_MISMATCH",
            "The selected tmux pane changed; reopen it from the session list.",
        ));
    }
    let others: Vec<&str> = listed
        .output
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && *l != identity.pane_id)
        .collect();
    if !others.is_empty() && !allow_other_panes {
        return Err(
            AppError::new(409, "TMUX_SESSION_HAS_OTHER_PANES", format!("The tmux session holds {} other pane(s). Confirm closing them too, or terminate only this pane.", others.len()))
                .with_extra("otherPanes", json!(others.len())),
        );
    }
    revalidate(target).await?;
    require_tmux_success(
        identity,
        &[
            "kill-session".into(),
            "-t".into(),
            identity.session_id.clone(),
        ],
    )
    .await
}

/// Sends a signal to a process group. Only meaningful on Unix hosts; the
/// tmux/agent lifecycle this models is itself Unix-only, so the fallback is a
/// no-op that lets the caller's verification loop report the real state.
#[cfg(unix)]
fn signal_process_group(pgid: i64, signal: i32) {
    unsafe {
        libc::kill(-(pgid as i32), signal);
    }
}

#[cfg(not(unix))]
fn signal_process_group(_pgid: i64, _signal: i32) {}

pub fn process_group_id(pid: i64) -> Option<i64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    // Derive the process group from /proc, which works on every Linux host and
    // avoids a libc call that is unavailable on non-unix build targets.
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let tail = stat
        .rsplit_once(')')?
        .1
        .split_whitespace()
        .collect::<Vec<_>>();
    // After the comm field: state(3) ppid(4) pgrp(5).
    tail.get(2).and_then(|v| v.parse::<i64>().ok())
}

pub fn process_start_ms(pid: i64) -> Option<i64> {
    let info = read_proc(pid)?;
    Some(proc_start_ms(&info, boot_time_secs()))
}

pub fn is_zombie_process(pid: i64) -> bool {
    read_proc(pid).map(|p| p.state == 'Z').unwrap_or(false)
}

pub async fn stop_agent_process_in_pane(target: &VerifiedTmuxTarget) -> Result<(), AppError> {
    let identity = &target.tmux;
    assert_socket_in_inventory(&identity.socket_path)?;
    let inspected =
        read_tmux_pane_in_session(identity, &["#{pane_current_path}", "#{pane_pid}"]).await;
    let (Some(cwd), Some(pane_pid)) = (
        inspected.as_ref().and_then(|v| v.first()).cloned(),
        inspected
            .as_ref()
            .and_then(|v| v.get(1))
            .and_then(|v| v.trim().parse::<i64>().ok()),
    ) else {
        return Err(AppError::new(
            409,
            "TMUX_PANE_GENERATION_MISMATCH",
            "The selected tmux pane changed; reopen it from the session list.",
        ));
    };
    if !Path::new(&cwd).is_absolute() || pane_pid <= 1 {
        return Err(AppError::new(
            409,
            "TMUX_PANE_GENERATION_MISMATCH",
            "The selected tmux pane changed; reopen it from the session list.",
        ));
    }
    let shell = std::env::var("SHELL")
        .ok()
        .filter(|s| Path::new(s).is_absolute())
        .unwrap_or_else(|| "/bin/sh".into());
    if pane_pid == target.process.pid {
        require_tmux_success(
            identity,
            &[
                "respawn-pane".into(),
                "-k".into(),
                "-t".into(),
                identity.pane_id.clone(),
                "-c".into(),
                cwd,
                shell,
            ],
        )
        .await?;
    } else {
        let agent_group = process_group_id(target.process.pid).ok_or_else(|| {
            AppError::new(409, "TMUX_PROCESS_GENERATION_MISMATCH", "The tmux pane now belongs to a different agent process. Reopen it from the session list.")
        })?;
        let pane_group = process_group_id(pane_pid);
        if pane_group == Some(agent_group) {
            require_tmux_success(
                identity,
                &[
                    "respawn-pane".into(),
                    "-k".into(),
                    "-t".into(),
                    identity.pane_id.clone(),
                    "-c".into(),
                    cwd,
                    shell,
                ],
            )
            .await?;
        } else {
            let still_verified = || {
                process_start_ms(target.process.pid) == Some(target.process.started_at_ms)
                    && !is_zombie_process(target.process.pid)
            };
            if !still_verified() {
                return Err(AppError::new(409, "TMUX_PROCESS_GENERATION_MISMATCH", "The tmux pane now belongs to a different agent process. Reopen it from the session list."));
            }
            #[cfg(unix)]
            signal_process_group(agent_group, libc::SIGTERM);
            #[cfg(not(unix))]
            signal_process_group(agent_group, 15);
            let mut exited = false;
            for _ in 0..30 {
                tokio::time::sleep(Duration::from_millis(100)).await;
                if !still_verified() {
                    exited = true;
                    break;
                }
            }
            if !exited {
                assert_socket_in_inventory(&identity.socket_path)?;
                #[cfg(unix)]
                signal_process_group(agent_group, libc::SIGKILL);
                #[cfg(not(unix))]
                signal_process_group(agent_group, 9);
                for _ in 0..20 {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    if !still_verified() {
                        exited = true;
                        break;
                    }
                }
            }
            if !exited {
                return Err(AppError::new(
                    409,
                    "AGENT_PROCESS_STILL_RUNNING",
                    "The agent process ignored SIGTERM and SIGKILL; terminate the pane instead.",
                ));
            }
        }
    }
    for option in PANE_TAG_OPTIONS {
        let _ = require_tmux_success(
            identity,
            &[
                "set-option".into(),
                "-p".into(),
                "-t".into(),
                identity.pane_id.clone(),
                option.into(),
                String::new(),
            ],
        )
        .await;
    }
    Ok(())
}

pub fn normalize_session_alias(raw: Option<&Value>) -> Result<Option<String>, AppError> {
    let Some(raw) = raw else { return Ok(None) };
    if raw.is_null() {
        return Ok(None);
    }
    let Some(text) = raw.as_str() else {
        return Err(AppError::new(
            400,
            "INVALID_SESSION_ALIAS",
            "Alias must be a string or null.",
        ));
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > 60 || trimmed.chars().any(|c| c.is_control()) {
        return Err(AppError::new(
            400,
            "INVALID_SESSION_ALIAS",
            "Alias must be 1–60 printable characters without line breaks.",
        ));
    }
    Ok(Some(trimmed.to_string()))
}

pub async fn set_tmux_pane_alias(
    target: &VerifiedTmuxTarget,
    raw_alias: Option<&Value>,
    sync_session_name: bool,
) -> Result<Value, AppError> {
    let alias = normalize_session_alias(raw_alias)?;
    let identity = &target.tmux;
    assert_tmux_pane_identity(identity).await?;
    let Some(alias) = alias else {
        require_tmux_success(
            identity,
            &[
                "set-option".into(),
                "-p".into(),
                "-u".into(),
                "-t".into(),
                identity.pane_id.clone(),
                DEFAULT_PANE_ALIAS_OPTION.into(),
            ],
        )
        .await?;
        return Ok(
            json!({ "alias": Value::Null, "tmuxSessionRenamed": false, "syncSkippedReason": Value::Null }),
        );
    };
    require_tmux_success(
        identity,
        &[
            "set-option".into(),
            "-p".into(),
            "-t".into(),
            identity.pane_id.clone(),
            DEFAULT_PANE_ALIAS_OPTION.into(),
            alias.clone(),
        ],
    )
    .await?;
    if !sync_session_name {
        return Ok(
            json!({ "alias": alias, "tmuxSessionRenamed": false, "syncSkippedReason": Value::Null }),
        );
    }
    if alias.contains(':') || alias.contains('.') {
        return Ok(
            json!({ "alias": alias, "tmuxSessionRenamed": false, "syncSkippedReason": "invalid_tmux_name" }),
        );
    }
    let listed = run_tmux(
        &[
            "-S".into(),
            identity.socket_path.clone(),
            "list-panes".into(),
            "-s".into(),
            "-t".into(),
            identity.session_id.clone(),
            "-F".into(),
            "#{pane_id}".into(),
        ],
        None,
    )
    .await
    .map_err(|_| {
        AppError::new(
            503,
            "TMUX_UNAVAILABLE",
            "tmux is not installed on this host, so there are no agent sessions to take over.",
        )
    })?;
    if listed.code != 0 {
        return Ok(
            json!({ "alias": alias, "tmuxSessionRenamed": false, "syncSkippedReason": "rename_failed" }),
        );
    }
    let others = listed
        .output
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && *l != identity.pane_id)
        .count();
    if others > 0 {
        return Ok(
            json!({ "alias": alias, "tmuxSessionRenamed": false, "syncSkippedReason": "multi_pane" }),
        );
    }
    let renamed = run_tmux(
        &[
            "-S".into(),
            identity.socket_path.clone(),
            "rename-session".into(),
            "-t".into(),
            identity.session_id.clone(),
            alias.clone(),
        ],
        None,
    )
    .await
    .map_err(|_| {
        AppError::new(
            503,
            "TMUX_UNAVAILABLE",
            "tmux is not installed on this host, so there are no agent sessions to take over.",
        )
    })?;
    if renamed.code == 0 {
        Ok(json!({ "alias": alias, "tmuxSessionRenamed": true, "syncSkippedReason": Value::Null }))
    } else {
        let reason = if renamed
            .output
            .to_ascii_lowercase()
            .contains("duplicate session")
        {
            "duplicate_session_name"
        } else {
            "rename_failed"
        };
        Ok(json!({ "alias": alias, "tmuxSessionRenamed": false, "syncSkippedReason": reason }))
    }
}

// ---------------------------------------------------------------------------
// Git branch
// ---------------------------------------------------------------------------

pub fn read_git_branch(cwd: Option<&str>) -> String {
    let Some(cwd) = cwd else { return String::new() };
    if !Path::new(cwd).is_absolute() {
        return String::new();
    }
    let mut current = PathBuf::from(cwd);
    let mut git_dir: Option<PathBuf> = None;
    for _ in 0..16 {
        let candidate = current.join(".git");
        if let Ok(meta) = fs::metadata(&candidate) {
            if meta.is_dir() {
                git_dir = Some(candidate);
                break;
            }
            if meta.is_file() {
                if let Ok(content) = fs::read_to_string(&candidate) {
                    if let Some(line) = content
                        .lines()
                        .find(|l| l.trim_start().starts_with("gitdir:"))
                    {
                        let path = line.trim_start().trim_start_matches("gitdir:").trim();
                        let resolved = if Path::new(path).is_absolute() {
                            PathBuf::from(path)
                        } else {
                            current.join(path)
                        };
                        git_dir = Some(resolved);
                        break;
                    }
                }
            }
        }
        match current.parent() {
            Some(parent) if parent != current => current = parent.to_path_buf(),
            _ => break,
        }
    }
    let Some(git_dir) = git_dir else {
        return String::new();
    };
    let Ok(head) = fs::read_to_string(git_dir.join("HEAD")) else {
        return String::new();
    };
    let head = head.trim();
    if head.is_empty() {
        return String::new();
    }
    if let Some(reference) = head.strip_prefix("ref: ") {
        let reference = reference.trim();
        if let Some(branch) = reference.strip_prefix("refs/heads/") {
            return branch.to_string();
        }
        return reference
            .rsplit('/')
            .next()
            .unwrap_or(reference)
            .to_string();
    }
    let is_hash =
        head.len() >= 7 && head.len() <= 40 && head.chars().all(|c| c.is_ascii_hexdigit());
    if is_hash {
        return format!("@{}", &head[..7]);
    }
    String::new()
}

// ---------------------------------------------------------------------------
// Interactive prompt parsing
// ---------------------------------------------------------------------------

fn parse_prompt_options(screen: &str) -> (Vec<Value>, Vec<i64>, Option<i64>, bool) {
    let clean = strip_ansi_sequences(screen);
    let lines: Vec<String> = clean
        .split('\n')
        .map(|l| l.trim_end().to_string())
        .collect();
    let mut options: Vec<(i64, String, bool)> = Vec::new();
    let mut current_section_start = lines.len().saturating_sub(28);
    // Look at the last 28 non-empty lines for numbered options.
    let non_empty: Vec<(usize, &String)> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .collect();
    if non_empty.len() > 28 {
        current_section_start = non_empty[non_empty.len() - 28].0;
    }
    for (idx, line) in lines.iter().enumerate() {
        if idx < current_section_start {
            continue;
        }
        let trimmed = line.trim_start();
        let mut rest = trimmed;
        rest = rest
            .strip_prefix('│')
            .or_else(|| rest.strip_prefix('|'))
            .unwrap_or(rest)
            .trim_start();
        let mut is_selected = false;
        if let Some(r) = rest.strip_prefix(['❯', '›', '>', '▶', '➜']) {
            is_selected = true;
            rest = r.trim_start();
        }
        // Optional status glyph before the number.
        rest = rest
            .strip_prefix(['●', '◉', '○'])
            .unwrap_or(rest)
            .trim_start();
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            continue;
        }
        let after_number = &rest[digits.len()..];
        let after = after_number
            .strip_prefix('.')
            .or_else(|| after_number.strip_prefix(')'));
        let Some(after) = after else { continue };
        if !after.starts_with(' ') && !after.starts_with('\t') {
            continue;
        }
        let label = after.trim().to_string();
        if label.is_empty() {
            continue;
        }
        let Some(number) = digits.parse::<i64>().ok() else {
            continue;
        };
        if number <= 0 || number > 64 {
            continue;
        }
        // Skip duplicates (same number re-rendered)
        if number != options.len() as i64 + 1 {
            return (vec![], vec![], None, false);
        }
        options.push((number, label, is_selected));
    }
    let multi = options.iter().any(|(_, label, _)| {
        label.contains("[ ]")
            || label.contains("[x]")
            || label.contains("[X]")
            || label.contains('☐')
            || label.contains('☑')
    });
    let mut checked = Vec::new();
    let mut custom_number = None;
    let mut out = Vec::new();
    for (number, label, _is_sel) in &options {
        let mut display = label.clone();
        let lower = display.to_ascii_lowercase();
        if lower.contains("type something")
            || lower.contains("other")
            || lower.contains("custom")
            || lower.contains("enter your own")
        {
            custom_number = Some(*number);
        }
        if display.contains("[x]")
            || display.contains("[X]")
            || display.contains('✓')
            || display.contains('☑')
        {
            checked.push(*number);
            display = display
                .replace("[x]", "")
                .replace("[X]", "")
                .replace(['✓', '☑'], "")
                .trim()
                .to_string();
        } else if display.contains("[ ]") || display.contains('☐') {
            display = display
                .replace("[ ]", "")
                .replace('☐', "")
                .trim()
                .to_string();
        }
        if display.is_empty() {
            display = label.clone();
        }
        out.push(json!({ "label": display }));
    }
    (out, checked, custom_number, multi)
}

fn prompt_id_for(screen: &str) -> String {
    let digest = Sha256::digest(screen.trim().as_bytes());
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Parses the interactive menu currently visible on the captured screen.
pub fn parse_interactive_prompt(screen: &str) -> Option<Value> {
    let clean = strip_ansi_sequences(screen);
    let (options, checked, custom_number, multi_select) = parse_prompt_options(screen);
    if options.len() < 2 {
        // Yes/no prompts on the last lines.
        let lower = clean.to_ascii_lowercase();
        if lower.contains("(y/n)") || lower.contains("[y/n]") || lower.contains("yes/no") {
            let lines: Vec<&str> = clean
                .lines()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
                .collect();
            let question = lines
                .iter()
                .rev()
                .nth(1)
                .copied()
                .unwrap_or("Confirm?")
                .to_string();
            let id = prompt_id_for(screen);
            let body = lines.last().map(|s| s.to_string());
            return Some(json!({
                "id": id,
                "kind": "approval",
                "title": "Approval required",
                "question": question,
                "body": body,
                "options": [{ "label": "Yes" }, { "label": "No" }],
                "multiSelect": false,
                "checkedChoiceNumbers": [],
                "customOptionNumber": null
            }));
        }
        return None;
    }
    let lower = clean.to_ascii_lowercase();
    let kind = if lower.contains("review your answers")
        || lower.contains("review and submit")
        || lower.contains("submit answers")
    {
        "review"
    } else if lower.contains("plan mode")
        || lower.contains("ready to code")
        || lower.contains("would you like to proceed")
        || (lower.contains("plan") && lower.contains("auto-accept"))
    {
        "plan"
    } else if lower.contains("do you want to proceed")
        || lower.contains("allow")
        || lower.contains("permission")
        || lower.contains("approve")
    {
        "approval"
    } else {
        "question"
    };
    let lines: Vec<&str> = clean
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    let title = match kind {
        "review" => "Review your answers",
        "plan" => "Plan confirmation",
        "approval" => "Approval required",
        _ => "Question",
    };
    // Question: nearest non-option line above the first option.
    let mut question = String::new();
    for line in lines.iter().rev() {
        let t = line.trim();
        if t.starts_with('❯')
            || t.starts_with('›')
            || t.chars()
                .next()
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false)
        {
            continue;
        }
        if t.starts_with('│') || t.starts_with('╭') || t.starts_with('╰') || t.starts_with('─')
        {
            continue;
        }
        question = t
            .trim_start_matches(['?', '⏺', '✻', '●'])
            .trim()
            .to_string();
        if !question.is_empty() {
            break;
        }
    }
    if question.is_empty() {
        question = title.to_string();
    }
    let body = if kind == "review" {
        Some(clean.clone())
    } else {
        None
    };
    let id = prompt_id_for(screen);
    Some(json!({
        "id": id,
        "kind": kind,
        "title": title,
        "question": question,
        "body": body,
        "options": options,
        "multiSelect": multi_select,
        "checkedChoiceNumbers": checked,
        "customOptionNumber": custom_number,
    }))
}

pub fn looks_like_unrecognized_prompt(screen: &str) -> bool {
    looks_like_interactive_prompt(screen)
}

pub mod approval;

// Session activity from the bound transcript
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct SessionActivity {
    pub activity: Option<String>,
    pub terminal_outcome: Option<String>,
    pub background_tasks: Option<i64>,
}

pub fn resolve_session_activity(target: &VerifiedTmuxTarget) -> (Option<String>, SessionActivity) {
    let Some(path) = &target.transcript_path else {
        return (None, SessionActivity::default());
    };
    if !Path::new(path).is_file() {
        return (None, SessionActivity::default());
    }
    let messages = load_session_messages(path);
    let app_session_id = Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_string());
    let activity = analyze_activity(&messages);
    (app_session_id, activity)
}

pub fn analyze_activity(messages: &[NormalizedMessage]) -> SessionActivity {
    // Walk messages from the end to determine whether the agent is mid-turn.
    let mut waiting_tool_result = false;
    let mut last_role = "";
    let mut last_kind = "";
    for msg in messages.iter().rev() {
        match msg.kind.as_str() {
            "tool_use" => {
                if msg.tool_result.is_none() {
                    waiting_tool_result = true;
                    last_role = "assistant";
                    last_kind = "tool_use";
                    break;
                }
            }
            "text" => {
                last_role = if msg.role == "user" {
                    "user"
                } else {
                    "assistant"
                };
                last_kind = "text";
                break;
            }
            "thinking" => {
                last_role = "assistant";
                last_kind = "thinking";
                break;
            }
            "error" => {
                return SessionActivity {
                    activity: Some("waiting_user".into()),
                    terminal_outcome: Some("failed".into()),
                    background_tasks: Some(0),
                };
            }
            _ => {}
        }
    }
    let activity = if waiting_tool_result {
        Some("running".to_string())
    } else if last_role == "user" {
        Some("asking_user".to_string())
    } else if last_role == "assistant" {
        Some("waiting_user".to_string())
    } else {
        None
    };
    let outcome = if last_role == "assistant" && last_kind == "text" {
        Some("reply_ready".to_string())
    } else {
        None
    };
    SessionActivity {
        activity,
        terminal_outcome: outcome,
        background_tasks: Some(0),
    }
}

pub fn background_wait_count(pending_prompt: bool, activity: &SessionActivity) -> i64 {
    if pending_prompt
        || activity.activity.as_deref() != Some("waiting_user")
        || activity.terminal_outcome.as_deref() == Some("failed")
    {
        return 0;
    }
    let count = activity.background_tasks.unwrap_or(0);
    if count > 0 {
        count
    } else {
        0
    }
}

pub fn map_session_status(
    pending_prompt: bool,
    activity: &SessionActivity,
    background_tasks: i64,
) -> &'static str {
    if pending_prompt {
        return "WAIT";
    }
    if background_tasks > 0 {
        return "RUN";
    }
    match activity.activity.as_deref() {
        Some("running") => "RUN",
        Some("asking_user") => "WAIT",
        Some("waiting_user") if activity.terminal_outcome.as_deref() == Some("failed") => "ERROR",
        _ => "READY",
    }
}

// ---------------------------------------------------------------------------
// Claude model catalog cache
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct ClaudeModelCache {
    inner: Mutex<ModelCacheInner>,
}

#[derive(Default)]
struct ModelCacheInner {
    catalog: Option<Value>,
    fetched_at_ms: i64,
}

impl ClaudeModelCache {
    pub fn snapshot(&self) -> Value {
        let guard = self.inner.lock().unwrap();
        guard
            .catalog
            .clone()
            .unwrap_or_else(|| json!({ "source": "fallback", "claudeVersion": null, "fetchedAt": null, "models": [] }))
    }

    pub fn store(&self, catalog: Value) {
        let mut guard = self.inner.lock().unwrap();
        guard.catalog = Some(catalog);
        guard.fetched_at_ms = now_ms();
    }

    pub fn is_stale(&self) -> bool {
        let guard = self.inner.lock().unwrap();
        match &guard.catalog {
            None => true,
            Some(_) => now_ms() - guard.fetched_at_ms > 5 * 60 * 1000,
        }
    }

    /// Marks the cache for refresh when a transcript names a model the cached
    /// catalog does not list. Mirrors the original `noteObservedModel`: reading
    /// a transcript never starts Claude Code on its own, so an uncached catalog
    /// stays untouched, and only `claude-*` values trigger a refresh.
    pub fn note_observed_model(&self, model: &str) {
        let mut guard = self.inner.lock().unwrap();
        let Some(catalog) = &guard.catalog else {
            return;
        };
        let value = model.trim();
        if !value.starts_with("claude-") || !is_claude_model_value(value) {
            return;
        }
        let listed = catalog
            .get("models")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter().any(|m| {
                    m.get("value").and_then(|v| v.as_str()) == Some(value)
                        || m.get("resolvedModel").and_then(|v| v.as_str()) == Some(value)
                })
            })
            .unwrap_or(false);
        if !listed {
            guard.fetched_at_ms = 0;
        }
    }
}

pub fn allowed_model_values(catalog: &Value) -> HashSet<String> {
    let source = catalog
        .get("source")
        .and_then(|v| v.as_str())
        .unwrap_or("fallback");
    if source == "claude" {
        catalog
            .get("models")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| {
                        m.get("value")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string())
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        HashSet::new()
    }
}

#[test]
fn model_identifiers_and_expiry() {
    for model in ["team/model-v1:fast", "sonnet[1m]", "provider:model"] {
        assert!(is_claude_model_value(model));
    }
    for model in ["-x", "a//b", "a/../b", "/model", "a b", "a\nb", "a;cmd"] {
        assert!(!is_claude_model_value(model));
    }
    let cache = ClaudeModelCache::default();
    assert!(allowed_model_values(&cache.snapshot()).is_empty());
    cache.store(json!({"source":"claude","models":[{"value":"team/model"}]}));
    assert!(!cache.is_stale());
    cache.inner.lock().unwrap().fetched_at_ms -= 301000;
    assert!(cache.is_stale());
}

pub fn is_claude_model_value(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphanumeric())
        || value.len() > 256
        || value.split('/').any(|part| matches!(part, "" | "." | ".."))
    {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '[' | ']' | '-' | '/' | ':'))
}

// In plan mode Claude can promote the "haiku" alias to Sonnet even for
// third-party gateways. Pass the explicitly configured model ID instead.
pub fn claude_gateway_model(alias: &str) -> Option<String> {
    if !matches!(alias, "haiku" | "sonnet" | "opus") {
        return None;
    }
    let key = format!("ANTHROPIC_DEFAULT_{}_MODEL", alias.to_ascii_uppercase());
    std::env::var(&key)
        .ok()
        .or_else(|| {
            let dir = std::env::var_os("CLAUDE_CONFIG_DIR")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| crate::config::home_dir().join(".claude"));
            let settings: Value =
                serde_json::from_reader(fs::File::open(dir.join("settings.json")).ok()?).ok()?;
            settings["env"][&key].as_str().map(str::to_owned)
        })
        .filter(|id| is_claude_model_value(id))
}

fn claude_efforts(entry: &serde_json::Map<String, Value>) -> Option<Vec<&str>> {
    if entry.get("supportsEffort").and_then(Value::as_bool) == Some(false) {
        Some(Vec::new())
    } else {
        entry
            .get("supportedEffortLevels")
            .or_else(|| entry.get("efforts"))
            .and_then(|v| v.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|e| e.as_str())
                    .filter(|s| matches!(*s, "low" | "medium" | "high" | "xhigh" | "max" | "ultra"))
                    .collect::<Vec<_>>()
            })
    }
}

#[test]
fn custom_models_without_optional_effort_metadata() {
    let custom = json!({"value":"team/model"});
    assert_eq!(claude_efforts(custom.as_object().unwrap()), None);
    let explicit = json!({"supportedEffortLevels":["high","ultra","other"]});
    assert_eq!(
        claude_efforts(explicit.as_object().unwrap()),
        Some(vec!["high", "ultra"])
    );
    let disabled = json!({"supportsEffort":false,"supportedEffortLevels":["high"]});
    assert_eq!(claude_efforts(disabled.as_object().unwrap()), Some(vec![]));
}

/// Asks the `claude` binary on PATH for its model list through the headless
/// control protocol. Returns None when unavailable or malformed.
pub async fn probe_claude_models() -> Option<Value> {
    let mut cmd = tokio::process::Command::from(crate::provider_cli::resolve("claude")?.command());
    cmd.args(CLAUDE_MODEL_ARGS)
        .current_dir(std::env::temp_dir());
    read_claude_models(cmd, true).await
}

pub(crate) const CLAUDE_MODEL_ARGS: &[&str] = &[
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--no-session-persistence",
    "--strict-mcp-config",
    "--settings",
    "{\"disableAllHooks\":true}",
];

pub(crate) async fn read_claude_models(
    mut cmd: tokio::process::Command,
    local: bool,
) -> Option<Value> {
    let request_id = format!("jmux-models-{}", uuid::Uuid::new_v4());
    let mut child = cmd
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        let request = json!({ "type": "control_request", "request_id": request_id, "request": { "subtype": "initialize" } });
        let _ = stdin.write_all(format!("{request}\n").as_bytes()).await;
    }
    let timeout = Duration::from_secs(if local { 15 } else { 25 });
    let result = tokio::time::timeout(timeout, async {
        use tokio::io::{AsyncBufReadExt, BufReader};
        let stdout = child.stdout.take()?;
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        let mut received = 0usize;
        loop {
            line.clear();
            let n = reader.read_line(&mut line).await.ok()?;
            if n == 0 {
                return None;
            }
            received += n;
            if received > 4 * 1024 * 1024 {
                return None;
            }
            let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            if value.get("type").and_then(|v| v.as_str()) != Some("control_response") {
                continue;
            }
            let response = value.get("response")?;
            if response.get("request_id").and_then(|v| v.as_str()) != Some(request_id.as_str()) {
                continue;
            }
            if response.get("subtype").and_then(|v| v.as_str()) != Some("success") {
                return None;
            }
            let body = response.get("response")?;
            let raw_models = body.get("models")?.as_array()?;
            let mut models = Vec::new();
            let mut seen = HashSet::new();
            for item in raw_models {
                if models.len() >= 1024 {
                    break;
                }
                let Some(entry) = item.as_object() else {
                    continue;
                };
                let value = entry
                    .get("value")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if !is_claude_model_value(&value) || !seen.insert(value.clone()) {
                    continue;
                }
                let resolved = entry
                    .get("resolvedModel")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let resolved = if is_claude_model_value(&resolved) {
                    resolved
                } else {
                    String::new()
                };
                let display_name = {
                    let raw = entry
                        .get("displayName")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim();
                    let label = if raw.is_empty() {
                        value.clone()
                    } else {
                        raw.to_string()
                    };
                    label.chars().take(80).collect::<String>()
                };
                let description: String = entry
                    .get("description")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .chars()
                    .take(200)
                    .collect();
                let efforts = claude_efforts(entry);
                models.push(json!({
                    "value": value,
                    "gatewayModel": local.then(|| claude_gateway_model(&value)).flatten(),
                    "resolvedModel": resolved,
                    "efforts":efforts,
                    "displayName": display_name,
                    "description": description,
                    "overflow": entry.get("overflow").and_then(|v| v.as_bool()).unwrap_or(false),
                }));
            }
            if models.is_empty() {
                return None;
            }
            let version = body
                .get("claude_code_version")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let version = if !version.is_empty()
                && version.len() <= 40
                && version
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
            {
                Some(version)
            } else {
                None
            };
            return Some(json!({
                "source": "claude",
                "claudeVersion": version,
                "fetchedAt": crate::util::iso_from_ms(now_ms()),
                "models": models,
            }));
        }
    })
    .await;
    let _ = child.kill().await;
    result.ok().flatten()
}

#[cfg(all(test, target_os = "linux"))]
mod isolated;
