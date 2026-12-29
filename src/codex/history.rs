use super::{
    runtime::{stale, Runtime},
    *,
};
use serde_json::json;
use std::collections::HashSet;

#[cfg(windows)]
#[path = "windows_activity.rs"]
mod activity;

pub(super) fn scope(cursor: Option<&str>) -> Value {
    #[cfg(windows)]
    if crate::windows_tray::automatic_projects() {
        return json!({"cursor":cursor,"limit":40,"archived":false,"currentAccountOnly":true,
            "modelProviders":[],"sourceKinds":THREAD_SOURCES,"sortKey":"updated_at"});
    }
    json!({"cursor":cursor,"limit":40,"archived":false,"currentAccountOnly":true,
           "modelProviders":[],"sourceKinds":["cli","vscode","appServer","subAgent","subAgentThreadSpawn","subAgentOther"],"sortKey":"updated_at"})
}
#[cfg(windows)]
fn authorized_rows(page: &Value, loaded: Option<&HashSet<&str>>) -> Result<Vec<Value>, AppError> {
    let mut seen = HashSet::new();
    Ok(page["data"]
        .as_array()
        .ok_or_else(stale)?
        .iter()
        .filter_map(|thread| {
            let id = thread["id"].as_str()?;
            validate_thread_id(id).ok()?;
            if loaded.is_some_and(|ids| !ids.contains(id)) || !seen.insert(id) {
                return None;
            }
            let _pin = crate::workspace::windows::open_thread(thread["cwd"].as_str()?)?;
            Some(summary(thread))
        })
        .collect())
}

#[cfg(windows)]
fn archive_revision(thread: &Value, directory: &str) -> Value {
    use sha2::{Digest, Sha256};
    let identity = json!([thread["id"], thread["cwd"], thread["updatedAt"], directory]);
    json!(format!("{:x}", Sha256::digest(identity.to_string())))
}

fn summary(thread: &Value) -> Value {
    json!({"id":thread["id"],"title":thread["name"].as_str().or(thread["preview"].as_str()),
        "cwd":thread["cwd"],"status":thread["status"]["type"].as_str().or(thread["status"].as_str()),"activeFlags":thread["status"]["activeFlags"],"projectId":thread["projectId"],"updatedAt":thread["updatedAt"],"parentThreadId":thread["parentThreadId"],"agentNickname":thread["agentNickname"],"agentRole":thread["agentRole"]})
}
// Async questions are delivered on agent messages, independently of blocking RPC prompts.
fn async_questions(item: &Value) -> Option<Value> {
    if item["type"] != "agentMessage" {
        return None;
    }
    let questions = item["questions"].as_array()?;
    if questions.is_empty() || questions.len() > 16 {
        return None;
    }
    let mut result = Vec::new();
    for (index, q) in questions.iter().enumerate() {
        let title = q["title"].as_str()?;
        if title.trim().is_empty() || title.len() > 8000 || q["isSecret"] == true {
            return None;
        }
        let mut question = json!({"id":index.to_string(),"question":title,"isOther":true});
        if let Some(options) = q["options"].as_array() {
            if options.len() > 32 {
                return None;
            }
            let mut labels = Vec::new();
            for option in options {
                let label = option.as_str()?;
                if label.trim().is_empty() || label.len() > 4000 {
                    return None;
                }
                labels.push(json!({"label": label}));
            }
            if !labels.is_empty() {
                question["options"] = json!(labels);
            }
        }
        result.push(question);
    }
    Some(json!(result))
}

pub(super) fn pending_questions(messages: &Value, latest: &Value) -> Option<Value> {
    if !latest.is_string() {
        return None;
    }
    for row in messages.as_array()?.iter().rev() {
        if &row["turnId"] != latest || row["type"] == "userMessage" {
            return None;
        }
        if row["questions"].is_array() {
            return Some(
                json!({"kind":"questions","token":format!("async:{}:{}",latest.as_str()?,row["id"].as_str()?),"questions":row["questions"],"description":row["text"]}),
            );
        }
    }
    None
}

#[test]
fn project_unanswered_async_questions_only_for_latest_turn() {
    let mut rows=entries(&json!({"data":[{"turnId":"a","item":{"type":"agentMessage","id":"msg","delivery":"async","questions":[{"title":"Pick","options":["One","Two"],"private":"ignored"},{"title":"Why?","options":null}]}}]}),false).unwrap();
    let card = pending_questions(&json!(rows), &json!("a")).unwrap();
    assert_eq!(card["questions"][0]["options"][1]["label"], "Two");
    assert!(!card.to_string().contains("private"));
    assert!(pending_questions(&json!(rows), &json!("b")).is_none());
    rows.push(json!({"type":"userMessage","turnId":"a"}));
    assert!(pending_questions(&json!(rows), &json!("a")).is_none());
}

pub(super) fn entries(page: &Value, legacy: bool) -> Result<Vec<Value>, AppError> {
    let mut seen = HashSet::new();
    let mut list = Vec::new();
    for row in page["data"].as_array().ok_or_else(stale)?.iter().rev() {
        let (turn, items) = if legacy {
            (
                &row["id"],
                row["items"].as_array().ok_or_else(stale)?.as_slice(),
            )
        } else {
            (&row["turnId"], std::slice::from_ref(&row["item"]))
        };
        for item in items {
            let id = item["id"].as_str().ok_or_else(stale)?;
            if !seen.insert((turn.as_str().ok_or_else(stale)?, id)) {
                continue;
            }
            // 仅向时间线投影服务端提供的摘要，避免通用消息映射带出原始内容。
            if item["type"] == "reasoning" {
                let summary: Vec<_> = item["summary"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(64)
                    .map(|part| {
                        part.as_str()
                            .unwrap_or_default()
                            .chars()
                            .take(16384)
                            .collect::<String>()
                    })
                    .collect();
                list.push(json!({"turnId":turn,"id":id,"type":"reasoning","summary":summary}));
                continue;
            }
            if let Some(questions) = async_questions(item) {
                list.push(json!({"turnId":turn,"id":id,"type":"agentMessage","text":item["text"],"questions":questions}));
                continue;
            }
            list.push(json!({"turnId":turn,"id":id,"type":item["type"],"images":super::images::references(item),"content":item["content"].as_array().map(|parts|parts.iter().filter(|p|p["type"]=="text").map(|p|json!({"text":p["text"]})).collect::<Vec<_>>()),"text":item["text"],"name":item["name"],"command":item["command"].as_str().map(|s|s.chars().take(16384).collect::<String>()),"output":item["aggregatedOutput"].as_str().map(|s|s.chars().take(32768).collect::<String>()),"commandStatus":item["status"],"exitCode":item["exitCode"],"changes":item["changes"].as_array().map(|changes| changes.iter().take(50).map(|c| json!({"path":c["path"],"kind":c["kind"],"diff":c["diff"].as_str().map(|v|v.chars().take(32768).collect::<String>())})).collect::<Vec<_>>()),"agentTool":item["tool"],"receiverThreadIds":item["receiverThreadIds"],"agentsStates":item["agentsStates"],"agentThreadId":item["agentThreadId"],"agentPath":item["agentPath"],"agentKind":item["kind"]}));
        }
    }
    Ok(list)
}
impl Runtime {
    pub async fn current(&self) -> Result<Value, AppError> {
        if let Some(agent) = self.agent.get() {
            return agent.current(self).await;
        }
        #[cfg(windows)]
        if let Some(scope) = &self.remote {
            return scope.current(self).await;
        }
        let mut params = scope(None);
        params["includedThreadIds"] = json!([self.thread]);
        params["useStateDbOnly"] = json!(true);
        params["limit"] = json!(1);
        let catalog = self.call("thread/list", params).await?;
        let row = &catalog["data"][0];
        // loaded/list 和 thread/read 无账号过滤参数。没有通过当前账号目录时不能回退到它们。
        #[cfg(windows)]
        let _pin = {
            if row["id"] != self.thread {
                let unavailable = || AppError::new(404, "TASK_NOT_FOUND", "Unknown task.");
                let Some(created) = self.created.get() else {
                    return Err(unavailable());
                };
                let mut thread = self
                    .call("thread/read", json!({"threadId":self.thread}))
                    .await?["thread"]
                    .take();
                if !created.matches(&self.thread, &thread) {
                    return Err(unavailable());
                }
                self.pin_workspace(thread["cwd"].as_str().ok_or_else(stale)?)?;
                if !thread["name"].is_string() {
                    thread["name"] = json!(created.name);
                }
                return Ok(thread);
            }
            if let Some(created) = self.created.get() {
                created.indexed();
            }
            self.pin_workspace(row["cwd"].as_str().ok_or_else(stale)?)?
        };
        if row["id"] == self.thread && row["status"]["type"] == "notLoaded" {
            #[cfg(windows)]
            let mut stored = row.clone();
            #[cfg(not(windows))]
            let stored = row.clone();
            #[cfg(windows)]
            if activity::external(row, &activity::candidates(false).await.running) {
                // 索引状态可能落后于桌面。仅当前共享端点确认同一线程、目录和活动状态时才接入。
                let live = self
                    .call(
                        "thread/read",
                        json!({"threadId":self.thread,"includeTurns":false}),
                    )
                    .await;
                if let Ok(mut response) = live {
                    let thread = &mut response["thread"];
                    if thread["id"] == self.thread
                        && thread["cwd"] == row["cwd"]
                        && thread["status"]["type"] == "active"
                    {
                        return Ok(thread.take());
                    }
                }
                stored["externalRunning"] = json!(true);
            }
            return Ok(stored);
        }
        let mut cursor = Value::Null;
        for _ in 0..64 {
            let page = self
                .call("thread/loaded/list", json!({"cursor":cursor,"limit":50}))
                .await?;
            if page["data"]
                .as_array()
                .is_some_and(|ids| ids.iter().any(|v| v == &self.thread))
            {
                let result = self
                    .call("thread/read", json!({"threadId":self.thread}))
                    .await?;
                let thread = &result["thread"];
                if thread["id"] == self.thread && thread["status"]["type"] != "notLoaded" {
                    #[cfg(windows)]
                    let _actual = self.pin_workspace(thread["cwd"].as_str().ok_or_else(stale)?)?;
                    return Ok(thread.clone());
                }
                break;
            }
            cursor = page["nextCursor"].clone();
            if cursor.is_null() {
                break;
            }
        }
        Err(stale())
    }
    pub async fn latest(&self) -> Result<Value, AppError> {
        let result=self.call("thread/turns/list",json!({"threadId":self.thread,"limit":1,"sortDirection":"desc","itemsView":"notLoaded"})).await;
        match result {
            Ok(page) if page["data"].is_array() => Ok(page["data"][0].clone()),
            Ok(_) => Err(stale()),
            Err(e) if e.code.as_deref() == Some("UNMATERIALIZED") => Ok(Value::Null),
            Err(e) => Err(e),
        }
    }
    pub async fn page(&self, legacy: bool, cursor: Option<&str>) -> Result<Value, AppError> {
        let mut params =
            json!({"threadId":self.thread,"cursor":cursor,"limit":40,"sortDirection":"desc"});
        let method = if legacy {
            params["itemsView"] = json!("full");
            params["limit"] = json!(5);
            "thread/turns/list"
        } else {
            "thread/items/list"
        };
        let page = self.call(method, params).await?;
        Ok(json!({"messages":entries(&page,legacy)?,"nextCursor":page["nextCursor"]}))
    }
}
impl CodexTasks {
    #[cfg(windows)]
    pub async fn list_for(
        &self,
        session: &Session,
        cursor: Option<&str>,
        limit: usize,
    ) -> Result<Value, AppError> {
        let limit = limit.min(100);
        let page = self
            .rpc("thread/loaded/list", json!({"limit":limit,"cursor":cursor}))
            .await?;
        let ids: HashSet<_> = page["data"]
            .as_array()
            .ok_or_else(stale)?
            .iter()
            .filter_map(Value::as_str)
            .filter(|id| validate_thread_id(id).is_ok())
            .take(limit)
            .collect();
        let signals = activity::candidates(true).await;
        let mut wanted = ids.clone();
        if cursor.is_none() {
            wanted.extend(signals.running.iter().map(String::as_str));
            wanted.extend(signals.goals.keys().map(String::as_str));
        }
        let wanted = wanted.into_iter().collect::<Vec<_>>();
        let mut tasks = Vec::new();
        // 私有索引仅给出状态。分批通过官方账号目录和授权工作区复核后，才能向前端展示。
        for batch in wanted.chunks(100) {
            let mut params = scope(None);
            params["limit"] = json!(batch.len());
            params["includedThreadIds"] = json!(batch);
            params["useStateDbOnly"] = json!(true);
            let visible = self.rpc("thread/list", params).await?;
            let permitted = batch.iter().copied().collect();
            for mut row in authorized_rows(&visible, Some(&permitted))? {
                let id = row["id"].as_str().ok_or_else(stale)?;
                let goal = signals.goals.get(id);
                let loaded = ids.contains(id);
                if !loaded && activity::external(&row, &signals.running) {
                    row["externalRunning"] = json!(true);
                    row["status"] = json!("active");
                } else if !loaded && (goal.is_none() || row["status"] != "notLoaded") {
                    continue;
                }
                if let Some(goal) = goal {
                    row["goalStatus"] = json!(goal);
                }
                tasks.push(row);
            }
        }
        for id in ids {
            let Some(created) = self.registry.created(session.user.id, id) else {
                continue;
            };
            if tasks.iter().any(|t| t["id"] == id) {
                created.indexed();
                continue;
            }
            let read = self.rpc("thread/read", json!({"threadId":id})).await?;
            let thread = &read["thread"];
            if created.matches(id, thread) {
                let mut row = summary(thread);
                if !row["title"].is_string() {
                    row["title"] = json!(created.name);
                }
                tasks.push(row);
            }
        }
        super::remote::label_local_tasks(&self.socket_path, &mut tasks).await;
        Ok(json!({"tasks":tasks,"nextCursor":page["nextCursor"]}))
    }

    #[cfg(not(windows))]
    pub async fn list_for(
        &self,
        _session: &Session,
        cursor: Option<&str>,
        limit: usize,
    ) -> Result<Value, AppError> {
        let value = self
            .rpc("thread/loaded/list", json!({"limit":limit,"cursor":cursor}))
            .await?;
        let mut tasks = vec![];
        for id in value["data"]
            .as_array()
            .ok_or_else(stale)?
            .iter()
            .filter_map(Value::as_str)
            .take(limit)
        {
            let row = self.detail(id).await?;
            if row["id"] == id {
                tasks.push(summary(&row));
            }
        }
        Ok(json!({"tasks":tasks,"nextCursor":value["nextCursor"]}))
    }
    pub async fn catalog(&self, cursor: Option<&str>, archived: bool) -> Result<Value, AppError> {
        let mut params = scope(cursor);
        params["archived"] = json!(archived);
        let page = self.rpc("thread/list", params).await?;
        #[cfg(windows)]
        let tasks = {
            let mut rows = authorized_rows(&page, None)?;
            if archived {
                for row in &mut rows {
                    let dir = crate::workspace::windows::open_thread(
                        row["cwd"].as_str().ok_or_else(stale)?,
                    )
                    .ok_or_else(stale)?;
                    row["archiveRevision"] = archive_revision(row, &dir.id);
                }
            }
            super::remote::label_local_tasks(&self.socket_path, &mut rows).await;
            rows
        };
        #[cfg(not(windows))]
        let tasks: Vec<_> = page["data"]
            .as_array()
            .ok_or_else(stale)?
            .iter()
            .map(summary)
            .collect();
        Ok(json!({"tasks":tasks,"nextCursor":page["nextCursor"]}))
    }
    #[cfg(windows)]
    pub(crate) async fn manage_windows_archive(
        &self,
        id: &str,
        delete: bool,
        body: &Value,
        verify: impl FnOnce() -> Result<(), AppError>,
    ) -> Result<Value, AppError> {
        let mut params = scope(None);
        params["archived"] = json!(true);
        params["includedThreadIds"] = json!([id]);
        params["useStateDbOnly"] = json!(true);
        let page = self.rpc("thread/list", params).await?;
        let row = page["data"]
            .as_array()
            .and_then(|rows| rows.iter().find(|r| r["id"] == id))
            .ok_or_else(stale)?;
        if !matches!(row["status"]["type"].as_str(), Some("idle" | "notLoaded"))
            || row["cwd"] != body["expectedRoot"]
        {
            return Err(stale());
        }
        let dir = crate::workspace::windows::open_thread(row["cwd"].as_str().ok_or_else(stale)?)
            .ok_or_else(stale)?;
        if archive_revision(row, &dir.id) != body["archiveRevision"] {
            return Err(stale());
        }
        if delete {
            // 工作区逐级只共享读。若固定了 CODEX_HOME，官方 CLI 在删除线程后
            // 无法替换名称索引，必须在任何删除写入前拒绝这类目录。
            let home = self
                .socket_path
                .parent()
                .and_then(|p| p.parent())
                .ok_or_else(stale)?;
            if dir
                .path
                .ancestors()
                .any(|p| p.as_os_str().eq_ignore_ascii_case(home.as_os_str()))
            {
                return Err(AppError::new(
                    409,
                    "CODEX_HOME_CONFLICT",
                    "工作区位于 Codex 配置目录内，请在本机管理该线程。",
                ));
            }
        }
        let method = if delete {
            "thread/delete"
        } else {
            "thread/unarchive"
        };
        let result = self
            .rpc_checked(
                method,
                json!({"threadId":id}),
                std::time::Duration::from_secs(15),
                verify,
            )
            .await;
        drop(dir);
        result
    }
    #[cfg(not(windows))]
    pub async fn manage_archived(&self, id: &str, delete: bool) -> Result<Value, AppError> {
        let mut params = scope(None);
        params["archived"] = json!(true);
        params["includedThreadIds"] = json!([id]);
        params["useStateDbOnly"] = json!(true);
        let page = self.rpc("thread/list", params).await?;
        if !page["data"].as_array().is_some_and(|rows| {
            rows.iter().any(|row| {
                row["id"] == id
                    && matches!(row["status"]["type"].as_str(), Some("idle" | "notLoaded"))
            })
        }) {
            return Err(stale());
        }
        self.rpc(
            if delete {
                "thread/delete"
            } else {
                "thread/unarchive"
            },
            json!({"threadId":id}),
        )
        .await
    }
    pub async fn view(&self, session: &Session, id: &str) -> Result<Value, AppError> {
        self.snapshot_for(session, id, None).await
    }
    pub async fn snapshot_for(
        &self,
        session: &Session,
        id: &str,
        existing: Option<&str>,
    ) -> Result<Value, AppError> {
        let rt = match existing {
            Some(view) => self.registry.bound(session, id, view)?,
            None => self.registry.open(&self.socket_path, session, id).await?,
        };
        if existing.is_none() {
            if let Some(binding) = self.agents.lookup(session.user.id, id) {
                binding.bind(&rt)?;
            }
        }
        // 在读取状态之前记录基准，避免轮次在读取中结束却把旧状态标为最新。
        let revisions = || {
            let s = rt.snapshot.lock().unwrap();
            (s.control, s.sequence)
        };
        let (mut rev, mut sequence) = revisions();
        let mut thread = rt.current().await?;
        #[cfg(windows)]
        let _pin = rt.verify_workspace()?;
        if thread["status"]["type"] != "notLoaded" && rt.subscribed.get().is_none() {
            rt.subscribed
                .get_or_try_init(|| async {
                    match rt
                        .call("thread/resume", json!({"threadId":id,"excludeTurns":true}))
                        .await
                    {
                        Ok(res) if res["thread"]["id"] == id => {
                            #[cfg(windows)]
                            rt.pin_workspace(res["thread"]["cwd"].as_str().ok_or_else(stale)?)?;
                            Ok(())
                        }
                        Ok(_) => Err(stale()),
                        Err(e) if e.code.as_deref() == Some("UNMATERIALIZED") => Ok(()),
                        Err(e) => Err(e),
                    }
                })
                .await?;
            (rev, sequence) = revisions();
            thread = rt.current().await?;
        }
        let latest = rt.latest().await?;
        let mut result = summary(&thread);
        let page = if latest.is_null() {
            json!({"messages":[],"nextCursor":null})
        } else {
            rt.page(thread["historyMode"] == "legacy", None).await?
        };
        if rev != rt.snapshot.lock().unwrap().control {
            return Err(stale());
        }
        result["revision"] = json!(sequence);
        result["messages"] = page["messages"].clone();
        result["nextCursor"] = page["nextCursor"].clone();
        result["attachment"] = match existing {
            Some(view) => {
                rt.verify(session, view)?;
                json!(view)
            }
            None => json!(rt.bind(session)?),
        };
        result["lastStoredTurnId"] = latest["id"].clone();
        result["activeTurnId"] = if latest["status"] == "inProgress" && result["status"] == "active"
        {
            latest["id"].clone()
        } else {
            Value::Null
        };
        let snap = rt.snapshot.lock().unwrap();
        result["prompts"] = json!(snap.prompts.values().map(prompts::card).collect::<Vec<_>>());
        if snap.prompts.is_empty() && latest["status"] != "interrupted" {
            result["asyncQuestion"] = json!(pending_questions(&result["messages"], &latest["id"])
                .filter(|q| q["token"].as_str() != snap.answered_question.as_deref()));
        }
        result["interruption"] = if latest["status"] == "interrupted" {
            json!("interrupted")
        } else if latest["status"] == "inProgress"
            && snap.interrupt.as_deref() == latest["id"].as_str()
        {
            json!("requested")
        } else {
            Value::Null
        };
        if thread["externalRunning"] == true {
            result["externalRunning"] = json!(true);
            result["status"] = json!("active");
            result["activeTurnId"] = Value::Null;
            result["asyncQuestion"] = Value::Null;
            result["interruption"] = Value::Null;
        }
        result["actions"] = if thread["externalRunning"] != true
            && crate::capabilities::Capability::Task.enabled()
        {
            json!(["send"])
        } else {
            json!([])
        };
        Ok(result)
    }
    pub async fn history(
        &self,
        session: &Session,
        id: &str,
        cursor: &str,
        view: &str,
    ) -> Result<Value, AppError> {
        let rt = self.registry.bound(session, id, view)?;
        let thread = rt.current().await?;
        #[cfg(windows)]
        let _pin = rt.verify_workspace()?;
        let page = rt
            .page(thread["historyMode"] == "legacy", Some(cursor))
            .await?;
        rt.verify(session, view)?;
        Ok(page)
    }
}
#[test]
fn reasoning_history_only_projects_summary_in_both_formats() {
    let item = json!({"id":"r","type":"reasoning","summary":["检查配置","验证结果"],
        "content":[{"type":"text","text":"private"}],"text":"private","encryptedContent":"private"});
    let expected =
        json!({"turnId":"t","id":"r","type":"reasoning","summary":["检查配置","验证结果"]});
    for (legacy, row) in [
        (false, json!({"turnId":"t","item":item})),
        (true, json!({"id":"t","items":[item]})),
    ] {
        assert_eq!(
            entries(&json!({"data":[row]}), legacy).unwrap(),
            std::slice::from_ref(&expected)
        );
    }
}
#[test]
fn command_history_includes_visible_execution_details() {
    let page = json!({"data":[{"turnId":"turn","item":{"id":"cmd","type":"commandExecution","command":"printf hello","aggregatedOutput":"hello","status":"completed","exitCode":0}}]});
    let rows = entries(&page, false).unwrap();
    assert_eq!(rows[0]["command"], "printf hello");
    assert_eq!(rows[0]["output"], "hello");
    assert_eq!(rows[0]["exitCode"], 0);
}
#[test]
fn legacy_order_and_duplicates() {
    let page = json!({"data":[{"id":"b","items":[{"id":"3"}]},{"id":"a","items":[{"id":"1"},{"id":"1"},{"id":"2"}]}]});
    let ids: Vec<_> = entries(&page, true)
        .unwrap()
        .into_iter()
        .map(|m| m["id"].clone())
        .collect();
    assert_eq!(ids, ["1", "2", "3"]);
}
#[cfg(all(test, unix))]
#[tokio::test]
async fn saved_history_never_resumes() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let socket_path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let listener = tokio::net::UnixListener::bind(&socket_path).unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let thread = id.clone();
    let (done, wait) = tokio::sync::oneshot::channel();
    let mock = tokio::spawn(async move {
        let mut ws = tokio_tungstenite::accept_async(listener.accept().await.unwrap().0)
            .await
            .unwrap();
        let mut pages = 0;
        let mut changed = false;
        while let Some(Ok(Message::Text(raw))) = ws.next().await {
            let v: Value = serde_json::from_str(&raw).unwrap();
            let result = match v["method"].as_str().unwrap() {
                "initialize" => json!({}),
                "initialized" => continue,
                "thread/list" => {
                    if !changed {
                        // 初次读取正在进行，此时控制端通知状态发生变化。
                        ws.send(Message::text(
                            json!({"method":"thread/status/changed",
                            "params":{"threadId":thread,"status":{"type":"idle"}}})
                            .to_string(),
                        ))
                        .await
                        .unwrap();
                        changed = true;
                    }
                    json!({"data":[{"id":thread,"status":{"type":"notLoaded"}}]})
                }
                "thread/turns/list" => json!({"data":[{"id":"last","status":"completed"}]}),
                "thread/items/list" => {
                    pages += 1;
                    assert_eq!(v["params"]["cursor"].is_null(), pages <= 2);
                    json!({"data":[{"turnId":"last","item":{"id":"item","text":"hello"}}],"nextCursor":"more"})
                }
                _ => panic!("unexpected RPC"),
            };
            ws.send(Message::text(
                json!({"id":v["id"],"result":result}).to_string(),
            ))
            .await
            .unwrap();
            if pages == 3 {
                break;
            }
        }
        assert_eq!(pages, 3);
        let _ = wait.await;
    });
    let tasks = CodexTasks {
        registry: Default::default(),
        agents: Default::default(),
        socket_path: socket_path.clone(),
    };
    let session = Session {
        user: crate::db::User {
            id: 1,
            username: "test".into(),
        },
        credential_id: None,
        version: 0,
        expires_at_seconds: 0,
    };
    let changed = tasks.view(&session, &id).await.unwrap_err();
    assert_eq!(changed.code.as_deref(), Some("CODEX_STALE"));
    let page = tasks.view(&session, &id).await.unwrap();
    assert_eq!(page["messages"][0]["text"], "hello");
    let next = tasks
        .history(&session, &id, "more", page["attachment"].as_str().unwrap())
        .await;
    done.send(()).unwrap();
    mock.await.unwrap();
    std::fs::remove_file(socket_path).unwrap();
    assert_eq!(next.unwrap()["messages"][0]["id"], "item");
}

#[cfg(all(test, windows))]
#[path = "windows_history.rs"]
mod windows_history;
