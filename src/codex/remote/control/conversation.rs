//! 共享本地会话的操作语义，视图只在该远程工作区的连接上解析。
use super::*;
use crate::routes::query_params;
use axum::http::{Method, StatusCode, Uri};

pub(crate) async fn resource(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((ws, key, resource)): Path<(String, String, String)>,
    method: Method,
    uri: Uri,
    raw: Bytes,
) -> Response {
    let body = match (method, resource.as_str()) {
        (Method::GET, "models" | "skills" | "goal" | "history" | "agent" | "item-image") => {
            let mut body =
                json!({"attachment":headers.get("x-jmux-view").and_then(|s|s.to_str().ok())});
            for (k, v) in query_params(&uri) {
                if matches!(k.as_str(), "cursor" | "child" | "item" | "index" | "kind") {
                    body[k] = json!(v);
                }
            }
            body
        }
        (
            Method::POST,
            "commands" | "files" | "file" | "messages" | "interrupt" | "archived" | "changes",
        ) => {
            if resource == "changes" && raw.len() > 16 * 1024 {
                return bad_request().into_response();
            }
            match crate::routes::parse_json_body(&raw) {
                Ok(b) => b,
                Err(e) => return e.into_response(),
            }
        }
        _ => return denied().into_response(),
    };
    run(state, headers, ws, key, &resource, body).await
}

pub(crate) async fn prompt(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((ws, key, token)): Path<(String, String, String)>,
    raw: Bytes,
) -> Response {
    let mut body = match crate::routes::parse_json_body(&raw) {
        Ok(b) if b.is_object() => b,
        _ => return bad_request().into_response(),
    };
    body["token"] = json!(token);
    run(state, headers, ws, key, "answer", body).await
}

async fn run(
    state: Arc<AppState>,
    headers: HeaderMap,
    ws: String,
    key: String,
    kind: &str,
    body: Value,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let work = async {
        let device = session.credential_id.as_deref().ok_or_else(denied)?;
        if !valid_id(&ws) || !valid_id(&key) || !can_read_tasks(&state, session.user.id) {
            return Err(denied());
        }
        let projects = catalog::authorized(&state).await?;
        let target = projects
            .iter()
            .find(|p| p.id == ws && p.writable())
            .ok_or_else(denied)?;
        if kind == "archived" {
            if !target.account {
                return Err(denied());
            }
            let value = state
                .launches
                .run(
                    device,
                    &format!("remote-archive:{ws}:{key}"),
                    &body,
                    archive::manage(&state, &session, target, &key, &body),
                )
                .await?;
            return Ok(Json(value).into_response());
        }
        let slot = state
            .codex
            .remote
            .slot((session.user.id, ws.clone(), key.clone()), false)?;
        let rt = slot.get().ok_or_else(stale)?;
        let view = body["attachment"].as_str().ok_or_else(bad_request)?;
        let verify = || {
            rt.verify(&session, view)?;
            rt.remote.as_ref().ok_or_else(stale)?.verify()
        };
        verify()?;
        let response = match kind {
            "models" | "skills" => Json(rt.options(kind).await?).into_response(),
            "goal" => Json(public_goal(rt.goal().await?, &key)).into_response(),
            "agent" => {
                let child = body["child"].as_str().ok_or_else(bad_request)?;
                let binding = crate::codex::agent::Binding::child(rt, child).await?;
                verify()?;
                let child_key = thread_key(
                    &ws,
                    child,
                    &binding.cwd,
                    target.direct_thread_lookup(),
                    false,
                );
                state
                    .codex
                    .agents
                    .remember(session.user.id, &child_key, binding);
                Json(json!({"id":child_key})).into_response()
            }
            "history" => {
                let cursor = body["cursor"]
                    .as_str()
                    .filter(|s| valid_cursor(s))
                    .ok_or_else(bad_request)?;
                let legacy = rt.current().await?["historyMode"] != "paginated";
                let (method, params) = history_params(&rt.thread, legacy, Some(cursor));
                let page = rt.call(method, params).await?;
                check_page(&page, Some(cursor))?;
                let messages = crate::codex::history::entries(&page, legacy)?;
                Json(json!({"messages":messages,"nextCursor":page["nextCursor"]})).into_response()
            }
            "item-image" => {
                let (turn, item) = body["item"]
                    .as_str()
                    .filter(|s| s.len() <= 400)
                    .and_then(|s| s.split_once('/'))
                    .ok_or_else(bad_request)?;
                let index = body["index"]
                    .as_str()
                    .and_then(|s| s.parse::<usize>().ok())
                    .filter(|i| *i < 12000)
                    .ok_or_else(bad_request)?;
                let (mime, data) = rt
                    .image(
                        turn,
                        item,
                        body["kind"].as_str().ok_or_else(bad_request)?,
                        index,
                    )
                    .await
                    .ok_or_else(denied)?;
                crate::routes::phone::secure_image_response(mime, data, "private, no-store")
            }
            "changes" => {
                let current = rt.current().await?;
                let cwd = current["cwd"]
                    .as_str()
                    .filter(|cwd| body["expectedRoot"] == *cwd && target.contains(cwd))
                    .ok_or_else(stale)?;
                let data = super::super::git::inspect(target, cwd, &body).await?;
                if rt.current().await?["cwd"] != cwd {
                    return Err(stale());
                }
                Json(data).into_response()
            }
            "file" | "files" if target.account => {
                let scope = rt.remote.as_ref().ok_or_else(stale)?;
                let browse = kind == "files" && body["browse"] == true;
                let roots = if !scope.cwd.starts_with('/')
                    && (browse || body.get("browseRootId").is_some())
                {
                    scope
                        .drives
                        .get_or_init(|| async {
                            let mut drives = Vec::new();
                            for path in folders::drive_names() {
                                if rt
                                    .call("fs/getMetadata", json!({"path":path}))
                                    .await
                                    .is_ok_and(|meta| folders::is_drive(&meta))
                                {
                                    drives.push(path);
                                }
                            }
                            drives
                        })
                        .await
                        .as_slice()
                } else {
                    &[]
                };
                let root_id = |path: &str| digest(json!(["drive", ws, path]));
                let root = match body.get("browseRootId") {
                    None => None,
                    Some(id) => Some(
                        roots
                            .iter()
                            .find(|path| *id == root_id(path))
                            .ok_or_else(denied)?
                            .as_str(),
                    ),
                };
                let mut value = files::files(rt, &body, kind == "file", root).await?;
                if browse && !scope.cwd.starts_with('/') {
                    value["fileRoots"] = json!(roots
                        .iter()
                        .map(|path| json!({"id":root_id(path),"path":path}))
                        .collect::<Vec<_>>());
                }
                if kind == "file" {
                    files::preview_response(value)?
                } else {
                    Json(value).into_response()
                }
            }
            "file" | "files" => {
                // 不向另一台同名或同盘符的主机发送请求。Linux 仍以会话 cwd 为界。
                let permitted = |p: &catalog::Workspace| {
                    target.windows() && p.windows() && p.host_key == target.host_key && p.writable()
                };
                let root = match body.get("browseRootId") {
                    None => None,
                    Some(id) => Some(
                        projects
                            .iter()
                            .find(|p| id == &p.id && permitted(p))
                            .ok_or_else(denied)?,
                    ),
                };
                let mut value =
                    files::files(rt, &body, kind == "file", root.map(|p| p.cwd.as_str())).await?;
                if let Some(selected) = root {
                    if !catalog::authorized(&state)
                        .await?
                        .iter()
                        .any(|p| p.id == selected.id && permitted(p))
                    {
                        return Err(denied());
                    }
                }
                if kind == "files" && target.windows() && body["browse"] == true {
                    value["fileRoots"] = json!(projects
                        .iter()
                        .filter(|p| permitted(p))
                        .map(|p| json!({"id":p.id,"path":p.cwd}))
                        .collect::<Vec<_>>());
                }
                if kind == "file" {
                    files::preview_response(value)?
                } else {
                    Json(value).into_response()
                }
            }
            "messages" | "interrupt" | "answer" | "commands" => {
                let permit = Permit {
                    session: session.clone(),
                    state: state.clone(),
                    view: view.into(),
                    revision: body["revision"].as_u64().ok_or_else(bad_request)?,
                    cap: if kind == "answer" {
                        Capability::Approval
                    } else {
                        Capability::Task
                    },
                };
                let result = rt
                    .writes
                    .run(device, kind, &body, async {
                        permit.verify(rt)?;
                        match kind {
                            "messages" => {
                                let snap = rt.snapshot.lock().unwrap();
                                if snap.interrupt.is_some()
                                    && snap.interrupt.as_deref() == body["expectedTurnId"].as_str()
                                {
                                    return Err(stale());
                                }
                                drop(snap);
                            }
                            "interrupt" => return rt.interrupt(&body, permit).await,
                            "answer" => {
                                return rt
                                    .answer_for(
                                        body["token"].as_str().ok_or_else(bad_request)?,
                                        &body,
                                        permit,
                                    )
                                    .await
                            }
                            "commands" => {
                                return match body["command"].as_str() {
                                    Some(
                                        "goal" | "goal_pause" | "goal_resume" | "goal_delete"
                                        | "review" | "compact",
                                    ) => {
                                        let mut res = rt.command(&body, permit).await?;
                                        if let Some(result) = res.get_mut("result") {
                                            *result = public_goal(result.take(), &key);
                                        }
                                        Ok(res)
                                    }
                                    Some("clear") => fresh(rt, target, &body, permit).await,
                                    _ => Err(bad_request()),
                                }
                            }
                            _ => return Err(bad_request()),
                        }
                        rt.send_message(&body, permit).await
                    })
                    .await?;
                if kind == "commands" {
                    Json(result).into_response()
                } else {
                    StatusCode::NO_CONTENT.into_response()
                }
            }
            _ => return Err(denied()),
        };
        verify()?;
        Ok::<_, AppError>(response)
    };
    let result = tokio::time::timeout(Duration::from_secs(45), work).await;
    if let Err(r) = require_auth(&state, &headers) {
        return r;
    }
    match result {
        Ok(Ok(resp)) => resp,
        Ok(Err(err)) => err.into_response(),
        Err(_) => {
            AppError::new(504, "OUTCOME_UNKNOWN", "远程请求超时，请核对状态。").into_response()
        }
    }
}

fn public_goal(mut value: Value, key: &str) -> Value {
    if value["goal"].is_object() {
        value["goal"]["threadId"] = json!(key);
    }
    if value.get("reviewThreadId").is_some() {
        value["reviewThreadId"] = json!(key);
    }
    value
}

// 新建空白会话只使用原目标重新建立的远程连接，禁止走 Windows 本机 start_task。
async fn fresh(
    rt: &Runtime,
    project: &catalog::Workspace,
    body: &Value,
    permit: Permit,
) -> Result<Value, AppError> {
    let current = rt.current().await?;
    if validate_turn(body, &current, &rt.latest().await?)? != "turn/start"
        || !rt.snapshot.lock().unwrap().prompts.is_empty()
    {
        return Err(stale());
    }
    let cwd = current["cwd"].as_str().ok_or_else(stale)?;
    let state = &permit.state;
    let mut client = project.connect().await?;
    folders::identity(&mut client, project, cwd).await?;
    let scope = Scope::for_folder(&state.codex, project, cwd)?;
    let reply = client
        .create(json!({"cwd":cwd}), || {
            scope.verify()?;
            permit.verify(rt)
        })
        .await?;
    let thread = &reply["thread"];
    let id = thread["id"].as_str().ok_or_else(stale)?;
    crate::codex::validate_thread_id(id)?;
    if id == rt.thread || thread["cwd"] != cwd {
        return Err(stale());
    }
    scope.selected(reply["model"].clone(), reply["reasoningEffort"].clone());
    let key = thread_key(&project.id, id, cwd, project.direct_thread_lookup(), false);
    let owner = permit.session.user.id;
    let next = client.attach(id, owner, scope)?;
    Scope::remember_created(&next, thread).await?;
    let _ = next.subscribed.set(());
    state
        .codex
        .remote
        .register(owner, &project.id, &key, next.clone())?;
    let view = next.bind(&permit.session)?;
    let result = next
        .dispatch(
            "thread/name/set",
            json!({"threadId":id,"name":"codex"}),
            Some(Permit {
                state: state.clone(),
                session: permit.session.clone(),
                view: view.clone(),
                revision: next.revision(),
                cap: Capability::Task,
            }),
        )
        .await;
    next.release(&view);
    result?;
    Ok(json!({"threadId":key}))
}
