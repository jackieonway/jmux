//! 控制连接与只读列表分开。一个远程工作区的同一线程共用事件流、写队列和审批令牌。
use super::*;
use crate::{
    auth::Session,
    capabilities::Capability,
    codex::{
        actions::{invalid as bad_request, validate_turn, Permit},
        prompts,
        runtime::{busy, stale, Runtime},
        CodexTasks,
    },
};
use axum::body::Bytes;
use std::{collections::HashMap, path::PathBuf, sync::Mutex};
use tokio::sync::OnceCell;

pub(in crate::codex) struct Scope {
    id: String,
    cwd: String,
    account: bool,
    drives: OnceCell<Vec<String>>,
    home: PathBuf,
    pub(super) remote_codex_home: Option<String>,
    options: Mutex<(Value, Value)>,
    // 只有本连接刚新建的空白会话可能暂未进入账号目录，首次索引后立即丢弃凭据。
    unindexed: Mutex<Option<(i64, String)>>,
}

impl Scope {
    pub(super) fn for_folder(
        client: &CodexTasks,
        p: &catalog::Workspace,
        cwd: &str,
    ) -> Result<Self, AppError> {
        if !p.contains(cwd) {
            return Err(denied());
        }
        Ok(Self {
            id: p.id.clone(),
            account: p.account,
            drives: OnceCell::new(),
            remote_codex_home: None,
            options: Mutex::default(),
            unindexed: Mutex::default(),
            cwd: cwd.to_owned(),
            home: client
                .socket_path
                .parent()
                .and_then(|p| p.parent())
                .ok_or_else(denied)?
                .to_owned(),
        })
    }
    pub(super) async fn remember_created(rt: &Runtime, thread: &Value) -> Result<(), AppError> {
        let scope = rt.remote.as_ref().ok_or_else(stale)?;
        // 与本机一致，使用首次回读的创建时间，避免 thread/start 恰好跨秒。
        let reply = rt
            .call(
                "thread/read",
                json!({"threadId":rt.thread,"includeTurns":false}),
            )
            .await?;
        let actual = &reply["thread"];
        if actual["id"] != rt.thread
            || actual["cwd"] != scope.cwd
            || actual["modelProvider"] != thread["modelProvider"]
        {
            return Err(stale());
        }
        *scope.unindexed.lock().unwrap() = Some((
            actual["createdAt"].as_i64().ok_or_else(stale)?,
            thread["modelProvider"].as_str().ok_or_else(stale)?.into(),
        ));
        Ok(())
    }
    pub(in crate::codex) fn selected(&self, model: Value, effort: Value) {
        *self.options.lock().unwrap() = (model, effort);
    }

    // 绑定视图与真正写入连接前复核最新桌面项目映射。
    pub(in crate::codex) fn verify(&self) -> Result<(), AppError> {
        if catalog::load(&self.home).is_some_and(|rows| {
            rows.iter()
                .any(|p| p.id == self.id && p.readable() && p.writable() && p.contains(&self.cwd))
        }) {
            Ok(())
        } else {
            Err(stale())
        }
    }

    // 仅供已记录的工具图片使用，浏览器不能指定来源主机或授权根。
    pub(super) fn image_root(&self, path: &str) -> Option<(String, String)> {
        let rows = catalog::load(&self.home)?;
        let current = rows
            .iter()
            .find(|p| p.id == self.id && p.writable() && p.readable())?;
        if current.account {
            if !current.contains(path) || path.starts_with('/') != self.cwd.starts_with('/') {
                return None;
            }
            return Some((current.id.clone(), folders::root(path)?.to_owned()));
        }
        let root = rows
            .iter()
            .filter(|p| {
                p.host_key == current.host_key
                    && p.writable()
                    && p.readable()
                    && folders::within(&p.cwd, path)
            })
            .max_by_key(|p| p.cwd.len())?;
        Some((root.id.clone(), root.cwd.clone()))
    }

    pub(in crate::codex) async fn current(&self, rt: &Runtime) -> Result<Value, AppError> {
        let mut params = json!({"cwd":self.cwd,"currentAccountOnly":true,"archived":false,
            "includedThreadIds":[rt.thread],"limit":1,"modelProviders":[]});
        if self.account {
            params["sourceKinds"] = json!(crate::codex::THREAD_SOURCES);
        }
        let page = rt.call("thread/list", params).await?;
        let row = &page["data"][0];
        let pending = if row["id"] == rt.thread && row["cwd"] == self.cwd {
            self.unindexed.lock().unwrap().take();
            false
        } else if page["data"].as_array().is_some_and(Vec::is_empty)
            && self.unindexed.lock().unwrap().is_some()
        {
            true
        } else {
            return Err(stale());
        };
        if row["status"]["type"] == "notLoaded" && rt.subscribed.get().is_none() {
            return Ok(row.clone());
        }
        let mut res = rt
            .call(
                "thread/read",
                json!({"threadId":rt.thread,"includeTurns":false}),
            )
            .await?;
        let t = res["thread"].take();
        if t["id"] != rt.thread || t["cwd"] != self.cwd || t["status"]["type"] == "notLoaded" {
            return Err(stale());
        }
        if pending
            && !self
                .unindexed
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|(time, provider)| {
                    t["createdAt"] == *time
                        && t["modelProvider"] == *provider
                        && matches!(t["status"]["type"].as_str(), Some("active" | "idle"))
                })
        {
            return Err(stale());
        }
        Ok(self.with_options(t))
    }

    pub(in crate::codex) fn with_options(&self, mut t: Value) -> Value {
        let (model, effort) = self.options.lock().unwrap().clone();
        if t["model"].is_null() {
            t["model"] = model;
        }
        if t["reasoningEffort"].is_null() {
            t["reasoningEffort"] = effort;
        }
        if t["historyMode"].is_null() {
            t["historyMode"] = json!("legacy");
        }
        t
    }
}

type Key = (i64, String, String);
type Slot = Arc<OnceCell<Arc<Runtime>>>;
#[derive(Default)]
pub(in crate::codex) struct Registry {
    slots: Mutex<HashMap<Key, Slot>>,
    archive_versions: Mutex<HashMap<String, uuid::Uuid>>,
}

impl Registry {
    // 官方更新时间精度为秒。恢复后立即重新归档时也不能接受上次的删除确认。
    pub(super) fn archive_version(&self, ws: &str) -> uuid::Uuid {
        let mut versions = self.archive_versions.lock().unwrap();
        if versions.len() >= 128 && !versions.contains_key(ws) {
            versions.clear();
        }
        *versions.entry(ws.into()).or_insert_with(uuid::Uuid::new_v4)
    }

    pub(super) fn archive_changed(&self, ws: &str) {
        self.archive_versions.lock().unwrap().remove(ws);
    }

    pub(in crate::codex) fn release_device(&self, device: Option<&str>) {
        for slot in self.slots.lock().unwrap().values() {
            if let Some(rt) = slot.get() {
                rt.release_device(device);
            }
        }
    }
    pub(super) fn register(
        &self,
        user: i64,
        project: &str,
        key: &str,
        rt: Arc<Runtime>,
    ) -> Result<(), AppError> {
        let slot = self.slot((user, project.into(), key.into()), true)?;
        slot.set(rt).map_err(|_| stale())
    }
    fn slot(&self, key: Key, open: bool) -> Result<Slot, AppError> {
        let mut map = self.slots.lock().unwrap();
        map.retain(|_, slot| {
            slot.get()
                .map_or_else(|| Arc::strong_count(slot) > 1, |rt| rt.live())
        });
        if let Some(slot) = map.get(&key) {
            return Ok(slot.clone());
        }
        if !open {
            return Err(stale());
        }
        if map.len() >= 12 {
            return Err(busy());
        }
        Ok(map.entry(key).or_default().clone())
    }
}

async fn connect(
    client: &CodexTasks,
    user: i64,
    p: &catalog::Workspace,
    key: &str,
) -> Result<Arc<Runtime>, AppError> {
    let mut connection = p.connect().await?;
    if let Some(binding) = client.agents.lookup(user, key) {
        let known_folder = if p.wsl.is_some() {
            p.contains(&binding.cwd)
        } else {
            p.account || p.paths.contains(&binding.cwd)
        };
        if thread_key(
            &p.id,
            &binding.id,
            &binding.cwd,
            p.direct_thread_lookup(),
            false,
        ) != key
            || !known_folder
            || (p.account && (connection.platform == "windows") == binding.cwd.starts_with('/'))
        {
            return Err(denied());
        }
        let scope = Scope::for_folder(client, p, &binding.cwd)?;
        let next = connection.attach(&binding.id, user, scope)?;
        binding.bind(&next)?;
        return Ok(next);
    }
    let (id, cwd, _) = find_thread(&mut connection, p, key, false).await?;
    let scope = Scope::for_folder(client, p, &cwd)?;
    connection.attach(&id, user, scope)
}

async fn subscribe(rt: &Runtime, permit: Permit) -> Result<(), AppError> {
    rt.subscribed
        .get_or_try_init(|| async {
            let before = rt.current().await?;
            if before["status"]["type"] == "notLoaded"
                && rt.latest().await?["status"] == "inProgress"
            {
                return Err(stale());
            }
            let reply = rt
                .dispatch(
                    "thread/resume",
                    json!({"threadId":rt.thread,"excludeTurns":true}),
                    Some(permit),
                )
                .await?;
            let thread = &reply["thread"];
            if thread["id"] != rt.thread || thread["cwd"] != before["cwd"] {
                return Err(stale());
            }
            if let Some(scope) = &rt.remote {
                scope.selected(reply["model"].clone(), reply["reasoningEffort"].clone());
            }
            Ok(())
        })
        .await
        .map(|_| ())
}

async fn snapshot(
    rt: &Runtime,
    session: &Session,
    view: &str,
    key: &str,
    request: &Value,
) -> Result<Value, AppError> {
    // resume 的回复和补发的审批可能交错。只重新读取快照，不重复接入或派发。
    for _ in 0..3 {
        let rev = rt.revision();
        let paged = request["paged"] == true;
        let thread = rt.current().await?;
        let latest = rt.latest().await?;
        rt.verify(session, view)?;
        // 在请求正文前固定版本，传输期间到达的新事件留给下一次刷新。
        let version = {
            let s = rt.snapshot.lock().unwrap();
            if s.control != rev {
                continue;
            }
            digest(json!([
                view,
                key,
                rev,
                s.content,
                s.interrupt,
                s.answered_question,
                thread["status"],
                thread["updatedAt"],
                thread["name"],
                thread["historyMode"],
                latest["id"],
                latest["status"]
            ]))
        };
        if paged && request["action"] == "refresh" && request["historyVersion"] == version {
            return Ok(json!({"unchanged":true,"historyVersion":version,"attachment":view}));
        }
        let legacy = thread["historyMode"] != "paginated";
        let (method, params) = history_params(&rt.thread, legacy, None);
        let page = match rt.call(method, params).await {
            Err(e) if e.code.as_deref() == Some("UNMATERIALIZED") => json!({"data":[]}),
            result => result?,
        };
        check_page(&page, None)?;
        let timeline = Value::Array(crate::codex::history::entries(&page, legacy)?);
        let mut result = if paged {
            json!({})
        } else {
            messages(&page, legacy)?
        };
        rt.verify(session, view)?;
        let s = rt.snapshot.lock().unwrap();
        if s.control != rev {
            continue;
        }
        let active = thread["status"]["type"] == "active"
            && latest["status"] == "inProgress"
            && latest["id"].is_string();
        let turn = if active {
            latest["id"].clone()
        } else {
            Value::Null
        };
        let expected = json!({"expectedTurnId":turn,"lastStoredTurnId":latest["id"]});
        let waiting = s
            .prompts
            .values()
            .filter(|q| active && q["params"]["turnId"] == turn)
            .map(prompts::card)
            .collect::<Vec<_>>();
        let ready = s.prompts.is_empty()
            && validate_turn(&expected, &thread, &latest).is_ok()
            && !(active && s.interrupt.as_deref() == turn.as_str());
        result["prompts"] = json!(waiting);
        result["status"] = json!(remote_status(&thread["status"]));
        result["attachment"] = json!(view);
        result["activeTurnId"] = turn;
        result["lastStoredTurnId"] = latest["id"].clone();
        result["revision"] = json!(rev);
        result["canSend"] = json!(ready);
        result["canInterrupt"] = json!(ready && active);
        let question = if s.prompts.is_empty() && latest["status"] != "interrupted" {
            crate::codex::history::pending_questions(&timeline, &latest["id"])
                .filter(|q| q["token"].as_str() != s.answered_question.as_deref())
        } else {
            None
        };
        let interruption = if latest["status"] == "interrupted" {
            Some("interrupted")
        } else if active && s.interrupt.as_deref() == latest["id"].as_str() {
            Some("requested")
        } else {
            None
        };
        result["view"] = json!({
            "id":key,"title":thread["name"],"cwd":thread["cwd"],"status":thread["status"]["type"],
            "activeFlags":thread["status"]["activeFlags"],"attachment":view,"revision":rev,
            "activeTurnId":result["activeTurnId"],"lastStoredTurnId":latest["id"],
            "actions":if ready {vec!["send","interrupt"]} else {vec![]},
            "messages":timeline, "nextCursor":page["nextCursor"],"prompts":result["prompts"],
            "asyncQuestion":question,"interruption":interruption
        });
        if paged {
            return Ok(json!({"view":result["view"].take(),"historyVersion":version}));
        }
        return Ok(result);
    }
    Err(stale())
}

async fn mutate(
    rt: &Runtime,
    action: &str,
    body: &Value,
    permit: Permit,
) -> Result<Value, AppError> {
    permit.verify(rt)?;
    match action {
        "answer" => {
            let token = body["token"].as_str().ok_or_else(bad_request)?;
            rt.answer_for(token, body, permit).await?;
        }
        "interrupt" => {
            if body.get("expectedTurnId") != body.get("lastStoredTurnId") {
                return Err(stale());
            }
            rt.interrupt(body, permit).await?;
        }
        "send" => {
            let text = body["text"]
                .as_str()
                .filter(|t| !t.trim().is_empty() && t.encode_utf16().count() <= 16000)
                .ok_or_else(bad_request)?;
            let current = rt.current().await?;
            let method = validate_turn(body, &current, &rt.latest().await?)?;
            {
                let s = rt.snapshot.lock().unwrap();
                if !s.prompts.is_empty()
                    || (method == "turn/steer"
                        && s.interrupt.as_deref() == body["expectedTurnId"].as_str())
                {
                    return Err(stale());
                }
            }
            let mut params = json!({"threadId":rt.thread,"input":[{"type":"text","text":text,"text_elements":[]}]});
            if method == "turn/steer" {
                params["expectedTurnId"] = body["expectedTurnId"].clone();
            }
            rt.dispatch(method, params, Some(permit)).await?;
        }
        _ => return Err(bad_request()),
    }
    Ok(json!({"ok":true}))
}

async fn handle(
    state: &Arc<AppState>,
    session: &Session,
    ws: &str,
    key: &str,
    body: &Value,
) -> Result<Value, AppError> {
    let owner = session.credential_id.as_deref().ok_or_else(denied)?;
    let action = body["action"].as_str().ok_or_else(bad_request)?;
    let attach = action == "attach";
    let cap = if action == "answer" {
        Capability::Approval
    } else {
        Capability::Task
    };
    if !cap.enabled() {
        return Err(AppError::new(403, "CONTROL_DISABLED", "控制未开启。"));
    }
    if !valid_id(key) || !valid_id(ws) || !can_read_tasks(state, session.user.id) {
        return Err(denied());
    }
    let client = &state.codex;
    let project = catalog::authorized(state)
        .await?
        .into_iter()
        .find(|p| p.id == ws && p.writable())
        .ok_or_else(denied)?;
    let user = session.user.id;
    let slot = client
        .remote
        .slot((user, ws.to_owned(), key.to_owned()), attach)?;
    let rt = if attach {
        slot.get_or_try_init(|| connect(client, user, &project, key))
            .await?
    } else {
        slot.get().ok_or_else(stale)?
    };
    let permit = |view: &str, revision| Permit {
        state: state.clone(),
        session: session.clone(),
        view: view.into(),
        revision,
        cap,
    };
    if attach {
        let token = rt
            .writes
            .run(owner, "attach", body, async {
                let view = rt.bind(session)?;
                if let Err(e) = subscribe(rt, permit(&view, rt.revision())).await {
                    rt.release(&view);
                    return Err(e);
                }
                Ok(json!(view))
            })
            .await?;
        return snapshot(rt, session, token.as_str().ok_or_else(stale)?, key, body).await;
    }
    let view = body["attachment"].as_str().ok_or_else(bad_request)?;
    rt.verify(session, view)?;
    match action {
        "refresh" => snapshot(rt, session, view, key, body).await,
        "release" => {
            rt.release(view);
            Ok(json!({"ok":true}))
        }
        "send" | "interrupt" | "answer" => {
            let rev = body["revision"].as_u64().ok_or_else(bad_request)?;
            rt.writes
                .run(
                    owner,
                    action,
                    body,
                    mutate(rt, action, body, permit(view, rev)),
                )
                .await
        }
        _ => Err(bad_request()),
    }
}

pub(crate) async fn control(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((ws, key)): Path<(String, String)>,
    raw: Bytes,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let body = match crate::routes::parse_json_body(&raw) {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    let result = tokio::time::timeout(
        Duration::from_secs(22),
        handle(&state, &session, &ws, &key, &body),
    )
    .await;
    if let Err(r) = require_auth(&state, &headers) {
        return r;
    }
    match result {
        Ok(Ok(data)) => Json(data).into_response(),
        Ok(Err(err)) => err.into_response(),
        Err(_) => AppError::new(504, "OUTCOME_UNKNOWN", "请刷新并核对任务状态。").into_response(),
    }
}

mod conversation;
pub(crate) use conversation::{prompt, resource};
