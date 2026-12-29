//! 进程内的 Windows 专用终端。预留和运行中共用一个按用户隔离的表。
use crate::{
    conpty,
    errors::{AppError, TerminalAttachError},
    provider_cli,
    routes::providers::TERMINAL_LIMIT,
    workspace::windows,
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    io::Write,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex, Weak,
    },
    thread,
};
use tokio::sync::watch;
use uuid::Uuid;

pub mod agent;

const REPLAY: usize = 224 * 1024;
type Key = (i64, Uuid);
type Entries = Mutex<HashMap<Key, Option<Arc<Terminal>>>>;
#[derive(Default, Clone)]
pub struct Sessions(
    Arc<Entries>,
    Arc<AtomicBool>,
    Arc<std::sync::OnceLock<agent::Recovery>>,
);

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Launch {
    pub user: i64,
    pub name: String,
    pub cli: String,
    pub root: PathBuf,
    pub cwd: String,
    pub directory_id: String,
    pub prompt: String,
    pub permission: String,
    pub model: String,
    pub effort: String,
}

struct Reservation(Weak<Entries>, Key);
impl Drop for Reservation {
    fn drop(&mut self) {
        if let Some(table) = self.0.upgrade() {
            table.lock().unwrap().remove(&self.1);
        }
    }
}

#[derive(Default)]
struct Replay {
    data: VecDeque<u8>,
    end: u64,
}
impl Replay {
    fn append(&mut self, chunk: &[u8]) {
        self.end += chunk.len() as u64;
        let tail = &chunk[chunk.len().saturating_sub(REPLAY)..];
        let drop = (self.data.len() + tail.len()).saturating_sub(REPLAY);
        self.data.drain(..drop);
        self.data.extend(tail);
        if drop > 0 || chunk.len() > REPLAY {
            while self.data.front().is_some_and(|c| c & 0xc0 == 0x80) {
                self.data.pop_front();
            }
        }
    }
    fn read(&self, cursor: &mut u64) -> Option<Vec<u8>> {
        if *cursor == self.end {
            return None;
        }
        let base = self.end - self.data.len() as u64;
        let start = (*cursor).saturating_sub(base) as usize;
        let n = (self.data.len() - start).min(16384);
        *cursor = base + (start + n) as u64;
        Some(self.data.range(start..start + n).copied().collect())
    }
}

mod claude;
mod codex;

enum Target {
    Local(windows::Directory, Option<codex::Binding>),
    Remote(String, Permit),
}

struct Terminal {
    pid: u32,
    remote: Option<agent::Remote>,
    remote_permission: Option<Permit>,
    claude: Option<claude::Binding>,
    codex: Option<codex::Binding>,
    info: Mutex<Value>,
    replay: Arc<Mutex<Replay>>,
    updated: watch::Sender<()>,
    attached: AtomicBool,
    closed: AtomicBool,
    job: Mutex<Option<std::os::windows::io::OwnedHandle>>,
    input: mpsc::SyncSender<Pending>,
}
impl Terminal {
    fn authorized(&self) -> bool {
        self.remote_permission.as_ref().is_none_or(|check| check())
    }
    fn stop(&self) {
        self.closed.store(true, Ordering::Release);
        self.job.lock().unwrap().take();
        if let Some(remote) = &self.remote {
            remote.wake();
        }
        self.updated.send_replace(());
    }
}

type Permit = Arc<dyn Fn() -> bool + Send + Sync>;
struct Pending {
    active: Weak<()>,
    permitted: Permit,
    data: Value,
}

pub struct Connection {
    terminal: Arc<Terminal>,
    cursor: u64,
    events: watch::Receiver<()>,
    lease: Option<Arc<()>>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.lease.take();
        self.terminal.attached.store(false, Ordering::Release);
    }
}
impl Connection {
    pub async fn read(&mut self) -> Option<Vec<u8>> {
        loop {
            if self.terminal.closed.load(Ordering::Acquire) || !self.terminal.authorized() {
                return None;
            }
            if let Some(bytes) = self.terminal.replay.lock().unwrap().read(&mut self.cursor) {
                return Some(bytes);
            }
            self.events.changed().await.ok()?;
        }
    }
    pub fn send(&self, data: Value, permitted: Permit) -> bool {
        if self.terminal.closed.load(Ordering::Acquire) {
            return false;
        }
        if data["type"] == "close" {
            self.terminal.stop();
            return true;
        }
        let sent = self
            .terminal
            .input
            .try_send(Pending {
                active: Arc::downgrade(self.lease.as_ref().unwrap()),
                permitted,
                data,
            })
            .is_ok();
        if sent {
            if let Some(remote) = &self.terminal.remote {
                remote.wake();
            }
        }
        sent
    }
    pub fn rename(&self, title: &str) -> bool {
        let title = title.trim();
        if title.is_empty()
            || title.chars().count() > 64
            || title.chars().any(char::is_control)
            || self.terminal.closed.load(Ordering::Acquire)
        {
            return false;
        }
        if self
            .terminal
            .remote
            .as_ref()
            .is_some_and(|r| !r.rename(title))
        {
            return false;
        }
        self.terminal.info.lock().unwrap()["title"] = json!(title);
        true
    }
}

fn failed() -> AppError {
    AppError::new(
        503,
        "PTY_START_FAILED",
        "无法启动 Windows 终端，请检查控制台和 CLI。",
    )
}

impl Sessions {
    // 快照和冻结新建都在 reserve_id 的同一把锁下完成。不能把启动中的名额当成空清单。
    fn exit_snapshot(&self, freeze: bool) -> Result<Vec<String>, String> {
        let entries = self.0.lock().unwrap();
        if self.1.load(Ordering::Acquire) {
            return Err("正在处理退出，请勿重复操作。".into());
        }
        if entries.values().any(Option::is_none) {
            return Err("有终端正在启动，请稍后重试。".into());
        }
        let mut list: Vec<_> = entries
            .values()
            .flatten()
            .map(|term| {
                let meta = term.info.lock().unwrap();
                format!(
                    "{} · {} · {}",
                    meta["provider"].as_str().unwrap_or(""),
                    meta["title"].as_str().unwrap_or(""),
                    meta["id"].as_str().unwrap_or("")
                )
            })
            .collect();
        list.sort_unstable();
        if freeze {
            self.1.store(true, Ordering::Release);
        }
        Ok(list)
    }

    pub fn exit_list(&self) -> Result<Vec<String>, String> {
        self.exit_snapshot(false)
    }

    fn stop_when(&self, check: impl FnOnce(&[String]) -> Result<(), String>) -> Result<(), String> {
        let list = self.exit_snapshot(true)?;
        if let Err(e) = check(&list) {
            self.1.store(false, Ordering::Release);
            return Err(e);
        }
        for term in self.0.lock().unwrap().values().flatten() {
            term.stop();
        }
        Ok(())
    }

    pub fn finish_reviewed(
        &self,
        expected: &[String],
        apply: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        self.stop_when(|current| {
            if current != expected {
                return Err("终端清单已变化，请取消后重新核对。".into());
            }
            apply()
        })
    }

    pub fn confirm_exit(&self, confirm: impl FnOnce(&[String]) -> bool) -> bool {
        match self.stop_when(|titles| {
            if titles.is_empty() || confirm(titles) {
                Ok(())
            } else {
                Err(String::new())
            }
        }) {
            Ok(()) => true,
            Err(message) => {
                if !message.is_empty() {
                    eprintln!("{message}");
                }
                false
            }
        }
    }

    pub fn empty(&self) -> bool {
        self.0.lock().unwrap().is_empty()
    }

    fn reserve(&self, user: i64) -> Result<Reservation, AppError> {
        self.reserve_id(user, Uuid::new_v4())
    }

    fn reserve_id(&self, user: i64, id: Uuid) -> Result<Reservation, AppError> {
        let mut entries = self.0.lock().unwrap();
        if self.1.load(Ordering::Acquire) {
            return Err(AppError::new(
                409,
                "SERVER_STOPPING",
                "正在确认退出，暂时无法创建终端。",
            ));
        }
        let active = entries.keys().filter(|(owner, _)| *owner == user).count();
        if active >= TERMINAL_LIMIT {
            return Err(AppError::new(409, "PTY_LIMIT_REACHED", "终端数量已达上限")
                .with_extra("active", json!(active))
                .with_extra("limit", json!(TERMINAL_LIMIT)));
        }
        let key = (user, id);
        if entries.contains_key(&key) {
            return Err(failed());
        }
        entries.insert(key, None);
        Ok(Reservation(Arc::downgrade(&self.0), key))
    }

    // 与 reserve 采用相同口径，正在创建以及尚未释放的名额都不可复用。
    pub fn occupied(&self, user: i64) -> usize {
        self.0
            .lock()
            .unwrap()
            .keys()
            .filter(|(owner, _)| *owner == user)
            .count()
    }

    pub fn list(&self, user: i64) -> Vec<Value> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|((owner, _), _)| *owner == user)
            .filter_map(|(_, entry)| entry.as_ref())
            .filter(|term| !term.closed.load(Ordering::Acquire))
            .map(|term| term.info.lock().unwrap().clone())
            .collect()
    }

    pub fn connect(&self, user: i64, id: &str) -> Result<Connection, TerminalAttachError> {
        use TerminalAttachError::*;
        let term = self
            .0
            .lock()
            .unwrap()
            .get(&(user, id.parse().map_err(|_| Gone)?))
            .ok_or(Gone)?
            .clone()
            .ok_or(Unavailable)?;
        if term.closed.load(Ordering::Acquire)
            || !term.authorized()
            || term.codex.as_ref().is_some_and(|binding| !binding.valid())
        {
            return Err(Gone);
        }
        if term.attached.swap(true, Ordering::AcqRel) {
            return Err(Busy);
        }
        Ok(Connection {
            events: term.updated.subscribe(),
            cursor: 0,
            terminal: term,
            lease: Some(Arc::new(())),
        })
    }

    pub fn launch(&self, spec: Launch) -> Result<Value, AppError> {
        self.launch_reserved(self.reserve(spec.user)?, spec)
    }

    fn launch_reserved(&self, slot: Reservation, spec: Launch) -> Result<Value, AppError> {
        let cli = &spec.cli;
        let program = provider_cli::resolve(cli)
            .ok_or_else(|| AppError::new(503, "CLI_NOT_FOUND", "未找到所选 CLI"))?;
        let resolved = (cli == "claude")
            .then(|| crate::tmux::claude_gateway_model(&spec.model))
            .flatten();
        let model = resolved.as_ref().unwrap_or(&spec.model);
        let args = provider_cli::arguments(
            cli,
            (slot.1).1,
            &spec.permission,
            model,
            &spec.effort,
            &spec.prompt,
        )
        .map_err(|_| AppError::bare(400, "启动参数无效"))?;
        program.command_line(&args).map_err(|_| {
            AppError::new(400, "INVALID_PROMPT", "Windows 命令行过长或含有无效字符")
        })?;
        self.start(slot, spec, program, args, None)
    }

    fn start(
        &self,
        slot: Reservation,
        spec: Launch,
        program: provider_cli::Program,
        args: Vec<String>,
        bound: Option<(codex::Binding, windows::Directory)>,
    ) -> Result<Value, AppError> {
        let (binding, dir) = match bound {
            Some((binding, dir)) => (Some(binding), dir),
            None => (
                None,
                windows::recheck(&spec.root, &spec.cwd, &spec.directory_id).ok_or_else(|| {
                    AppError::new(409, "WORKSPACE_CHANGED", "工作目录已改变，请重新选择。")
                })?,
            ),
        };
        if let Some(registry) = self.2.get() {
            return registry.open(self, slot, spec, binding);
        }
        self.spawn_terminal(slot, spec, program, args, Target::Local(dir, binding))
    }

    pub(crate) fn launch_remote(
        &self,
        spec: Launch,
        workspace: String,
        permission: Permit,
        command: impl FnOnce(Uuid) -> Result<(provider_cli::Program, Vec<String>), AppError>,
    ) -> Result<Value, AppError> {
        let slot = self.reserve(spec.user)?;
        let (program, args) = command((slot.1).1)?;
        if !permission() || !crate::capabilities::Capability::Terminal.enabled() {
            return Err(AppError::bare(403, "远程终端授权已改变"));
        }
        self.spawn_terminal(
            slot,
            spec,
            program,
            args,
            Target::Remote(workspace, permission),
        )
    }

    fn spawn_terminal(
        &self,
        slot: Reservation,
        spec: Launch,
        program: provider_cli::Program,
        args: Vec<String>,
        target: Target,
    ) -> Result<Value, AppError> {
        let key = slot.1;
        let local_dir = match &target {
            Target::Local(dir, _) => &dir.path,
            Target::Remote(..) => program.exe.parent().ok_or_else(failed)?,
        };
        let replay = Arc::new(Mutex::new(Replay::default()));
        let updated = watch::channel(()).0;
        let ring = replay.clone();
        let wake = updated.clone();
        let started = std::time::SystemTime::now();
        let child = conpty::spawn(&program, &args, local_dir, move |b| {
            ring.lock().unwrap().append(b);
            wake.send_replace(());
        })
        .map_err(|_| failed())?;
        let (binding, claude, workspace, remote_permission) = match target {
            Target::Local(_, binding) => (
                binding,
                claude::Binding::new(&spec, key.1, &child.process, started),
                None,
                None,
            ),
            Target::Remote(id, check) => (None, None, Some(id), Some(check)),
        };
        let mut info = json!({"id":key.1.to_string(),"provider":spec.cli,"owner":spec.user,"title":spec.name,
            "dedicated":true,"codexThreadId":binding.as_ref().map(|b|&b.id),"cwd":spec.cwd,"permission":spec.permission,"model":spec.model,"effort":spec.effort});
        if let Some(id) = &workspace {
            info["workspaceId"] = json!(id);
        }
        let (tx, rx) = mpsc::sync_channel::<Pending>(32);
        let term = Arc::new(Terminal {
            pid: child.pid,
            remote: None,
            codex: binding,
            claude,
            remote_permission,
            info: Mutex::new(info.clone()),
            replay,
            updated,
            attached: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            job: Mutex::new(Some(child.job)),
            input: tx,
        });
        let mut input = child.input;
        let console = child.console;
        let writer = Arc::downgrade(&term);
        thread::Builder::new()
            .name(format!("conpty-in-{}", child.pid))
            .spawn(move || {
                while let Ok(msg) = rx.recv() {
                    if msg.active.strong_count() == 0
                        || !(msg.permitted)()
                        || !writer.upgrade().is_some_and(|t| t.authorized())
                        || msg.active.strong_count() == 0
                    {
                        continue;
                    }
                    let v = msg.data;
                    let result = match v["type"].as_str() {
                        Some("input") => {
                            input.write_all(v["data"].as_str().unwrap_or_default().as_bytes())
                        }
                        Some("resize") => console.resize(
                            v["cols"].as_i64().unwrap_or(0) as i16,
                            v["rows"].as_i64().unwrap_or(0) as i16,
                        ),
                        _ => continue,
                    };
                    if result.is_err() {
                        if let Some(t) = writer.upgrade() {
                            t.stop();
                        }
                        break;
                    }
                }
            })
            .map_err(|_| failed())?;
        if conpty::exited(&child.process, 100).map_err(|_| failed())? {
            return Err(AppError::new(
                503,
                "PTY_STARTUP_EXIT",
                "终端进程在启动时已退出。",
            ));
        }
        self.0.lock().unwrap().insert(key, Some(term.clone()));
        let weak = Arc::downgrade(&term);
        thread::Builder::new()
            .name(format!("conpty-wait-{}", child.pid))
            .spawn(move || {
                let _ = conpty::exited(&child.process, u32::MAX);
                if let Some(t) = weak.upgrade() {
                    t.stop();
                }
                drop(slot);
            })
            .map_err(|_| failed())?;
        Ok(info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capacity() {
        let sessions = Sessions::default();
        let threads: Vec<_> = (0..40)
            .map(|_| {
                let s = sessions.clone();
                thread::spawn(move || s.reserve(7))
            })
            .collect();
        let slots: Vec<_> = threads
            .into_iter()
            .filter_map(|j| j.join().unwrap().ok())
            .collect();
        assert_eq!(slots.len(), 16);
        assert_eq!(sessions.occupied(7), 16);
        assert_eq!(sessions.occupied(8), 0);
        let e = sessions.reserve(7).err().unwrap();
        assert_eq!(e.status, 409);
        assert_eq!(e.extra["active"], 16);
        assert!(sessions.reserve(8).is_ok());
        drop(slots);
        assert_eq!(sessions.occupied(7), 0);
        assert!(sessions.reserve(7).is_ok());
    }
    #[test]
    fn reviewed_exit_rejects_pending_stale_and_repeated_requests() {
        let sessions = Sessions::default();
        let pending = sessions.reserve(1).unwrap();
        assert!(sessions.exit_list().is_err());
        assert!(sessions.finish_reviewed(&[], || panic!("pending")).is_err());
        drop(pending);
        assert!(sessions
            .finish_reviewed(&["gone".into()], || panic!("stale"))
            .is_err());
        assert!(sessions
            .finish_reviewed(&[], || Err("save failed".into()))
            .is_err());
        assert!(sessions.reserve(1).is_ok());
        sessions
            .finish_reviewed(&[], || {
                assert!(sessions.reserve(1).is_err());
                assert!(sessions
                    .finish_reviewed(&[], || panic!("reentrant"))
                    .is_err());
                Ok(())
            })
            .unwrap();
        assert!(sessions.finish_reviewed(&[], || panic!("repeat")).is_err());
    }

    #[test]
    fn bounded_replay() {
        let mut ring = Replay::default();
        for _ in 0..30000 {
            ring.append("中\x1b[0m文\n".as_bytes())
        }
        let mut pos = 0;
        let mut bytes = vec![];
        while let Some(b) = ring.read(&mut pos) {
            bytes.extend(b);
        }
        assert!((REPLAY - 3..=REPLAY).contains(&bytes.len()));
        assert!(std::str::from_utf8(&bytes)
            .unwrap()
            .ends_with("中\x1b[0m文\n"));
        ring.append(b"next");
        assert_eq!(ring.read(&mut pos).unwrap(), b"next");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "tests/windows_tauri.py 在独立控制台驱动真实管理窗口"]
    async fn exit_window_fixture() {
        use crate::{windows_data, windows_tray as tray};
        use std::{env, fs, time::Duration};
        assert_eq!(env::var("JMUX_TEST_EXIT").as_deref(), Ok("1"));
        let root = env::temp_dir();
        assert_eq!(root, env::current_dir().unwrap());
        let cwd = root.join("sample");
        fs::create_dir(&cwd).unwrap();
        windows_data::prepare(true).unwrap();
        tray::capture_environment();
        let _lock = tray::claim(true, &[]).unwrap().unwrap();
        let (app, _) = crate::tests::test_state();
        let user = app.db.ensure_owner_user().id;
        let dir = windows::page(&cwd, "", 0, false, "").unwrap();
        let launch = Launch {
            user,
            name: "WinCheck".into(),
            cli: "codex".into(),
            root: cwd.clone(),
            cwd: cwd.to_str().unwrap().into(),
            directory_id: dir["directoryId"].as_str().unwrap().into(),
            prompt: String::new(),
            permission: "restricted".into(),
            model: String::new(),
            effort: String::new(),
        };
        let node = provider_cli::Program {
            exe: env::var_os("JMUX_TEST_NODE").unwrap().into(),
            script: None,
        };
        let script="process.stdin.setRawMode(true);process.stdin.on('data',b=>process.stdout.write('REPLY-'+b));process.stdout.write('READY')";
        let info = app
            .terminals
            .start(
                app.terminals.reserve(user).unwrap(),
                launch,
                node,
                vec!["-e".into(), script.into()],
                None,
            )
            .unwrap();
        let mut conn = app
            .terminals
            .connect(user, info["id"].as_str().unwrap())
            .unwrap();
        async fn expect(c: &mut Connection, text: &str) {
            tokio::time::timeout(Duration::from_secs(10), async {
                let mut data = Vec::new();
                while !String::from_utf8_lossy(&data).contains(text) {
                    data.extend(c.read().await.unwrap());
                }
            })
            .await
            .unwrap();
        }
        expect(&mut conn, "READY").await;
        fs::write(root.join("terminal.id"), info["id"].as_str().unwrap()).unwrap();
        tray::ready(&app, "127.0.0.1:3001");
        tokio::time::timeout(Duration::from_secs(90), async {
            for marker in ["cancel", "rename"] {
                while !root.join(marker).exists() {
                    tokio::time::sleep(Duration::from_millis(50)).await
                }
                if marker == "rename" {
                    assert!(conn.rename("Renamed"))
                }
                assert!(conn.send(json!({"type":"input","data":marker}), Arc::new(|| true)));
                expect(&mut conn, &format!("REPLY-{marker}")).await;
                fs::write(root.join(format!("{marker}.ok")), b"ok").unwrap();
            }
            assert!(tray::wait_for_exit().await);
            while !app.terminals.empty() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap();
        assert!(conn.read().await.is_none());
    }

    #[tokio::test]
    async fn native_sessions() {
        use std::{env, time::Duration};
        let root = env::temp_dir().join(Uuid::new_v4().to_string());
        std::fs::create_dir(&root).unwrap();
        let dir = windows::page(&root, "", 0, false, "").unwrap();
        let node = env::split_paths(&env::var_os("PATH").unwrap())
            .map(|d| d.join("node.exe"))
            .find(|p| p.is_absolute() && p.is_file())
            .unwrap();
        let sessions = Sessions::default();
        let spawn = |exe: PathBuf, flood: bool| {
            let spec = Launch {
                user: 1,
                name: "测试".into(),
                cli: "codex".into(),
                root: root.clone(),
                cwd: root.to_str().unwrap().into(),
                directory_id: dir["directoryId"].as_str().unwrap().into(),
                prompt: String::new(),
                permission: "default".into(),
                model: String::new(),
                effort: String::new(),
            };
            let program = provider_cli::Program { exe, script: None };
            let js = r#"process.stdin.setRawMode(true);process.stdin.on('data',b=>process.stdout.write('ECHO-'+b+'-'+process.pid+';'));if(process.argv[1]==='true')process.stdout.write('中文\x1b[0m\r\n'.repeat(35000));process.stdout.write('PID-'+process.pid+';')"#;
            sessions.start(
                sessions.reserve(1)?,
                spec,
                program,
                vec!["-e".into(), js.into(), flood.to_string()],
                None,
            )
        };
        assert!(spawn(root.join("jmux-missing.exe"), false).is_err());
        let ids: Vec<_> = (0..16)
            .map(|i| {
                spawn(node.clone(), i == 0).unwrap()["id"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        assert_eq!(sessions.list(1).len(), 16);
        assert!(sessions.list(2).is_empty());
        assert!(matches!(
            sessions.connect(2, &ids[0]),
            Err(TerminalAttachError::Gone)
        ));
        assert_eq!(spawn(node, false).unwrap_err().status, 409);
        async fn until(c: &mut Connection, needle: &str) -> String {
            tokio::time::timeout(Duration::from_secs(12), async {
                let mut data = vec![];
                loop {
                    data.extend(c.read().await.unwrap());
                    let text = String::from_utf8_lossy(&data);
                    if text.contains(needle) {
                        return text.into_owned();
                    }
                }
            })
            .await
            .unwrap()
        }
        assert!(!sessions.confirm_exit(|list| {
            assert_eq!(list.len(), 16);
            assert!(sessions.reserve(8).is_err());
            false
        }));
        let mut first = sessions.connect(1, &ids[0]).unwrap();
        assert!(matches!(
            sessions.connect(1, &ids[0]),
            Err(TerminalAttachError::Busy)
        ));
        let before = sessions.exit_list().unwrap();
        assert!(first.rename("甲"));
        assert!(sessions
            .finish_reviewed(&before, || panic!("renamed"))
            .is_err());
        assert!(sessions
            .finish_reviewed(&[], || panic!("not empty"))
            .is_err());
        assert!(sessions.list(1).iter().any(|v| v["title"] == "甲"));
        let output = until(&mut first, "PID-").await;
        assert!(output.contains("中文"));
        let pid = output
            .split("PID-")
            .last()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();
        assert!(!pid.is_empty());
        // 让工作线程恰好停在二次授权，解绑后已排队的按键不得落到新连接。
        let (ready, waiting) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        let resume = Mutex::new(resume);
        assert!(first.send(
            json!({"type":"input","data":"old"}),
            Arc::new(move || {
                ready.send(()).unwrap();
                resume
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap();
                true
            })
        ));
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(first.send(json!({"type":"input","data":"pending"}), Arc::new(|| true)));
        drop(first);
        release.send(()).unwrap();
        let mut next = sessions.connect(1, &ids[0]).unwrap();
        until(&mut next, &format!("PID-{pid};")).await;
        assert!(next.send(json!({"type":"input","data":"q"}), Arc::new(|| true)));
        let echoed = until(&mut next, &format!("ECHO-q-{pid};")).await;
        assert!(!echoed.contains("old") && !echoed.contains("pending"));
        assert!(next.send(json!({"type":"close"}), Arc::new(|| true)));
        assert_eq!(sessions.list(1).len(), 15);
        assert!(Sessions::default().list(1).is_empty());
        assert!(sessions.connect(1, &ids[1]).is_ok());
        let confirmed = sessions.exit_list().unwrap();
        assert!(confirmed.len() >= 15);
        sessions.finish_reviewed(&confirmed, || Ok(())).unwrap();
        assert!(sessions.reserve(1).is_err());
        tokio::time::timeout(Duration::from_secs(10), async {
            while !sessions.0.lock().unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(50)).await
            }
        })
        .await
        .unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}
