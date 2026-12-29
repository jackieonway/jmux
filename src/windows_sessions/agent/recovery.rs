//! 单独代理持有进程树。宿主仅持有私有数据库里的启动登记及一条已鉴权管道。
use super::super::{claude, codex, Pending, Replay, Reservation, Terminal};
use super::*;
use crate::{state::AppState, workspace::windows};
use serde_json::json;
use std::{
    os::windows::io::FromRawHandle,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Mutex, Weak,
    },
    thread,
    time::SystemTime,
};
use tokio::sync::watch;
use windows_sys::Win32::{Foundation::FILETIME, System::Threading::*};

const PREFIX: &str = "windows-pty-v2:";
const INSTANCE: &str = "windows-pty-instance";
const WAIT: Duration = Duration::from_secs(20);

#[derive(Serialize, Deserialize, Clone)]
struct Registration {
    ticket: Ticket,
    pid: u32,
    created: u64,
    started: SystemTime,
    spec: Launch,
    binding: Option<codex::Binding>,
    child: Option<(u32, u64)>,
    observed: Option<(String, u64)>,
}
impl Registration {
    fn key(&self) -> String {
        format!("{PREFIX}{}", self.ticket.session)
    }
    fn authorized(&self) -> bool {
        let s = &self.spec;
        if self.ticket.owner != s.user
            || Ticket::target(s, self.binding.as_ref()).ok() != Some(self.ticket.target)
            || !s.prompt.is_empty()
            || !matches!(s.cli.as_str(), "codex" | "claude")
        {
            return false;
        }
        match &self.binding {
            Some(b) => s.cli == "codex" && b.valid(),
            None => {
                windows::workspaces().is_some_and(|r| r.authorizes(&s.root))
                    && windows::recheck(&s.root, &s.cwd, &s.directory_id).is_some()
            }
        }
    }
}

#[derive(Clone)]
pub(in crate::windows_sessions) struct Remote {
    state: Weak<AppState>,
    registration: Arc<Mutex<Registration>>,
    detach: Arc<AtomicBool>,
    wake: Arc<tokio::sync::Notify>,
}
impl Remote {
    pub(in crate::windows_sessions) fn wake(&self) {
        self.wake.notify_one();
    }
    fn update(&self, change: impl FnOnce(&mut Registration)) -> bool {
        let Some(state) = self.state.upgrade() else {
            return false;
        };
        let mut current = self.registration.lock().unwrap();
        let mut next = current.clone();
        change(&mut next);
        let (Ok(old), Ok(value)) = (
            serde_json::to_string(&*current),
            serde_json::to_string(&next),
        ) else {
            return false;
        };
        if !state
            .db
            .windows_registration(&next.key(), Some(&old), Some(&value))
        {
            return false;
        }
        *current = next;
        true
    }
    pub(in crate::windows_sessions) fn rename(&self, name: &str) -> bool {
        self.update(|r| r.spec.name = name.into())
    }
    pub(in crate::windows_sessions) fn observed(&self, id: &str, len: u64) -> bool {
        self.update(|r| r.observed = Some((id.to_owned(), len)))
    }
    fn remove(&self) {
        let Some(state) = self.state.upgrade() else {
            return;
        };
        let r = self.registration.lock().unwrap();
        if let Ok(before) = serde_json::to_string(&*r) {
            state.db.windows_registration(&r.key(), Some(&before), None);
        }
    }
}

pub(in crate::windows_sessions) struct Recovery {
    state: Weak<AppState>,
    instance: String,
    _marker: Option<OwnedHandle>,
}

fn process_handle(pid: u32) -> Option<OwnedHandle> {
    query_process(pid).ok()
}

fn query_process(pid: u32) -> io::Result<OwnedHandle> {
    // SAFETY: 仅按登记或已认证代理提供的 PID 查询，不按 PID 终止进程。
    unsafe {
        let h = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        );
        if h.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(OwnedHandle::from_raw_handle(h))
        }
    }
}
fn created(h: &OwnedHandle) -> Option<u64> {
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: 参数缓冲有效，持有进程句柄至查询和身份确认完成。
    if unsafe {
        GetProcessTimes(
            h.as_raw_handle(),
            &mut start,
            &mut end,
            &mut kernel,
            &mut user,
        )
    } == 0
        || conpty::exited(h, 0).ok()?
        || !windows_data::same_user(h)
    {
        return None;
    }
    Some((start.dwHighDateTime as u64) << 32 | start.dwLowDateTime as u64)
}

// 只有 PID 不存在、进程已退出或创建时间明确不同时才能删除登记。
// 访问被拒、进程所有者或时间不可核验均保留原登记并阻止本次接管。
fn registered_process(
    result: io::Result<OwnedHandle>,
    expected: u64,
) -> Result<Option<OwnedHandle>, AppError> {
    use windows_sys::Win32::Foundation::ERROR_INVALID_PARAMETER;
    let handle = match result {
        Ok(h) => h,
        Err(e) if e.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) => return Ok(None),
        Err(_) => return Err(failed()),
    };
    if conpty::exited(&handle, 0).map_err(|_| failed())? {
        return Ok(None);
    }
    let generation = created(&handle).ok_or_else(failed)?;
    Ok((generation == expected).then_some(handle))
}

impl Sessions {
    pub(crate) fn restore(state: &Arc<AppState>, enabled: bool) -> Result<(), AppError> {
        let db = &state.db;
        let rows = db.config_values_with_prefix(PREFIX).map_err(|_| failed())?;
        if !enabled && rows.is_empty() {
            return Ok(());
        }
        let instance = db.get_config(INSTANCE).unwrap_or_else(|| {
            let id = Uuid::new_v4().to_string();
            db.windows_registration(INSTANCE, None, Some(&id));
            id
        });
        let uuid = Uuid::parse_str(&instance).map_err(|_| failed())?;
        if db.get_config(INSTANCE).as_ref() != Some(&instance) {
            return Err(failed());
        }
        let registry = Recovery {
            _marker: if enabled {
                Some(windows_data::recovery_marker(uuid).map_err(|_| failed())?)
            } else {
                None
            },
            state: Arc::downgrade(state),
            instance,
        };
        let sessions = &state.terminals;
        for raw in rows {
            let reg: Registration = serde_json::from_str(&raw).map_err(|_| failed())?;
            if reg.ticket.instance != registry.instance
                || db.get_config(&reg.key()).as_ref() != Some(&raw)
            {
                return Err(failed());
            }
            let Some(agent) = registered_process(query_process(reg.pid), reg.created)? else {
                if !db.windows_registration(&reg.key(), Some(&raw), None) {
                    return Err(failed());
                }
                continue;
            };
            if !enabled || !reg.authorized() || db.get_user_by_id(reg.ticket.owner).is_none() {
                return Err(failed());
            }
            let id = Uuid::parse_str(&reg.ticket.session).map_err(|_| failed())?;
            let slot = sessions.reserve_id(reg.ticket.owner, id)?;
            registry.bridge(sessions, slot, reg, agent, None)?;
        }
        if enabled {
            sessions.2.set(registry).map_err(|_| failed())?;
        }
        Ok(())
    }

    /// 明确保留退出。关闭旧租约与 HTTP 管道，丢弃待写队列，独立代理继续持有 Job。
    pub(crate) fn detach(&self) -> bool {
        let entries = self.0.lock().unwrap();
        if self.2.get().is_none()
            || entries
                .values()
                .any(|t| t.as_ref().is_none_or(|t| t.remote.is_none()))
        {
            return false;
        }
        self.1.store(true, Ordering::Release);
        for entry in entries.values().flatten() {
            if let Some(r) = &entry.remote {
                r.detach.store(true, Ordering::Release);
            }
            entry.stop();
        }
        true
    }
}

impl Recovery {
    pub(in crate::windows_sessions) fn open(
        &self,
        sessions: &Sessions,
        slot: Reservation,
        mut spec: Launch,
        binding: Option<codex::Binding>,
    ) -> Result<Value, AppError> {
        let state = self.state.upgrade().ok_or_else(failed)?;
        let ticket = Ticket {
            instance: self.instance.clone(),
            owner: spec.user,
            session: (slot.1).1.to_string(),
            key: rand::random(),
            target: Ticket::target(&spec, binding.as_ref()).map_err(|_| failed())?,
        };
        let raw = serde_json::to_string(&ticket).map_err(|_| failed())?;
        let handle = conpty::spawn_agent(&raw).map_err(|_| failed())?;
        // SAFETY: 本次新建进程的句柄仍由 handle 持有。
        let pid = unsafe { GetProcessId(handle.as_raw_handle()) };
        let prompt = std::mem::take(&mut spec.prompt);
        let reg = Registration {
            ticket,
            pid,
            created: created(&handle).ok_or_else(failed)?,
            spec,
            binding,
            started: SystemTime::now(),
            child: None,
            observed: None,
        };
        let value = serde_json::to_string(&reg).map_err(|_| failed())?;
        if !state
            .db
            .windows_registration(&reg.key(), None, Some(&value))
        {
            return Err(failed());
        }
        let key = reg.key();
        let result = self.bridge(sessions, slot, reg, handle, Some(prompt));
        if result.is_err() {
            state.db.windows_registration(&key, Some(&value), None);
        }
        result
    }

    fn bridge(
        &self,
        sessions: &Sessions,
        slot: Reservation,
        registration: Registration,
        process: OwnedHandle,
        prompt: Option<String>,
    ) -> Result<Value, AppError> {
        let agent = Agent {
            ticket: registration.ticket.clone(),
            process: Arc::new(process),
        };
        let entries = Arc::downgrade(&sessions.0);
        let remote = Remote {
            state: self.state.clone(),
            registration: Arc::new(Mutex::new(registration)),
            detach: Default::default(),
            wake: Default::default(),
        };
        let (ready, start) = mpsc::sync_channel(0);
        let worker = Worker {
            entries,
            remote,
            slot,
            agent,
        };
        thread::Builder::new()
            .name("jmux-terminal-link".into())
            .spawn(move || {
                if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    runtime.block_on(worker.run(prompt, ready))
                }
            })
            .map_err(|_| failed())?;
        start.recv_timeout(WAIT).map_err(|_| failed())
    }
}

struct Worker {
    entries: Weak<super::super::Entries>,
    remote: Remote,
    slot: Reservation,
    agent: Agent,
}
impl Worker {
    async fn run(self, prompt: Option<String>, ready: mpsc::SyncSender<Value>) {
        let Self {
            entries,
            remote,
            slot,
            agent,
        } = self;
        let mut guard = Starting(prompt.is_some().then(|| agent.process.clone()));
        let reg = remote.registration.lock().unwrap().clone();
        let mut link = if let Some(prompt) = prompt {
            let mut launch = reg.spec.clone();
            launch.prompt = prompt;
            let Ok(Ok(link)) =
                timeout(START, agent.open(Some((&launch, reg.binding.as_ref())))).await
            else {
                return;
            };
            link
        } else {
            let mut result = agent.attach().await;
            for _ in 0..8 {
                if !matches!(&result,Err(e) if e.raw_os_error()==Some(windows_sys::Win32::Foundation::ERROR_PIPE_BUSY as i32))
                {
                    break;
                }
                sleep(Duration::from_millis(60)).await;
                result = agent.attach().await;
            }
            let Ok(link) = result else { return };
            link
        };
        let Some(child) = process_handle(link.pid) else {
            return;
        };
        let Some(stamp) = created(&child) else { return };
        let identity = (link.pid, stamp);
        if reg.child.is_some_and(|c| c != identity) || !reg.authorized() {
            return;
        }
        let Some(table) = entries.upgrade() else {
            return;
        };
        let (user, id) = slot.1;
        let spec = &reg.spec;
        let info = json!({"id":id.to_string(),"owner":user,"provider":spec.cli,"title":spec.name,
                    "dedicated":true,"codexThreadId":reg.binding.as_ref().map(|b|&b.id),"cwd":spec.cwd,
                    "permission":spec.permission,"model":spec.model,"effort":spec.effort});
        let mut claude = claude::Binding::new(spec, id, &child, reg.started);
        if let Some(c) = &mut claude {
            c.restore(remote.clone(), reg.observed);
        }
        let (input, rx) = mpsc::sync_channel(32);
        let terminal = Arc::new(Terminal {
            remote_permission: None,
            pid: link.pid,
            remote: Some(remote.clone()),
            codex: reg.binding,
            claude,
            info: Mutex::new(info.clone()),
            replay: Arc::new(Mutex::new(Replay::default())),
            updated: watch::channel(()).0,
            attached: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            job: Mutex::new(None),
            input,
        });
        if !remote.update(|r| r.child = Some(identity)) {
            return;
        }
        table.lock().unwrap().insert(slot.1, Some(terminal.clone()));
        drop(table);
        if ready.send(info).is_err() {
            return;
        }
        guard.0.take();
        drive(&mut link, &terminal, rx, &remote).await;
        terminal.stop();
        if !remote.detach.load(Ordering::Acquire)
            && conpty::exited(&agent.process, 3000).unwrap_or(false)
        {
            remote.remove();
        }
        drop(link);
        drop(slot);
    }
}

async fn drive(link: &mut Link, term: &Terminal, rx: mpsc::Receiver<Pending>, remote: &Remote) {
    let mut buf = [0; 16384];
    loop {
        tokio::select! {
            _=remote.wake.notified()=>{
                if remote.state.strong_count()==0 || remote.detach.load(Ordering::Acquire){break}
                if term.closed.load(Ordering::Acquire){
                    let _=timeout(HELLO,link.command(&json!({"type":"close","sessionId":link.session.clone()}))).await;
                    break;
                }
                while let Ok(msg)=rx.try_recv(){
                    if msg.active.strong_count()==0 || !(msg.permitted)()
                        || msg.active.strong_count()==0 || term.closed.load(Ordering::Acquire)
                        || term.codex.as_ref().is_some_and(|b| !b.valid()) { continue }
                    if !matches!(timeout(HELLO,link.command(&msg.data)).await,Ok(Ok(()))){return}
                }
            }
            _=sleep(Duration::from_secs(1))=>if remote.state.strong_count()==0 {break},
            bytes=link.read(&mut buf)=>{
                let Ok(n)=bytes else{break};
                if n==0{break}
                term.replay.lock().unwrap().append(&buf[..n]);
                term.updated.send_replace(());
            }
        }
    }
}

#[cfg(test)]
mod tests;
