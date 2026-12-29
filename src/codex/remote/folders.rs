//! 目录路径始终按目标主机解释，不把 POSIX 路径交给 Windows 文件 API。
use super::*;
use crate::{
    auth::Session,
    capabilities::Capability,
    codex::{
        actions::{invalid as bad, Permit},
        runtime::stale,
    },
};
use axum::{
    body::Bytes,
    http::{StatusCode, Uri},
};
use catalog::Workspace;
use transport::Connection;

fn separator(path: &str) -> char {
    if path.starts_with('/') {
        '/'
    } else {
        '\\'
    }
}
pub(super) fn root(path: &str) -> Option<&str> {
    if path.starts_with('/') {
        Some("/")
    } else if path.as_bytes().first()?.is_ascii_alphabetic() && path.get(1..3) == Some(":\\") {
        path.get(..3)
    } else {
        None
    }
}
fn component(part: &str, windows: bool) -> bool {
    if !crate::workspace::allowed(&part.to_ascii_lowercase()) || part.contains(['/', '\\']) {
        return false;
    }
    if !windows {
        return true;
    }
    let base = part
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !part.ends_with([' ', '.'])
        && !part.contains([':', '*', '?', '"', '<', '>', '|'])
        && !matches!(
            base.as_str(),
            "NUL" | "CON" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
        )
        && !["COM", "LPT"].iter().any(|p| {
            base.strip_prefix(p)
                .is_some_and(|d| d.chars().count() == 1 && "0123456789¹²³".contains(d))
        })
}
pub(super) fn valid_path(path: &str) -> bool {
    let Some(volume) = root(path) else {
        return false;
    };
    let rest = &path[volume.len()..];
    let sep = separator(path);
    path.len() <= 4096
        && (rest.is_empty() || rest.split(sep).all(|part| component(part, sep == '\\')))
}
pub(super) fn within(base: &str, path: &str) -> bool {
    valid_path(path)
        && (path == base
            || path.strip_prefix(base).is_some_and(|tail| {
                base.ends_with(separator(base)) || tail.starts_with(separator(base))
            }))
}
fn join(base: &str, part: &str) -> String {
    let sep = separator(base);
    format!("{}{sep}{part}", base.trim_end_matches(sep))
}
fn parent(base: &str, path: &str) -> Option<String> {
    if base == path {
        return None;
    }
    let i = path.rfind(separator(path))?;
    Some(path[..i.max(root(path)?.len())].to_owned())
}

fn changed() -> AppError {
    AppError::new(409, "WORKSPACE_CHANGED", "请重新选择工作目录。")
}
pub(super) async fn identity(
    client: &mut Connection,
    project: &Workspace,
    path: &str,
) -> Result<String, AppError> {
    if !project.contains(path)
        || (project.account && (client.platform == "windows") == path.starts_with('/'))
    {
        return Err(denied());
    }
    let volume = if project.is_unc() {
        wsl::unc_volume(path)
    } else {
        root(path)
    };
    let mut current = volume.ok_or_else(denied)?.to_owned();
    let mut ids = vec![json!(project.id)];
    let mut parts = path[current.len()..]
        .split(separator(path))
        .filter(|p| !p.is_empty());
    if project.is_unc() && !parts.clone().all(|part| component(part, true)) {
        return Err(denied());
    }
    loop {
        let meta = client
            .request("fs/getMetadata", json!({"path":current}))
            .await?;
        if meta["isDirectory"] != true || meta["isSymlink"] != false {
            return Err(changed());
        }
        ids.push(json!([current, meta["createdAtMs"]]));
        let Some(next) = parts.next() else {
            break;
        };
        current = join(&current, next);
    }
    Ok(digest(Value::Array(ids)))
}

fn initial_directory<'a>(client: &'a Connection, project: &'a Workspace) -> &'a str {
    client
        .home
        .as_deref()
        .filter(|h| project.contains(h) && (client.platform == "windows") != h.starts_with('/'))
        .unwrap_or_else(|| {
            if !project.cwd.is_empty() {
                &project.cwd
            } else if client.platform == "windows" {
                r"C:\"
            } else {
                "/"
            }
        })
}

pub(super) fn drive_names() -> impl Iterator<Item = String> {
    ('A'..='Z').map(|letter| format!("{letter}:\\"))
}

pub(super) fn is_drive(meta: &Value) -> bool {
    meta["isDirectory"] == true && meta["isSymlink"] == false
}

async fn browse(
    project: &Workspace,
    client: &mut Connection,
    uri: &Uri,
    drives: Vec<String>,
) -> Result<Value, AppError> {
    let params = crate::routes::query_params(uri);
    if params.get("rootId").is_some_and(|id| id != &project.id) {
        return Err(denied());
    }
    let home = initial_directory(client, project).to_owned();
    let current = match params.get("prefix").map(String::as_str) {
        None | Some("~") => home.as_str(),
        Some(s) => s,
    };
    let id = identity(client, project, current).await?;
    let boundary = project.project_root(current).ok_or_else(denied)?;
    let page = client
        .request("fs/readDirectory", json!({"path":current}))
        .await?;
    let query = params
        .get("q")
        .map(|s| s.trim().to_lowercase())
        .unwrap_or_default();
    let hidden = params.get("hidden").is_some_and(|v| v == "1");
    let offset = params
        .get("page")
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(0)
        .saturating_mul(50);
    let mut names: Vec<_> = page["entries"]
        .as_array()
        .ok_or_else(invalid)?
        .iter()
        .filter(|e| e["isDirectory"] == true)
        .filter_map(|e| e["fileName"].as_str())
        .filter(|name| {
            component(name, client.platform == "windows")
                && (hidden || !name.starts_with('.'))
                && name.to_lowercase().contains(&query)
        })
        .collect();
    names.sort_unstable();
    let entries: Vec<_> = names
        .iter()
        .skip(offset)
        .take(50)
        .map(|name| json!({"name":name,"path":join(current,name)}))
        .collect();
    Ok(
        json!({"data":{"rootId":project.id,"home":home,"current":current,"directoryId":id,
        "parent":parent(&boundary,current),"platform":client.platform,"drives":drives,
        "entries":entries,"exact":true,"suggestions":entries.iter().map(|v|&v["path"]).collect::<Vec<_>>(),
        "hasMore":names.len()>offset.saturating_add(50)}}),
    )
}

async fn model_list(client: &mut Connection) -> Result<Value, AppError> {
    let mut cursor = Value::Null;
    let mut models = Vec::new();
    for _ in 0..16 {
        let page = client
            .request(
                "model/list",
                json!({"cursor":cursor,"limit":100,"includeHidden":false}),
            )
            .await?;
        for m in page["data"].as_array().ok_or_else(invalid)? {
            if m["hidden"] == true || !m["model"].is_string() {
                continue;
            }
            let efforts: Vec<_> = m["supportedReasoningEfforts"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v["reasoningEffort"].as_str())
                .collect();
            models.push(json!({"model":m["model"],"default":m["isDefault"],"efforts":efforts,"defaultEffort":m["defaultReasoningEffort"]}));
        }
        cursor = page["nextCursor"].clone();
        if cursor.is_null() {
            return Ok(json!({"models":models}));
        }
    }
    Err(invalid())
}

pub(crate) async fn directories(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(ws): Path<String>,
    uri: Uri,
) -> Response {
    serve_new(state, headers, ws, Action::Browse(uri)).await
}
pub(crate) async fn claude_status(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(ws): Path<String>,
) -> Response {
    serve_new(state, headers, ws, Action::Claude).await
}
pub(crate) async fn models(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(ws): Path<String>,
    uri: Uri,
) -> Response {
    let action = match crate::routes::query_params(&uri)
        .get("cli")
        .map(String::as_str)
    {
        None | Some("codex") => Action::Models,
        Some("claude") => Action::ClaudeModels,
        _ => return bad().into_response(),
    };
    serve_new(state, headers, ws, action).await
}
pub(crate) async fn initial(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((ws, kind)): Path<(String, String)>,
    raw: Bytes,
) -> Response {
    let body = match crate::routes::parse_json_body(&raw) {
        Ok(body) => body,
        Err(e) => return e.into_response(),
    };
    if !matches!(kind.as_str(), "skills" | "files")
        || body["cli"] != "codex"
        || body["rootId"] != ws
    {
        return bad().into_response();
    }
    serve_new(state, headers, ws, Action::Initial(kind, body)).await
}

async fn initial_skills(
    client: &mut Connection,
    cwd: &str,
    reload: bool,
) -> Result<Vec<Value>, AppError> {
    let page = client
        .request("skills/list", json!({"cwds":[cwd],"forceReload":reload}))
        .await?;
    crate::codex::options::skills(&page, cwd)
}

pub(crate) async fn start(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(ws): Path<String>,
    raw: Bytes,
) -> Response {
    let body = match crate::routes::parse_json_body(&raw) {
        Ok(body) => body,
        Err(e) => return e.into_response(),
    };
    serve_new(state, headers, ws, Action::Start(body)).await
}
enum Action {
    Browse(Uri),
    Models,
    ClaudeModels,
    Claude,
    Initial(String, Value),
    Start(Value),
}
async fn serve_new(
    state: Arc<AppState>,
    headers: HeaderMap,
    ws: String,
    action: Action,
) -> Response {
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let Some(device) = session.credential_id.as_deref() else {
        return denied().into_response();
    };
    if !can_read_tasks(&state, session.user.id) {
        return denied().into_response();
    }
    let launch = matches!(action, Action::Start(_));
    let timeout = match action {
        Action::Start(_) => 40,
        Action::ClaudeModels => 35,
        _ => 18,
    };
    let work = async {
        let list = catalog::authorized(&state).await?;
        let project = list
            .iter()
            .find(|p| p.id == ws && p.writable())
            .ok_or_else(denied)?;
        let value = match action {
            Action::Browse(uri) => {
                let mut drives: Vec<_> = list
                    .iter()
                    .filter(|p| p.host_key == project.host_key && p.windows())
                    .filter_map(|p| root(&p.cwd).map(str::to_string))
                    .collect();
                drives.sort();
                drives.dedup();
                let mut client = project.connect().await?;
                if project.account
                    && crate::routes::query_params(&uri)
                        .get("view")
                        .is_some_and(|v| v == "drives")
                {
                    drives.clear();
                    if client.platform == "windows" {
                        for path in drive_names() {
                            if client
                                .request("fs/getMetadata", json!({"path":path}))
                                .await
                                .is_ok_and(|meta| is_drive(&meta))
                            {
                                drives.push(path);
                            }
                        }
                    }
                    let mut data = json!({"rootId":project.id,"drives":drives,
                        "platform":client.platform,"home":initial_directory(&client, project)});
                    if matches!(project.host, Some(catalog::Host::Wsl { .. })) {
                        if let Some(index) =
                            labels::Index::load(&state.codex, project.desktop_host.as_deref()).await
                        {
                            data["projects"] = json!(index.shortcuts());
                        }
                    }
                    json!({"data":data})
                } else {
                    browse(project, &mut client, &uri, drives).await?
                }
            }
            Action::Claude | Action::ClaudeModels => {
                if !Capability::Terminal.enabled() {
                    return Err(denied());
                }
                let windows = if project.cwd.is_empty() {
                    project.connect().await?.platform == "windows"
                } else {
                    project.windows()
                };
                let host = project.host.as_ref().ok_or_else(denied)?;
                if matches!(action, Action::ClaudeModels) {
                    claude::models(host, windows).await?
                } else {
                    json!({"available":claude::installed(host, windows).await?})
                }
            }
            Action::Models => model_list(&mut project.connect().await?).await?,
            Action::Initial(kind, body) => {
                let cwd = body["expectedRoot"].as_str().ok_or_else(bad)?;
                let mut client = project.connect().await?;
                if body["directoryId"] != identity(&mut client, project, cwd).await? {
                    return Err(changed());
                }
                if kind == "files" {
                    let dir = body["directory"].as_str().ok_or_else(bad)?;
                    client.initial_files(cwd, dir, &body).await?
                } else {
                    let mut skills = initial_skills(&mut client, cwd, false).await?;
                    for skill in &mut skills {
                        skill.as_object_mut().unwrap().remove("path");
                    }
                    json!({"skills":skills})
                }
            }
            Action::Start(body) => {
                state
                    .launches
                    .run(
                        device,
                        &format!("remote-start:{ws}"),
                        &body,
                        launch_task(&state, &session, project, &body),
                    )
                    .await?
            }
        };
        if !catalog::authorized(&state)
            .await?
            .iter()
            .any(|p| p.id == ws && p.writable())
        {
            return Err(denied());
        }
        Ok::<_, AppError>(value)
    };
    let result = tokio::time::timeout(Duration::from_secs(timeout), work).await;
    if let Err(r) = require_auth(&state, &headers) {
        return r;
    }
    match result {
        Ok(Ok(data)) => (
            if launch {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            },
            Json(data),
        )
            .into_response(),
        Ok(Err(e)) => e.into_response(),
        Err(_) => {
            AppError::new(504, "OUTCOME_UNKNOWN", "远程请求超时，请核对状态。").into_response()
        }
    }
}

async fn launch_task(
    state: &Arc<AppState>,
    session: &Session,
    project: &Workspace,
    body: &Value,
) -> Result<Value, AppError> {
    let cwd = body["cwd"].as_str().ok_or_else(bad)?;
    let prompt = match body.get("prompt") {
        None | Some(Value::Null) => Some(""),
        Some(value) => value.as_str(),
    }
    .map(str::trim)
    .filter(|s| *s != "/goal" && s.encode_utf16().count() <= 16000)
    .ok_or_else(bad)?;
    let skill_ids = match body.get("skillIds") {
        None => &[][..],
        Some(raw) => raw
            .as_array()
            .filter(|ids| ids.len() <= 8)
            .ok_or_else(bad)?
            .as_slice(),
    };
    let name = body["name"]
        .as_str()
        .filter(|s| {
            !s.trim().is_empty() && s.chars().count() <= 64 && !s.chars().any(char::is_control)
        })
        .ok_or_else(bad)?;
    let permission = body["permission"].as_str().ok_or_else(bad)?;
    if body["fullAccess"] != (permission == "full") {
        return Err(bad());
    }
    let mut params = json!({"cwd":cwd});
    match permission {
        "restricted" => params["sandbox"] = json!("read-only"),
        "default" => {}
        "full" => {
            params["sandbox"] = json!("danger-full-access");
            params["approvalPolicy"] = json!("never");
        }
        _ => return Err(bad()),
    }
    let mut client = project.connect().await?;
    let model = body["model"].as_str().unwrap_or("");
    let effort = body["effort"].as_str().unwrap_or("");
    let verify = || {
        let id = session.user.id;
        if !Capability::Task.enabled()
            || session.expires_at_seconds <= crate::util::now_ms() / 1000
            || state
                .db
                .session_version(id, session.credential_id.as_deref())
                != Some(session.version)
        {
            return Err(stale());
        }
        Ok(())
    };
    match body.get("cli").map(Value::as_str) {
        None | Some(Some("codex")) => {}
        Some(Some("claude")) => {
            if !Capability::Terminal.enabled() || !skill_ids.is_empty() {
                return Err(denied());
            }
            let host = project.host.as_ref().ok_or_else(denied)?;
            if !claude::installed(host, client.platform == "windows").await? {
                return Err(AppError::new(
                    503,
                    "CLI_NOT_FOUND",
                    "远程主机未找到 Claude。",
                ));
            }
            if !model.is_empty() || !effort.is_empty() {
                let catalog = claude::models(host, client.platform == "windows").await?;
                if !claude::supports(&catalog, model, effort) {
                    return Err(AppError::new(
                        409,
                        "MODEL_UNAVAILABLE",
                        "远程 Claude 模型或强度不可用。",
                    ));
                }
            }
            if body["directoryId"] != identity(&mut client, project, cwd).await? {
                return Err(changed());
            }
            let _pin = host.pin()?;
            let spec = crate::windows_sessions::Launch {
                user: session.user.id,
                name: name.into(),
                cli: "claude".into(),
                cwd: cwd.into(),
                permission: permission.into(),
                root: Default::default(),
                directory_id: String::new(),
                prompt: String::new(),
                model: model.into(),
                effort: effort.into(),
            };
            let scope = control::Scope::for_folder(&state.codex, project, cwd)?;
            let info = state.terminals.launch_remote(
                spec,
                project.id.clone(),
                Arc::new(move || scope.verify().is_ok()),
                |id| {
                    let argv = crate::provider_cli::arguments(
                        "claude", id, permission, model, effort, prompt,
                    )
                    .map_err(|_| bad())?;
                    let cmd = claude::terminal(host, cwd, &argv)?;
                    verify()?;
                    Ok(cmd)
                },
            )?;
            return Ok(
                json!({"data":{"id":info["id"],"kind":"terminal","workspaceId":project.id}}),
            );
        }
        _ => return Err(bad()),
    }
    if !model.is_empty() || !effort.is_empty() {
        let models = model_list(&mut client).await?;
        if !models["models"].as_array().unwrap().iter().any(|m| {
            (m["model"] == model || model.is_empty() && m["default"] == true)
                && (effort.is_empty()
                    || m["efforts"]
                        .as_array()
                        .is_some_and(|list| list.iter().any(|v| v == effort)))
        }) {
            return Err(AppError::new(409, "MODEL_UNAVAILABLE", "远程模型不可用。"));
        }
        if !model.is_empty() {
            params["model"] = json!(model);
        }
        if !effort.is_empty() {
            params["config"] = json!({"model_reasoning_effort":effort});
        }
    }
    if body["directoryId"] != identity(&mut client, project, cwd).await? {
        return Err(changed());
    }
    if !skill_ids.is_empty() {
        let entries = initial_skills(&mut client, cwd, true).await?;
        crate::codex::options::resolve(skill_ids, &entries)?;
    }
    let scope = control::Scope::for_folder(&state.codex, project, cwd)?;
    let reply = client
        .create(params, || {
            scope.verify()?;
            verify()
        })
        .await?;
    let thread = &reply["thread"];
    let id = thread["id"].as_str().ok_or_else(stale)?;
    super::super::validate_thread_id(id)?;
    let actual_cwd = thread["cwd"].as_str().ok_or_else(stale)?;
    if !project.same_directory(actual_cwd, cwd) {
        return Err(stale());
    }
    let key = thread_key(
        &project.id,
        id,
        actual_cwd,
        project.direct_thread_lookup(),
        false,
    );
    let scope = control::Scope::for_folder(&state.codex, project, actual_cwd)?;
    scope.selected(reply["model"].clone(), reply["reasoningEffort"].clone());
    let rt = client.attach(id, session.user.id, scope)?;
    Scope::remember_created(&rt, thread).await?;
    let _ = rt.subscribed.set(());
    let view = rt.bind(session)?;
    let permit = || Permit {
        session: session.clone(),
        state: state.clone(),
        view: view.clone(),
        revision: rt.revision(),
        cap: Capability::Task,
    };
    let sent = async {
        state
            .codex
            .remote
            .register(session.user.id, &project.id, &key, rt.clone())?;
        let _ = rt
            .dispatch(
                "thread/name/set",
                json!({"threadId":id,"name":name}),
                Some(permit()),
            )
            .await;
        rt.initial_prompt(prompt, skill_ids, permit()).await?;
        Ok::<_, AppError>(())
    }
    .await;
    rt.release(&view);
    sent.map_err(|_| AppError::new(502, "OUTCOME_UNKNOWN", "远程任务已创建，请核对首轮。"))?;
    if !project.direct_thread_lookup() && cwd != project.cwd {
        state.db.set_config(
            &format!("remote-dir:{}:{}", project.id, digest(json!(cwd))),
            cwd,
        );
    }
    Ok(json!({"data":{"kind":"remote","id":key,"workspaceId":project.id}}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remote_paths_follow_target() {
        for (base, child) in [
            ("/", "/opt"),
            (r"D:\", r"D:\code"),
            ("/opt", "/opt/code"),
            (r"C:\根", r"C:\根\项目"),
        ] {
            assert!(within(base, child));
            assert_eq!(parent(base, child).as_deref(), Some(base));
            assert!(parent(base, base).is_none());
        }
        for path in [
            "/opt/../etc",
            "/opt2",
            "/opt/.ssh",
            "/opt//x",
            r"C:\code",
            r"\\host\root",
            r"/opt/a\b",
        ] {
            assert!(!within("/opt", path));
        }
        for path in [
            r"D:code",
            r"C:\home",
            r"D:\file:a",
            r"D:\CON",
            r"D:\LPT¹.txt",
            r"D:\work\..",
        ] {
            assert!(!within(r"D:\", path));
        }
    }
}
