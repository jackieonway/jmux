//! 明确启动的本机只读来源。只有此命令创建的 ConPTY 输出可以进入镜像。
//! HTTP 侧没有输入句柄，不通过 Sessions 占用专用终端名额。
mod mapping;
use crate::{cli::ParsedArgs, conpty, db::Db, provider_cli, util::now_ms, workspace::windows};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    io::{self, Write},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::{Arc, Mutex},
    thread,
};
use uuid::Uuid;
use windows_sys::Win32::{
    Foundation::{FILETIME, HANDLE},
    System::{Console::*, Threading::*},
};

pub fn enabled() -> bool {
    std::env::var_os("JMUX_MIRROR_READ").is_some_and(|v| v == "1")
}

fn stamp(pid: u32) -> Option<u64> {
    // SAFETY: 查询本次登记的进程代次，只请求查询和等待权限。
    unsafe {
        let handle = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        );
        if handle.is_null() {
            return None;
        }
        let process = OwnedHandle::from_raw_handle(handle);
        let [mut created, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
        if GetProcessTimes(handle, &mut created, &mut exit, &mut kernel, &mut user) == 0
            || conpty::exited(&process, 0).ok()?
        {
            return None;
        }
        Some((created.dwHighDateTime as u64) << 32 | created.dwLowDateTime as u64)
    }
}

#[derive(Serialize, Deserialize)]
struct Source {
    id: String,
    generation: String,
    provider: String,
    cwd: String,
    owner: i64,
    pid: u32,
    created: u64,
    started: i64,
}
impl Source {
    fn name(&self, db: &Db) -> Option<String> {
        let mut scope = Sha256::new();
        scope.update(db.mirror_database()?.as_bytes());
        scope.update([0]);
        scope.update(serde_json::to_vec(self).ok()?);
        Some(format!(r"Local\JMux.Mirror.{:x}", scope.finalize()))
    }
    fn key(&self) -> String {
        format!("mirror:{}:{}", self.owner, self.id)
    }
    fn row(&self) -> Value {
        json!({"source":"windows","id":self.id,"provider":self.provider,
            "title":format!("{} · {}",self.provider,&self.id[..8]),"projectPath":self.cwd,
            "generation":{"pid":self.pid,"startedAtMs":self.started,"epoch":self.generation},
            "status":"running","transcript":"unavailable","transcriptAvailable":false})
    }
    fn live(&self) -> bool {
        stamp(self.pid) == Some(self.created)
    }
}

fn registration(db: &Db, owner: i64, id: &str) -> Option<Source> {
    if !enabled() || Uuid::parse_str(id).is_err() {
        return None;
    }
    let source: Source =
        serde_json::from_str(&db.get_config(&format!("mirror:{owner}:{id}"))?).ok()?;
    (source.owner == owner
        && source.id == id
        && Uuid::parse_str(&source.generation).is_ok()
        && matches!(source.provider.as_str(), "codex" | "claude")
        && source.live())
    .then_some(source)
}

pub fn row(db: &Db, owner: i64, id: &str) -> Option<Value> {
    let source = registration(db, owner, id)?;
    mapping::Mapping::open(&source.name(db)?, false).ok()?;
    Some(source.row())
}

pub fn list(db: &Db, owner: i64) -> io::Result<Vec<Value>> {
    let rows = db
        .config_values_with_prefix(&format!("mirror:{owner}:"))
        .map_err(|_| io::ErrorKind::Other)?;
    Ok(rows
        .iter()
        .filter_map(|s| {
            let source: Source = serde_json::from_str(s).ok()?;
            row(db, owner, &source.id)
        })
        .collect())
}

pub fn snapshot(db: &Db, owner: i64, id: &str, generation: &Value) -> Option<String> {
    let source = registration(db, owner, id)?;
    if &source.row()["generation"] != generation {
        return None;
    }
    let output = mapping::snapshot(&source.name(db)?)?;
    let fresh = registration(db, owner, id)?;
    (&fresh.row()["generation"] == generation).then_some(output)
}

struct ConsoleMode(HANDLE, u32);
impl ConsoleMode {
    fn set(h: HANDLE, add: u32, remove: u32) -> io::Result<Self> {
        let mut mode = 0;
        // SAFETY: 只借用当前本机命令的控制台，退出前恢复原模式。
        if unsafe {
            GetConsoleMode(h, &mut mode) == 0 || SetConsoleMode(h, mode & !remove | add) == 0
        } {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(h, mode))
    }
    fn size(&self) -> Option<(i16, i16)> {
        let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
        // SAFETY: 只有本机窗口决定源端尺寸，网页不参与。
        if unsafe { GetConsoleScreenBufferInfo(self.0, &mut info) } == 0 {
            return None;
        }
        let r = info.srWindow;
        Some((
            (r.Right - r.Left + 1).clamp(10, 500),
            (r.Bottom - r.Top + 1).clamp(3, 200),
        ))
    }
}
impl Drop for ConsoleMode {
    fn drop(&mut self) {
        // SAFETY: 本机标准流在此命令退出前有效。
        unsafe {
            SetConsoleMode(self.0, self.1);
        }
    }
}

struct Registration<'a>(&'a Db, Source, String);
impl Drop for Registration<'_> {
    fn drop(&mut self) {
        self.0.remove_mirror(self.1.owner, &self.1.id, &self.2);
    }
}
fn start(db: &Db, user: i64, cli: &str) -> io::Result<()> {
    let root = windows::workspaces()
        .and_then(|r| r.select(None))
        .ok_or(io::ErrorKind::PermissionDenied)?;
    let program = provider_cli::resolve(cli).ok_or(io::ErrorKind::NotFound)?;
    let pid = std::process::id();
    let source = Source {
        id: Uuid::new_v4().to_string(),
        generation: Uuid::new_v4().to_string(),
        provider: cli.into(),
        cwd: root
            .path
            .to_str()
            .ok_or(io::ErrorKind::InvalidInput)?
            .into(),
        owner: user,
        pid,
        created: stamp(pid).ok_or(io::ErrorKind::NotFound)?,
        started: now_ms(),
    };
    let view = mapping::Publisher::new(&source.name(db).ok_or(io::ErrorKind::InvalidInput)?)?;
    let key = source.key();
    let raw = serde_json::to_string(&source)?;
    let args = provider_cli::arguments(cli, Uuid::new_v4(), "default", "", "", "")?;
    println!(
        "正在发布只读镜像。可在另一个本机控制台执行 jmux mirror remove {}",
        source.id
    );
    let _input = ConsoleMode::set(
        io::stdin().as_raw_handle(),
        ENABLE_VIRTUAL_TERMINAL_INPUT,
        ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT,
    )?;
    let output = ConsoleMode::set(
        io::stdout().as_raw_handle(),
        ENABLE_VIRTUAL_TERMINAL_PROCESSING,
        0,
    )?;
    let replay = Arc::new(Mutex::new(Some(VecDeque::<u8>::new())));
    let ring = replay.clone();
    let mut pending = vec![];
    let mut child = conpty::spawn(&program, &args, &root.path, move |bytes| {
        // 控制台仅接收完整 UTF-8，保留被分割的多字节尾部。
        pending.extend_from_slice(bytes);
        let n = match std::str::from_utf8(&pending) {
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            _ => pending.len(),
        };
        let text = String::from_utf8_lossy(&pending[..n]);
        let _ = io::stdout().write_all(text.as_bytes());
        let _ = io::stdout().flush();
        if let Some(data) = &mut *ring.lock().unwrap() {
            data.extend(text.as_bytes());
            let cut = data.len().saturating_sub(mapping::LIMIT);
            data.drain(..cut);
            while data.front().is_some_and(|c| c & 0xc0 == 0x80) {
                data.pop_front();
            }
        }
        pending.drain(..n);
    })?;
    drop(root);
    thread::Builder::new()
        .name("mirror-local-input".into())
        .spawn(move || {
            let _ = io::copy(&mut io::stdin(), &mut child.input);
        })?;
    db.set_config(&key, &raw);
    if db.get_config(&key).as_ref() != Some(&raw) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let registration = Registration(db, source, raw);
    let mut publishing = Some(view);
    let mut last = None;
    while !conpty::exited(&child.process, 100)? {
        if let Some(size) = output.size() {
            if last != Some(size) {
                child.console.resize(size.0, size.1)?;
                last = Some(size);
            }
        }
        if let Some(view) = &publishing {
            if db.get_config(&key).as_ref() == Some(&registration.2) {
                if let Some(data) = &mut *replay.lock().unwrap() {
                    view.write(data.make_contiguous());
                }
            } else {
                replay.lock().unwrap().take();
                publishing = None;
            }
        }
    }
    Ok(())
}

pub fn command(db: &Db, parsed: &ParsedArgs) -> io::Result<()> {
    let user = db.get_first_user().ok_or(io::ErrorKind::NotFound)?.id;
    match (parsed.subcommand.as_deref(), parsed.target.as_deref()) {
        (Some("remove"), Some(id)) if Uuid::parse_str(id).is_ok() => {
            let raw = db
                .get_config(&format!("mirror:{user}:{id}"))
                .ok_or(io::ErrorKind::NotFound)?;
            if !db.remove_mirror(user, id, &raw) {
                return Err(io::ErrorKind::NotFound.into());
            }
            println!("已撤销镜像，原终端继续运行。");
            Ok(())
        }
        _ if !enabled() => Err(io::ErrorKind::PermissionDenied.into()),
        (Some("start"), Some(cli @ ("codex" | "claude"))) => start(db, user, cli),
        (Some("list"), None) => {
            for row in list(db, user)? {
                println!(
                    "{} · {}",
                    row["id"].as_str().unwrap_or_default(),
                    row["provider"].as_str().unwrap_or_default()
                )
            }
            Ok(())
        }
        _ => Err(io::ErrorKind::InvalidInput.into()),
    }
}

#[cfg(test)]
pub fn rotate_fixture(db: &Db, user: i64, id: &str) -> impl Sized {
    let mut source = registration(db, user, id).unwrap();
    source.generation = Uuid::new_v4().to_string();
    source.pid = std::process::id();
    source.created = stamp(source.pid).unwrap();
    let next = mapping::Publisher::new(&source.name(db).unwrap()).unwrap();
    next.write(b"NEXT-GENERATION");
    db.set_config(&source.key(), &serde_json::to_string(&source).unwrap());
    next
}
