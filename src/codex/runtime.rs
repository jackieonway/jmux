use super::*;
use crate::auth::Session;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot, OnceCell};

pub fn stale() -> AppError {
    AppError::new(
        409,
        "CODEX_STALE",
        "Task changed. Refresh before continuing.",
    )
}
pub fn busy() -> AppError {
    AppError::new(503, "CODEX_BUSY", "Task capacity reached.")
}
fn timeout() -> AppError {
    AppError::new(
        502,
        "CODEX_TIMEOUT",
        "Request outcome unknown. Refresh before continuing.",
    )
}
const TTL: Duration = Duration::from_secs(300);
const WAIT: Duration = Duration::from_secs(15);
type Slot = Arc<OnceCell<Arc<Runtime>>>;
#[cfg(windows)]
pub(super) struct Created {
    directory: String,
    timestamp: i64,
    provider: String,
    pub(super) name: String,
    indexed: AtomicBool,
}
#[cfg(windows)]
impl Created {
    pub(super) fn matches(&self, id: &str, thread: &Value) -> bool {
        !self.indexed.load(Ordering::Acquire)
            && thread["id"] == id
            && thread["createdAt"] == self.timestamp
            && thread["modelProvider"] == self.provider
            && matches!(thread["status"]["type"].as_str(), Some("idle" | "active"))
            && thread["cwd"]
                .as_str()
                .and_then(|cwd| crate::workspace::windows::open_bound(cwd, &self.directory))
                .is_some()
    }
    pub(super) fn indexed(&self) {
        self.indexed.store(true, Ordering::Release);
    }
}

#[cfg(windows)]
#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct ProjectBinding {
    owner: i64,
    thread: String,
    cwd: String,
    directory: String,
}

#[cfg(windows)]
impl Registry {
    pub(crate) fn release_device(&self, device: Option<&str>) {
        for slot in self.0.lock().unwrap().values() {
            if let Some(rt) = slot.get() {
                rt.release_device(device);
            }
        }
    }
    // app_config 属于当前实例，查询与登记只接受该实例所有者。
    pub(crate) fn restore_projects(&self, db: &crate::db::Db) {
        if !crate::workspace::windows::account_mode() {
            return;
        }
        let Some(owner) = db.get_first_user() else {
            return;
        };
        let prefix = format!("windows-project:v1:{}:", owner.id);
        let Ok(entries) = db.config_values_with_prefix(&prefix) else {
            return;
        };
        let mut saved = self.2.lock().unwrap();
        for entry in entries {
            let Ok(binding) = serde_json::from_str::<ProjectBinding>(&entry) else {
                continue;
            };
            if binding.owner == owner.id
                && validate_thread_id(&binding.thread).is_ok()
                && db
                    .get_config(&format!("{prefix}{}", binding.thread))
                    .as_deref()
                    == Some(&entry)
            {
                saved.insert(binding.thread.clone(), binding);
            }
        }
    }

    pub(crate) fn remember_project(
        &self,
        db: &crate::db::Db,
        owner: i64,
        thread: &str,
        cwd: &str,
        directory: &str,
    ) -> Result<(), AppError> {
        validate_thread_id(thread)?;
        if !crate::workspace::windows::account_mode()
            || !db.get_first_user().is_some_and(|u| u.id == owner)
        {
            return Err(stale());
        }
        let binding = ProjectBinding {
            owner,
            thread: thread.into(),
            cwd: cwd.into(),
            directory: directory.into(),
        };
        let key = format!("windows-project:v1:{owner}:{thread}");
        let value = serde_json::to_string(&binding).map_err(|_| stale())?;
        if !db.insert_project_binding(&key, &value) {
            return Err(AppError::new(
                502,
                "OUTCOME_UNKNOWN",
                "任务已创建，但目录登记未确认，请先在原控制端核对。",
            ));
        }
        self.2.lock().unwrap().insert(thread.to_owned(), binding);
        Ok(())
    }

    fn binding(&self, thread: &str) -> Option<ProjectBinding> {
        self.2.lock().unwrap().get(thread).cloned()
    }

    pub(super) fn project_directory(
        &self,
        thread: &str,
        cwd: &str,
    ) -> Option<crate::workspace::windows::Directory> {
        match self.binding(thread) {
            Some(binding) if binding.cwd.eq_ignore_ascii_case(cwd) => {
                crate::workspace::windows::open_bound(cwd, &binding.directory)
            }
            Some(_) => None,
            None => crate::workspace::windows::open_thread(cwd),
        }
    }
}

#[derive(Default)]
pub struct Registry(
    Mutex<HashMap<(i64, String), Slot>>,
    #[cfg(windows)] Mutex<HashMap<(i64, String), Arc<Created>>>,
    #[cfg(windows)] Mutex<HashMap<String, ProjectBinding>>,
);
#[derive(Default)]
pub struct Snapshot {
    pub control: u64,
    pub sequence: u64,
    pub interrupt: Option<String>,
    pub content: u64,
    pub(super) answered_question: Option<String>,
    pub prompts: HashMap<String, Value>,
    active_since: Option<Instant>,
    last_notification: Option<String>,
    views: HashMap<String, (Option<String>, i64, Instant)>,
}
struct Call {
    question: Option<(String, u64)>,
    staged: crate::uploads::Staged,
    permit: Option<actions::Permit>,
    method: String,
    params: Value,
    result: oneshot::Sender<Result<Value, AppError>>,
}
pub struct Runtime {
    // 账户归属与连接同时确定。无账号探针不能创建用户视图或接收完成通知。
    owner: Option<i64>,
    #[cfg(windows)]
    workspace: std::sync::OnceLock<(String, String)>,
    #[cfg(windows)]
    pub(super) remote: Option<remote::Scope>,
    #[cfg(windows)]
    pub(super) created: std::sync::OnceLock<Arc<Created>>,
    pub thread: String,
    pub events: tokio::sync::broadcast::Sender<Value>,
    pub subscribed: OnceCell<()>,
    pub writes: crate::operations::Operations,
    pub snapshot: Mutex<Snapshot>,
    recipient: std::sync::OnceLock<(std::sync::Weak<crate::state::AppState>, i64)>,
    tx: mpsc::Sender<Call>,
    disconnected: AtomicBool,
}
pub struct StartTask<'a> {
    #[cfg(windows)]
    pub project: &'a crate::workspace::windows::Directory,
    pub cwd: &'a str,
    pub prompt: &'a str,
    pub skill_ids: &'a [Value],
    pub name: &'a str,
    pub permission: &'a str,
    pub model: &'a str,
    pub effort: &'a str,
}
impl Registry {
    #[cfg(windows)]
    pub(super) fn created(&self, user: i64, id: &str) -> Option<Arc<Created>> {
        self.1
            .lock()
            .unwrap()
            .get(&(user, id.to_owned()))
            .filter(|r| !r.indexed.load(Ordering::Acquire))
            .cloned()
    }

    pub async fn open(
        &self,
        path: &std::path::Path,
        session: &Session,
        id: &str,
    ) -> Result<Arc<Runtime>, AppError> {
        validate_thread_id(id)?;
        let cell = {
            let mut tasks = self.0.lock().unwrap();
            tasks.retain(|_, v| match v.get() {
                Some(t) => t.live(),
                None => Arc::strong_count(v) > 1,
            });
            let key = (session.user.id, id.to_string());
            if tasks.len() >= 32 && !tasks.contains_key(&key) {
                return Err(busy());
            }
            tasks.entry(key).or_default().clone()
        };
        let rt = cell
            .get_or_try_init(|| async {
                let ws = Runtime::handshake(path).await?;
                let rt = Runtime::attach(ws, id, Some(session.user.id));
                #[cfg(windows)]
                if let Some(binding) = self.binding(id).filter(|b| b.owner == session.user.id) {
                    rt.workspace
                        .set((binding.cwd, binding.directory))
                        .map_err(|_| stale())?;
                }
                #[cfg(windows)]
                if let Some(created) = self.created(session.user.id, id) {
                    let _ = rt.created.set(created);
                }
                Ok::<_, AppError>(rt)
            })
            .await?;
        if !rt.live() || rt.owner != Some(session.user.id) || rt.thread != id {
            return Err(stale());
        }
        Ok(rt.clone())
    }
    pub async fn start_task(
        &self,
        state: &Arc<crate::state::AppState>,
        session: &Session,
        request: StartTask<'_>,
    ) -> Result<Value, AppError> {
        let StartTask {
            #[cfg(windows)]
                project: selected,
            cwd,
            prompt,
            skill_ids,
            name,
            permission,
            model,
            effort,
        } = request;
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;
        if !crate::capabilities::Capability::Task.enabled()
            || !crate::capabilities::Capability::Terminal.enabled()
        {
            return Err(stale());
        }
        #[cfg(windows)]
        let project = {
            if !crate::capabilities::can_read_tasks(state, session.user.id) {
                return Err(stale());
            }
            let dir = crate::workspace::windows::open_bound(cwd, &selected.id).ok_or_else(stale)?;
            if !skill_ids.is_empty() {
                state.codex.validate_initial_skills(cwd, skill_ids).await?;
            }
            let mut tasks = self.0.lock().unwrap();
            tasks.retain(|_, slot| {
                slot.get()
                    .map_or_else(|| Arc::strong_count(slot) > 1, |rt| rt.live())
            });
            if tasks.len() >= 32 {
                return Err(busy());
            }
            dir
        };
        let mut ws = Runtime::handshake(&state.codex.socket_path).await?;
        if state
            .db
            .session_version(session.user.id, session.credential_id.as_deref())
            != Some(session.version)
        {
            return Err(stale());
        }
        let mut params = json!({"cwd":cwd});
        if permission == "restricted" {
            params["sandbox"] = json!("read-only");
        }
        if permission == "full" {
            params["sandbox"] = json!("danger-full-access");
            params["approvalPolicy"] = json!("never");
        }
        if !model.is_empty() {
            params["model"] = json!(model);
        }
        if !effort.is_empty() {
            params["config"] = json!({"model_reasoning_effort":effort});
        }
        {
            use futures_util::Sink;
            use std::pin::Pin;
            tokio::time::timeout(
                WAIT,
                std::future::poll_fn(|cx| Pin::new(&mut ws).poll_ready(cx)),
            )
            .await
            .map_err(|_| timeout())?
            .map_err(|_| codex_offline())?;
            {
                let _guard = state.connections.admission.read().unwrap();
                if !crate::capabilities::Capability::Task.enabled()
                    || !crate::capabilities::Capability::Terminal.enabled()
                    || session.expires_at_seconds <= crate::util::now_ms() / 1000
                    || state
                        .db
                        .session_version(session.user.id, session.credential_id.as_deref())
                        != Some(session.version)
                {
                    return Err(stale());
                }
                Pin::new(&mut ws)
                    .start_send(Message::text(
                        json!({"id":2,"method":"thread/start","params":params}).to_string(),
                    ))
                    .map_err(|_| codex_offline())?;
            }
            tokio::time::timeout(WAIT, ws.flush())
                .await
                .map_err(|_| timeout())?
                .map_err(|_| codex_offline())?;
        }
        let result = tokio::time::timeout(WAIT, read_response(&mut ws, 2))
            .await
            .map_err(|_| timeout())??;
        let id = result["thread"]["id"]
            .as_str()
            .ok_or_else(stale)?
            .to_string();
        validate_thread_id(&id)?;
        let rt = Runtime::attach(ws, &id, Some(session.user.id));
        #[cfg(windows)]
        {
            // thread/start 的空白线程在首轮落盘前可能不在 thread/list 中。
            // 仅保留本实例本账号实际创建的 UUID、工作区与来源，重连也要重新核验。
            let thread = &result["thread"];
            rt.workspace
                .set((cwd.to_owned(), project.id.clone()))
                .map_err(|_| stale())?;
            if rt
                .pin_workspace(thread["cwd"].as_str().ok_or_else(stale)?)?
                .id
                != project.id
            {
                return Err(stale());
            }
            // 0.180.0 跨秒创建时，thread/start 响应时间与后续 thread/read 的
            // 创建时间可能相差一秒。用同一连接的首次回读建立精确时间基准。
            let readback = rt.call("thread/read", json!({"threadId":id})).await?;
            let actual = &readback["thread"];
            let created = Arc::new(Created {
                directory: project.id.clone(),
                timestamp: actual["createdAt"].as_i64().ok_or_else(stale)?,
                provider: thread["modelProvider"]
                    .as_str()
                    .ok_or_else(stale)?
                    .to_owned(),
                name: name.to_owned(),
                indexed: AtomicBool::new(false),
            });
            if !created.matches(&id, actual) {
                return Err(stale());
            }
            if crate::workspace::windows::account_mode() {
                if state
                    .db
                    .session_version(session.user.id, session.credential_id.as_deref())
                    != Some(session.version)
                {
                    return Err(stale());
                }
                self.remember_project(&state.db, session.user.id, &id, cwd, &project.id)?;
            }
            let _ = rt.created.set(created);
        }
        rt.watch_completion(state, session.user.id, false);
        let _ = rt.subscribed.set(());
        {
            let mut slots = self.0.lock().unwrap();
            let key = (session.user.id, id.clone());
            if slots.contains_key(&key) || slots.len() >= 32 {
                return Err(AppError::new(
                    502,
                    "OUTCOME_UNKNOWN",
                    "Task created; check the Codex task list before retrying.",
                ));
            }
            #[cfg(windows)]
            {
                let mut local = self.1.lock().unwrap();
                local.retain(|_, v| !v.indexed.load(Ordering::Acquire));
                if local.len() >= 512 {
                    if let Some(oldest) = local
                        .iter()
                        .min_by_key(|(_, v)| v.timestamp)
                        .map(|(key, _)| key.clone())
                    {
                        local.remove(&oldest);
                    }
                }
                local.insert(key.clone(), rt.created.get().ok_or_else(stale)?.clone());
            }
            slots.insert(key, Arc::new(OnceCell::new_with(Some(rt.clone()))));
        }
        let view = rt.bind(session)?;
        let permit = actions::Permit {
            state: state.clone(),
            session: session.clone(),
            view: view.clone(),
            revision: rt.revision(),
            cap: crate::capabilities::Capability::Task,
        };
        let _ = rt
            .dispatch(
                "thread/name/set",
                json!({"threadId":id,"name":name}),
                Some(permit.clone()),
            )
            .await;
        let mut body = json!({"text":prompt,"expectedTurnId":null,"lastStoredTurnId":null});
        if !skill_ids.is_empty() {
            body["skillIds"] = json!(skill_ids);
        }
        let (verb, args) = prompt
            .split_once(char::is_whitespace)
            .unwrap_or((prompt, ""));
        let initial = match verb {
            "" if skill_ids.is_empty() => Ok(Value::Null),
            "/review" | "/goal" if skill_ids.is_empty() => {
                body["command"] = json!(&verb[1..]);
                body["instructions"] = json!(args.trim());
                body["objective"] = json!(args.trim());
                rt.command(&body, permit).await
            }
            _ => rt.send_message(&body, permit).await,
        };
        if initial.is_err() {
            rt.release(&view);
            return Err(AppError::new(
                502,
                "OUTCOME_UNKNOWN",
                "Task created; check the Codex task list before retrying.",
            ));
        }
        rt.release(&view);
        Ok(json!({"id":id,"kind":"codex"}))
    }
    pub fn bound(&self, session: &Session, id: &str, view: &str) -> Result<Arc<Runtime>, AppError> {
        let tasks = self.0.lock().unwrap();
        let rt = tasks
            .get(&(session.user.id, id.to_string()))
            .and_then(|v| v.get())
            .ok_or_else(stale)?;
        if rt.thread != id {
            return Err(stale());
        }
        rt.verify(session, view)?;
        Ok(rt.clone())
    }
}
impl Runtime {
    pub fn watch_completion(&self, state: &Arc<crate::state::AppState>, user: i64, active: bool) {
        if self.owner != Some(user) {
            return;
        }
        let _ = self.recipient.set((Arc::downgrade(state), user));
        if active {
            self.snapshot
                .lock()
                .unwrap()
                .active_since
                .get_or_insert_with(Instant::now);
        }
    }
    pub fn live(&self) -> bool {
        !self.disconnected.load(Ordering::Acquire) && !self.tx.is_closed()
    }
    /// 仅首次核验可以建立线程目录身份。后续写入、翻页和订阅不能切换目标。
    #[cfg(windows)]
    pub fn pin_workspace(
        &self,
        cwd: &str,
    ) -> Result<crate::workspace::windows::Directory, AppError> {
        if let Some((_, id)) = self.workspace.get() {
            return crate::workspace::windows::open_bound(cwd, id).ok_or_else(stale);
        }
        let dir = crate::workspace::windows::open_thread(cwd)
            .ok_or_else(|| AppError::new(404, "TASK_NOT_FOUND", "Unknown task."))?;
        let (_, expected) = self
            .workspace
            .get_or_init(|| (cwd.to_owned(), dir.id.clone()));
        if dir.id != *expected {
            return Err(stale());
        }
        Ok(dir)
    }

    #[cfg(windows)]
    pub fn verify_workspace(&self) -> Result<crate::workspace::windows::Directory, AppError> {
        let (cwd, _) = self.workspace.get().ok_or_else(stale)?;
        self.pin_workspace(cwd)
    }

    #[cfg(windows)]
    fn verify_binding(&self) -> Result<Option<crate::workspace::windows::Directory>, AppError> {
        if let Some(scope) = &self.remote {
            scope.verify()?;
            return Ok(None);
        }
        self.verify_workspace().map(Some)
    }

    pub fn bind(&self, session: &Session) -> Result<String, AppError> {
        if self.owner != Some(session.user.id) || !self.live() {
            return Err(stale());
        }
        #[cfg(windows)]
        let _pin = self.verify_binding()?;
        let mut s = self.snapshot.lock().unwrap();
        s.views.retain(|_, (_, _, at)| at.elapsed() < TTL);
        if s.views.len() >= 128 {
            return Err(busy());
        }
        let view = uuid::Uuid::new_v4().to_string();
        s.views.insert(
            view.clone(),
            (
                session.credential_id.clone(),
                session.version,
                Instant::now(),
            ),
        );
        Ok(view)
    }
    pub fn verify(&self, session: &Session, view: &str) -> Result<(), AppError> {
        if self.owner != Some(session.user.id) || !self.live() {
            return Err(stale());
        }
        #[cfg(windows)]
        let _pin = self.verify_binding()?;
        let mut s = self.snapshot.lock().unwrap();
        let (credential, version, at) = s.views.get_mut(view).ok_or_else(stale)?;
        if *credential != session.credential_id
            || *version != session.version
            || at.elapsed() >= TTL
        {
            return Err(stale());
        }
        *at = Instant::now();
        Ok(())
    }
    pub fn revision(&self) -> u64 {
        self.snapshot.lock().unwrap().control
    }
    pub fn check(&self, expected: u64) -> Result<(), AppError> {
        if self.live() && self.revision() == expected {
            Ok(())
        } else {
            Err(stale())
        }
    }
    #[cfg(windows)]
    pub(in crate::codex) fn release_device(&self, device: Option<&str>) {
        self.snapshot
            .lock()
            .unwrap()
            .views
            .retain(|_, (id, _, _)| device.is_some() && id.as_deref() != device);
    }

    pub fn release(&self, view: &str) {
        self.snapshot.lock().unwrap().views.remove(view);
    }
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, AppError> {
        self.dispatch(method, params, None).await
    }
    pub(super) async fn dispatch(
        &self,
        method: &str,
        params: Value,
        permit: Option<actions::Permit>,
    ) -> Result<Value, AppError> {
        self.dispatch_staged(method, params, permit, Default::default(), None)
            .await
    }
    pub(super) async fn dispatch_staged(
        &self,
        method: &str,
        params: Value,
        permit: Option<actions::Permit>,
        staged: crate::uploads::Staged,
        question: Option<(String, u64)>,
    ) -> Result<Value, AppError> {
        if !self.live() {
            return Err(stale());
        }
        let (result, rx) = oneshot::channel();
        self.tx
            .try_send(Call {
                question,
                staged,
                permit,
                method: method.into(),
                params,
                result,
            })
            .map_err(|_| busy())?;
        tokio::time::timeout(WAIT, rx)
            .await
            .map_err(|_| timeout())?
            .map_err(|_| codex_offline())?
    }
    #[cfg(all(windows, test))]
    pub(super) async fn connect(path: &std::path::Path, id: &str) -> Result<Arc<Self>, AppError> {
        Ok(Self::attach(Self::handshake(path).await?, id, None))
    }
    async fn handshake(
        path: &std::path::Path,
    ) -> Result<tokio_tungstenite::WebSocketStream<ControlStream>, AppError> {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;
        tokio::time::timeout(WAIT,async{
            let socket=connect_control(path).await?;
            let (mut ws,_)=tokio_tungstenite::client_async("ws://localhost/",socket).await.map_err(|_|codex_offline())?;
            let init=json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"jmux","version":RUNNING_VERSION},"capabilities":{"experimentalApi":true}}});
            ws.send(Message::text(init.to_string())).await.map_err(|_|codex_offline())?;
            read_response(&mut ws,1).await?;
            ws.send(Message::text(r#"{"method":"initialized"}"#)).await.map_err(|_|codex_offline())?;
            Ok::<_,AppError>(ws)
        }).await.map_err(|_|timeout())?
    }
    #[cfg(unix)]
    pub(super) async fn fresh(
        &self,
        cwd: &str,
        permit: actions::Permit,
    ) -> Result<Value, AppError> {
        use futures_util::SinkExt;
        use tokio_tungstenite::tungstenite::Message;
        let tasks = &permit.state.codex;
        let mut ws = Self::handshake(&tasks.socket_path).await?;
        permit.verify(self)?;
        let request = json!({"id":2,"method":"thread/start","params":{"cwd":cwd}});
        let result = tokio::time::timeout(WAIT, async {
            ws.send(Message::text(request.to_string()))
                .await
                .map_err(|_| codex_offline())?;
            read_response(&mut ws, 2).await
        })
        .await
        .map_err(|_| timeout())??;
        let id = result["thread"]["id"].as_str().ok_or_else(stale)?;
        validate_thread_id(id)?;
        let mut slots = tasks.registry.0.lock().unwrap();
        let key = (permit.session.user.id, id.to_string());
        if id == self.thread || slots.contains_key(&key) || slots.len() >= 32 {
            return Err(AppError::new(409, "OUTCOME_UNKNOWN", "Refresh task list."));
        }
        let rt = Self::attach(ws, id, Some(permit.session.user.id));
        rt.watch_completion(&permit.state, permit.session.user.id, false);
        let _ = rt.subscribed.set(());
        slots.insert(key, Arc::new(OnceCell::new_with(Some(rt))));
        Ok(json!({"threadId":id}))
    }
    #[cfg(windows)]
    pub(super) async fn fresh(
        &self,
        cwd: &str,
        permit: actions::Permit,
    ) -> Result<Value, AppError> {
        let _pin = self.pin_workspace(cwd)?;
        permit.verify(self)?;
        let data = Box::pin(permit.state.codex.registry.start_task(
            &permit.state,
            &permit.session,
            StartTask {
                project: &_pin,
                cwd,
                prompt: "",
                skill_ids: &[],
                name: "codex",
                permission: "default",
                model: "",
                effort: "",
            },
        ))
        .await?;
        Ok(json!({"threadId":data["id"]}))
    }
    fn attach(
        ws: tokio_tungstenite::WebSocketStream<ControlStream>,
        id: &str,
        owner: Option<i64>,
    ) -> Arc<Self> {
        Self::attach_stream(
            ws,
            id,
            owner,
            #[cfg(windows)]
            None,
        )
    }
    pub(super) fn attach_stream<S>(
        mut ws: tokio_tungstenite::WebSocketStream<S>,
        id: &str,
        owner: Option<i64>,
        #[cfg(windows)] connection: Option<(remote::Scope, tokio::process::Child)>,
    ) -> Arc<Self>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        #[cfg(windows)]
        let (remote, child) = connection.unzip();
        let (tx, rx) = mpsc::channel(32);
        let rt = Arc::new(Self {
            owner,
            #[cfg(windows)]
            workspace: Default::default(),
            #[cfg(windows)]
            remote,
            #[cfg(windows)]
            created: Default::default(),
            thread: id.to_owned(),
            events: tokio::sync::broadcast::channel(64).0,
            tx,
            subscribed: OnceCell::new(),
            writes: Default::default(),
            snapshot: Mutex::default(),
            recipient: Default::default(),
            disconnected: AtomicBool::new(false),
        });
        let handle = Arc::downgrade(&rt);
        tokio::spawn(async move {
            Self::drive(&handle, &mut ws, rx).await;
            #[cfg(windows)]
            drop(child);
            if let Some(rt) = handle.upgrade() {
                rt.disconnected.store(true, Ordering::Release);
                let mut s = rt.snapshot.lock().unwrap();
                s.prompts.clear();
                s.views.clear();
                rt.publish(&mut s, json!({"kind":"task.invalidated"}));
            }
        });
        rt
    }
    fn publish(&self, s: &mut Snapshot, mut msg: Value) {
        s.sequence += 1;
        msg["threadId"] = json!(self.thread);
        msg["revision"] = json!(s.sequence);
        let _ = self.events.send(msg);
    }
    fn observe(&self, packet: Value) -> bool {
        let method = packet["method"].as_str().unwrap_or_default();
        let p = &packet["params"];
        if p["threadId"] != self.thread
            || p["thread"].get("id").is_some_and(|id| id != &self.thread)
            || p["turn"]
                .get("threadId")
                .is_some_and(|id| id != &self.thread)
            || method == "item/tool/call"
        {
            return true;
        }
        let mut s = self.snapshot.lock().unwrap();
        let frame = events::project(&packet);
        if let Some(request) = packet.get("id") {
            if s.prompts.len() >= 32 {
                return false;
            }
            let key = request.to_string();
            if s.prompts.contains_key(&key) {
                return true;
            }
            let mut packet = packet;
            packet["viewToken"] = json!(uuid::Uuid::new_v4().to_string());
            s.prompts.insert(key, packet);
        } else if method == "serverRequest/resolved" {
            s.prompts.remove(&p["requestId"].to_string());
        } else if matches!(method, "turn/started" | "turn/completed") {
            let turn = p["turn"]["id"].as_str();
            if method == "turn/started" {
                s.active_since = Some(Instant::now());
            } else {
                s.active_since = None;
                if let (Some(turn), Some((state, user))) = (turn, self.recipient.get()) {
                    if s.last_notification.as_deref() != Some(turn)
                        && p["turn"]["status"] != "interrupted"
                    {
                        s.last_notification = Some(turn.to_owned());
                        if let Some(state) = state.upgrade() {
                            crate::push::completed(state, *user, "codex-task", &self.thread);
                        }
                    }
                }
            }
            s.prompts.retain(|_, q| {
                let owner = q["params"]["turnId"].as_str();
                method == "turn/started" && turn.is_some() && owner == turn
            });
        } else if matches!(method, "thread/closed" | "thread/archived") {
            return false;
        } else if !matches!(
            method,
            "turn/started" | "turn/completed" | "thread/status/changed"
        ) {
            s.content += 1;
            if let Some(msg) = frame {
                self.publish(&mut s, msg);
            }
            return true;
        }
        s.control += 1;
        if let Some(msg) = frame {
            self.publish(&mut s, msg);
        }
        true
    }
    async fn drive<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
        handle: &std::sync::Weak<Self>,
        ws: &mut tokio_tungstenite::WebSocketStream<S>,
        mut rx: mpsc::Receiver<Call>,
    ) {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;
        let mut next = 2u64;
        let mut pending: HashMap<u64, oneshot::Sender<Result<Value, AppError>>> = HashMap::new();
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        let mut idle = Instant::now();
        loop {
            tokio::select! {
                _=tick.tick()=>{
                    pending.retain(|_,c|!c.is_closed());
                    let Some(rt)=handle.upgrade() else {break};
                    let mut s=rt.snapshot.lock().unwrap();s.views.retain(|_,(_,_,at)|at.elapsed()<TTL);
                    #[cfg(windows)]
                    if rt.remote.is_some() && s.views.is_empty() && pending.is_empty() && idle.elapsed()>Duration::from_secs(30) {break;}
                    let running=s.active_since.is_some_and(|start| start.elapsed()<Duration::from_secs(6*3600));
                    if !running && pending.is_empty() && s.views.is_empty() && s.prompts.is_empty() && idle.elapsed()>Duration::from_secs(60){break;}
                }
                call=rx.recv()=>{
                    let Some(mut call)=call else{break};if call.result.is_closed(){continue;}
                    if pending.len()>=32{let _=call.result.send(Err(busy()));continue;}
                    idle=Instant::now();next+=1;
                    let answer=call.method=="@answer";
                    let data=if answer{call.params}else{json!({"id":next,"method":call.method,"params":call.params})};
                    use futures_util::Sink;
                    use std::pin::Pin;
                    let ready=std::future::poll_fn(|cx|Pin::new(&mut *ws).poll_ready(cx));
                    if !matches!(tokio::time::timeout(Duration::from_secs(3),ready).await,Ok(Ok(()))){break;}
                    #[cfg(windows)]
                    let _pin = if call.permit.is_some() {
                        let Some(rt)=handle.upgrade() else {break};
                        match rt.verify_binding(){
                            Ok(dir)=>dir,
                            Err(err)=>{let _=call.result.send(Err(err)); continue;}
                        }
                    } else {None};
                    {
                        let _guard=call.permit.as_ref().map(|p|p.state.connections.admission.read().unwrap());
                        if let Some(p)=&call.permit {
                            let Some(rt)=handle.upgrade() else {break};
                            if let Err(e)=p.verify(&rt){let _=call.result.send(Err(e));continue;}
                            let mut snapshot=rt.snapshot.lock().unwrap();
                            if let Some((token,content))=call.question {
                                if content!=snapshot.content || snapshot.answered_question.as_ref()==Some(&token) {
                                    let _=call.result.send(Err(stale()));continue;
                                }
                                snapshot.answered_question=Some(token);
                                snapshot.control+=1;
                            }
                            if answer {
                                if snapshot.prompts.remove(&data["id"].to_string()).is_none(){let _=call.result.send(Err(stale()));continue;}
                                snapshot.control+=1;
                                rt.publish(&mut snapshot,json!({"kind":"task.prompt.submitted"}));
                            }else if call.method=="turn/interrupt"{
                                snapshot.interrupt=data["params"]["turnId"].as_str().map(str::to_owned);
                            }
                        }
                        if call.result.is_closed(){continue;}
                        call.staged.dispatched();
                        if Pin::new(&mut *ws).start_send(Message::text(data.to_string())).is_err(){break;}
                    }
                    if !matches!(tokio::time::timeout(Duration::from_secs(3),ws.flush()).await,Ok(Ok(()))){break;}
                    if answer {let _=call.result.send(Ok(Value::Null));}else{pending.insert(next,call.result);}
                }
                frame=ws.next()=>{
                    match frame {
                        Some(Ok(Message::Text(raw)))=>{
                            let Ok(packet)=serde_json::from_str::<Value>(&raw) else{break};
                            if packet.get("method").is_some(){
                                if !handle.upgrade().is_some_and(|rt|rt.observe(packet)){break;}
                            }else if let Some(reply)=packet["id"].as_u64().and_then(|id|pending.remove(&id)){
                                let result=match packet.get("error"){Some(e)=>Err(map_rpc_error(e)),None=>Ok(packet["result"].clone())};
                                let _=reply.send(result);
                            }
                        }
                        Some(Ok(Message::Close(_)))|None|Some(Err(_))=>break,
                        _=>{}
                    }
                }
            }
        }
    }
}
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    fn session(id: &str) -> Session {
        Session {
            user: crate::db::User {
                id: 1,
                username: "test".into(),
            },
            credential_id: Some(id.into()),
            expires_at_seconds: 0,
            version: 0,
        }
    }
    #[tokio::test]
    async fn views_and_late_replies() {
        let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let server = tokio::net::UnixListener::bind(&path).unwrap();
        let mock = tokio::spawn(async move {
            loop {
                let (socket, _) = server.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut ws = tokio_tungstenite::accept_async(socket).await.unwrap();
                    while let Some(Ok(Message::Text(raw))) = ws.next().await {
                        let v: Value = serde_json::from_str(&raw).unwrap();
                        match v["method"].as_str().unwrap() {
                            "initialized" => continue,
                            "delay" => tokio::time::sleep(Duration::from_millis(80)).await,
                            "disconnect" => break,
                            "prompt" => {
                                let q = json!({"method":"request","id":v["id"],"params":{"threadId":v["params"]}});
                                ws.send(Message::text(q.to_string())).await.unwrap();
                            }
                            _ => {}
                        }
                        ws.send(Message::text(
                            json!({"id":v["id"],"result":v["params"]}).to_string(),
                        ))
                        .await
                        .unwrap();
                    }
                });
            }
        });
        let registry = Registry::default();
        let a = session("a");
        let b = session("b");
        let id = uuid::Uuid::new_v4().to_string();
        let other = uuid::Uuid::new_v4().to_string();
        let (first, second) = tokio::join!(
            registry.open(&path, &a, &id),
            registry.open(&path, &b, &other)
        );
        let rt = first.unwrap();
        let second = second.unwrap();
        let shared = registry.open(&path, &b, &id).await.unwrap();
        assert!(Arc::ptr_eq(&rt, &shared));
        let before = rt.revision();
        rt.observe(json!({"method":"item/agentMessage/delta","params":{"threadId":id}}));
        assert!(rt.check(before).is_ok());
        rt.observe(json!({"method":"turn/started","params":{"threadId":id}}));
        assert!(rt.check(before).is_err());
        let v1 = rt.bind(&a).unwrap();
        let v2 = shared.bind(&b).unwrap();
        assert!(rt.verify(&b, &v1).is_err());
        rt.release(&v1);
        assert!(rt.verify(&a, &v1).is_err());
        assert!(
            tokio::time::timeout(Duration::from_millis(10), rt.call("delay", json!(0)))
                .await
                .is_err()
        );
        assert_eq!(rt.call("prompt", json!(id)).await.unwrap(), id);
        assert_eq!(rt.snapshot.lock().unwrap().prompts.len(), 1);
        assert!(second.snapshot.lock().unwrap().prompts.is_empty());
        assert!(registry.bound(&b, &id, &v2).is_ok());
        assert!(rt.call("disconnect", Value::Null).await.is_err());
        assert!(registry.bound(&b, &id, &v2).is_err());
        let next = registry.open(&path, &b, &id).await.unwrap();
        assert!(next.verify(&b, &v2).is_err());
        mock.abort();
        std::fs::remove_file(path).unwrap();
    }
}

#[cfg(test)]
mod isolation {
    use super::*;
    use crate::codex::events::Subscription;
    use futures_util::SinkExt;
    use tokio_tungstenite::{
        tungstenite::{protocol::Role, Message},
        WebSocketStream,
    };

    pub(super) async fn pair(
        id: &str,
        user: Option<i64>,
    ) -> (Arc<Runtime>, WebSocketStream<ControlStream>) {
        #[cfg(unix)]
        let (client, server) = tokio::net::UnixStream::pair().unwrap();
        #[cfg(windows)]
        let (client, server) = tokio::io::duplex(4096);
        let ws = WebSocketStream::from_raw_socket(client, Role::Client, None).await;
        let peer = WebSocketStream::from_raw_socket(server, Role::Server, None).await;
        (Runtime::attach(ws, id, user), peer)
    }

    #[tokio::test]
    async fn same_thread_distinct_accounts() {
        #[cfg(windows)]
        if std::env::var_os("JMUX_TEST_VIEW_CHILD").is_none() {
            let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
            std::fs::create_dir(&root).unwrap();
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "codex::runtime::isolation::same_thread_distinct_accounts",
                ])
                .env("JMUX_TEST_VIEW_CHILD", "1")
                .env("JMUX_WORKSPACE_HOME", &root)
                .env_remove("JMUX_WORKSPACE_ROOTS")
                .status()
                .unwrap();
            std::fs::remove_dir(root).unwrap();
            assert!(result.success());
            return;
        }
        let (state, dir) = crate::tests::test_state();
        let a = Session {
            user: state.db.ensure_owner_user(),
            credential_id: Some("same".into()),
            expires_at_seconds: i64::MAX,
            version: 1,
        };
        let b = Session {
            user: state
                .db
                .create_user("other", "disabled:passkey-only")
                .unwrap(),
            ..a.clone()
        };
        let id = uuid::Uuid::new_v4().to_string();
        let (first, mut peer_a) = pair(&id, Some(a.user.id)).await;
        let (second, mut peer_b) = pair(&id, Some(b.user.id)).await;
        let (probe, _) = pair(&id, None).await;
        assert!(probe.bind(&a).is_err());
        assert!(first.bind(&b).is_err());
        first.watch_completion(&state, b.user.id, true);
        assert!(first.recipient.get().is_none());
        assert!(first.snapshot.lock().unwrap().active_since.is_none());
        let registry = &state.codex.registry;
        for (session, rt) in [(&a, &first), (&b, &second)] {
            #[cfg(windows)]
            {
                assert!(rt.bind(session).is_err());
                rt.pin_workspace(crate::config::workspace_home().to_str().unwrap())
                    .unwrap();
            }
            registry.0.lock().unwrap().insert(
                (session.user.id, id.clone()),
                Arc::new(OnceCell::new_with(Some(rt.clone()))),
            );
        }
        let view_a = first.bind(&a).unwrap();
        let view_b = second.bind(&b).unwrap();
        assert!(first.verify(&b, &view_a).is_err());
        assert!(second.verify(&b, &view_a).is_err());
        let request =
            |view: &str| json!({"threadId":id,"attachment":view,"protocolVersion":1,"revision":0});
        assert!(Subscription::open(&state, b.clone(), &request(&view_a)).is_err());
        assert!(Subscription::open(&state, a.clone(), &request(&view_b)).is_err());
        let (mut sub_a, _) = Subscription::open(&state, a.clone(), &request(&view_a)).unwrap();
        let (mut sub_b, _) = Subscription::open(&state, b.clone(), &request(&view_b)).unwrap();
        let delta = |thread: &str, text: &str| {
            Message::text(json!({"method":"item/agentMessage/delta","params":{"threadId":thread,"delta":text}}).to_string())
        };
        peer_a.send(delta("other-thread", "wrong")).await.unwrap();
        peer_a.send(Message::text(json!({"method":"turn/started","params":{"threadId":id,"turn":{"id":"hidden","threadId":"other-thread"}}}).to_string())).await.unwrap();
        peer_b.send(Message::text(json!({"method":"item/commandExecution/requestApproval","id":3,"params":{"threadId":"other-thread"}}).to_string())).await.unwrap();
        peer_a.send(delta(&id, "first")).await.unwrap();
        peer_b.send(delta(&id, "second")).await.unwrap();
        let (fa, fb) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(sub_a.next(), sub_b.next())
        })
        .await
        .unwrap();
        assert_eq!(fa["delta"], "first");
        assert_eq!(fb["delta"], "second");
        assert_eq!(fa["revision"], 1);
        assert_eq!(fb["revision"], 1);
        assert!(second.snapshot.lock().unwrap().prompts.is_empty());
        first
            .events
            .send(json!({"threadId":"wrong","revision":2,"delta":"wrong"}))
            .unwrap();
        assert_eq!(
            sub_a.next().await,
            json!({"kind":"task.resync_required","threadId":id})
        );
        first.release(&view_a);
        assert!(!sub_a.valid());
        assert!(sub_b.valid());
        drop(state);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(all(test, windows))]
#[path = "windows_tasks.rs"]
mod windows_tasks;

#[cfg(all(test, windows))]
#[path = "windows_interactions.rs"]
mod windows_interactions;
