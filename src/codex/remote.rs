//! Windows 桌面远程项目。浏览和控制分开授权，不复用本地任务与终端标识。
mod claude;
mod control;
pub(super) mod files;
mod folders;
mod git;
pub(crate) use control::control;
pub(crate) use control::{prompt, resource};
pub(super) use control::{Registry, Scope};
pub(crate) use folders::{claude_status, directories, initial, models, start};
mod archive;
mod catalog;
pub(super) mod labels;
#[cfg(test)]
mod live_test;
mod transport;
mod wsl;
mod wsl_quota;
use crate::{auth::require_auth, capabilities::can_read_tasks, errors::AppError, state::AppState};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, Uri},
    response::{IntoResponse, Response},
    Json,
};
pub(crate) use catalog::{enabled, list_local};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, sync::Arc, time::Duration};
pub(crate) use wsl_quota::wsl_quotas;

fn denied() -> AppError {
    AppError::new(404, "CODEX_REMOTE_NOT_FOUND", "远程工作区或会话不可用。")
}
fn invalid() -> AppError {
    AppError::new(502, "CODEX_REMOTE_PROTOCOL", "无法读取远程会话。")
}
fn digest(data: Value) -> String {
    format!("{:x}", Sha256::digest(data.to_string()))
}
fn valid_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub async fn workspaces(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    serve(state, headers, None, None, false, None).await
}
pub async fn threads(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(ws): Path<String>,
    uri: Uri,
) -> Response {
    let (archived, cursor) = match history_scope(&uri) {
        Ok(value) => value,
        Err(e) => return e.into_response(),
    };
    serve(state, headers, Some(ws), None, archived, cursor.as_deref()).await
}
pub async fn history(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((ws, id)): Path<(String, String)>,
    uri: Uri,
) -> Response {
    let (archived, cursor) = match history_scope(&uri) {
        Ok(value) => value,
        Err(e) => return e.into_response(),
    };
    serve(
        state,
        headers,
        Some(ws),
        Some(id),
        archived,
        cursor.as_deref(),
    )
    .await
}

fn archive_scope(uri: &Uri) -> Result<bool, AppError> {
    match uri.query() {
        None | Some("archived=false") => Ok(false),
        Some("archived=true") => Ok(true),
        _ => Err(denied()),
    }
}

fn history_scope(uri: &Uri) -> Result<(bool, Option<String>), AppError> {
    let mut archived = None;
    let mut cursor = None;
    if let Some(query) = uri.query() {
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').ok_or_else(denied)?;
            match key {
                "archived" if archived.is_none() => {
                    archived = Some(value.parse::<bool>().map_err(|_| denied())?)
                }
                "cursor" if cursor.is_none() => {
                    let token = crate::util::url_decode(value)
                        .filter(|c| valid_cursor(c))
                        .ok_or_else(denied)?;
                    cursor = Some(token);
                }
                _ => return Err(denied()),
            }
        }
    }
    Ok((archived.unwrap_or(false), cursor))
}

fn valid_cursor(s: &str) -> bool {
    !s.is_empty() && s.len() <= 4096 && !s.chars().any(char::is_control)
}

fn history_params(id: &str, legacy: bool, cursor: Option<&str>) -> (&'static str, Value) {
    let mut params = json!({"threadId":id,"cursor":cursor,"limit":20,"sortDirection":"desc"});
    if legacy {
        params["itemsView"] = json!("full");
        params["limit"] = json!(3);
        ("thread/turns/list", params)
    } else {
        ("thread/items/list", params)
    }
}

fn check_page(page: &Value, cursor: Option<&str>) -> Result<(), AppError> {
    let next = &page["nextCursor"];
    if !next.is_null()
        && !next
            .as_str()
            .is_some_and(|v| valid_cursor(v) && Some(v) != cursor)
    {
        return Err(invalid());
    }
    Ok(())
}

async fn serve(
    state: Arc<AppState>,
    headers: HeaderMap,
    workspace: Option<String>,
    thread: Option<String>,
    archived: bool,
    cursor: Option<&str>,
) -> Response {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    let check = || {
        let session = require_auth(&state, &headers)?;
        if session.credential_id.is_none() || !can_read_tasks(&state, session.user.id) || !enabled()
        {
            return Err(denied().into_response());
        }
        Ok(())
    };
    if let Err(r) = check() {
        return r;
    }
    let Ok(_permit) = SLOTS.try_acquire() else {
        return AppError::new(429, "CODEX_REMOTE_BUSY", "请稍后重试。").into_response();
    };
    let fetch = async {
        let list = catalog::authorized(&state).await?;
        let Some(ws) = workspace else {
            return Ok(
                json!({"workspaces":list.iter().map(catalog::Workspace::public).collect::<Vec<_>>() }),
            );
        };
        let project = list.iter().find(|p| p.id == ws).ok_or_else(denied)?;
        if thread.as_deref().is_some_and(|s| !valid_id(s)) {
            return Err(denied());
        }
        if !project.account && thread.is_none() && (archived || cursor.is_some()) {
            return Err(denied());
        }
        let data = query(&state.codex, project, thread.as_deref(), archived, cursor).await?;
        // 桌面若在读取期间删除或重新绑定此项目，丢弃响应。
        if !catalog::authorized(&state)
            .await?
            .iter()
            .any(|p| p.id == ws)
        {
            return Err(denied());
        }
        Ok(data)
    };
    let result = tokio::time::timeout(Duration::from_secs(20), fetch).await;
    if let Err(r) = check() {
        return r;
    }
    match result {
        Ok(Ok(data)) => Json(data).into_response(),
        Ok(Err(err)) => err.into_response(),
        Err(_) => AppError::new(504, "CODEX_REMOTE_TIMEOUT", "远程读取超时。").into_response(),
    }
}

struct Row<'a> {
    source: &'a Value,
    id: &'a str,
    public: Value,
    cwd: &'a str,
    legacy: bool,
}

// 从盘根或 / 进入已有项目后，同一目录也会登记在根下。统计优先归到桌面项目。
fn summary_paths(paths: &mut [Vec<String>]) {
    let mut seen: HashSet<String> = paths.iter().filter_map(|v| v.first().cloned()).collect();
    for group in paths {
        let mut first = true;
        group.retain(|path| std::mem::take(&mut first) || seen.insert(path.clone()));
    }
}

// Nested WSL roots can overlap. Count each session under the most specific saved root.
fn wsl_project(projects: &[&catalog::Workspace], cwd: &str) -> Option<usize> {
    projects
        .iter()
        .enumerate()
        .filter_map(|(index, project)| {
            let depth = project.wsl.as_ref()?.match_depth(&project.paths, cwd)?;
            Some((depth, std::cmp::Reverse(index)))
        })
        .max()
        .map(|(_, std::cmp::Reverse(index))| index)
}

// 单台主机一次握手，按授权 cwd 分组，防止跨项目串入同名会话。
pub(crate) async fn summary(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(ws): Path<String>,
    uri: Uri,
) -> Response {
    let archived = match archive_scope(&uri) {
        Ok(value) => value,
        Err(e) => return e.into_response(),
    };
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    let session = match require_auth(&state, &headers) {
        Ok(s) => s,
        Err(r) => return r,
    };
    if session.credential_id.is_none() || !can_read_tasks(&state, session.user.id) {
        return denied().into_response();
    }
    let Ok(_slot) = SLOTS.try_acquire() else {
        return super::runtime::busy().into_response();
    };
    let fetch = async {
        let list = catalog::authorized(&state).await?;
        let first = list.iter().find(|p| p.id == ws).ok_or_else(denied)?;
        if first.account {
            let mut page = query(&state.codex, first, None, archived, None).await?;
            if !catalog::authorized(&state)
                .await?
                .iter()
                .any(|p| p.id == ws)
            {
                return Err(denied());
            }
            page["id"] = json!(first.id);
            return Ok(json!({"archived":archived,"projects":[page]}));
        }
        let mut client = first.connect().await?;

        let projects: Vec<_> = list
            .iter()
            .filter(|p| p.host_key == first.host_key)
            .collect();
        let mut group_paths: Vec<_> = projects.iter().map(|p| p.paths.clone()).collect();
        summary_paths(&mut group_paths);
        let mut params = if first.wsl.is_some() {
            catalog_params(first, archived)
        } else {
            let mut params = list_params(&group_paths.concat());
            params["archived"] = json!(archived);
            params
        };
        let mut groups = vec![Vec::new(); projects.len()];
        let mut cursors = HashSet::new();
        loop {
            let page = client.request("thread/list", params.clone()).await?;
            check_page(&page, params["cursor"].as_str())?;
            for (index, ((project, paths), entries)) in projects
                .iter()
                .zip(&group_paths)
                .zip(&mut groups)
                .enumerate()
            {
                let scope = if project.wsl.is_some() {
                    Selection::Wsl(project)
                } else {
                    Selection::Directories(paths)
                };
                entries.extend(
                    scoped_rows(&page, &project.id, scope, archived)?
                        .into_iter()
                        .filter(|row| {
                            project.wsl.is_none() || wsl_project(&projects, row.cwd) == Some(index)
                        })
                        .map(|row| row.public),
                );
            }
            let Some(cursor) = page["nextCursor"].as_str() else {
                break;
            };
            if !cursors.insert(cursor.to_owned()) {
                return Err(invalid());
            }
            params["cursor"] = json!(cursor);
        }
        let allowed = catalog::authorized(&state).await?;
        let mut result = Vec::new();
        for (project, mut threads) in projects.iter().zip(groups) {
            if !allowed.iter().any(|p| p.id == project.id) {
                return Err(denied());
            }
            let mut seen = HashSet::new();
            threads.retain(|row| seen.insert(row["id"].clone()));
            result.push(json!({"id":project.id,"threads":threads,"hasMore":false}));
        }
        Ok(json!({"archived":archived,"projects":result}))
    };
    let result = tokio::time::timeout(Duration::from_secs(20), fetch).await;
    if let Err(r) = require_auth(&state, &headers) {
        return r;
    }
    match result {
        Ok(Ok(data)) => Json(data).into_response(),
        Ok(Err(err)) => err.into_response(),
        Err(_) => AppError::new(504, "CODEX_REMOTE_TIMEOUT", "远程读取超时。").into_response(),
    }
}

fn remote_status(status: &Value) -> &'static str {
    let waiting = status["activeFlags"].as_array().is_some_and(|flags| {
        flags
            .iter()
            .any(|f| f == "waitingOnApproval" || f == "waitingOnUserInput")
    });
    match status["type"].as_str().or_else(|| status.as_str()) {
        Some("active") if waiting => "waiting",
        Some("active") => "active",
        Some("idle") => "idle",
        Some("notLoaded") => "notLoaded",
        Some("systemError") => "systemError",
        _ => "unknown",
    }
}

// 桌面会话索引带 UUID 以便精确回查当前账号，摘要再绑定主机、目录及归档状态。
// 标识仅用于定位，读写前仍由同一远程连接重新核对成员关系。
fn thread_key(workspace: &str, id: &str, cwd: &str, account: bool, archived: bool) -> String {
    let scope = if archived { "archive" } else { "thread" };
    if account {
        let uuid = uuid::Uuid::parse_str(id).expect("validated thread UUID");
        let hash = digest(json!([scope, workspace, cwd, uuid.to_string()]));
        format!("{}{}", uuid.simple(), &hash[32..])
    } else {
        digest(json!([scope, workspace, id]))
    }
}

#[derive(Clone, Copy)]
enum Selection<'a> {
    Directories(&'a [String]),
    Wsl(&'a catalog::Workspace),
    Account { windows: bool },
}

fn scoped_rows<'a>(
    page: &'a Value,
    workspace: &str,
    selection: Selection<'_>,
    archived: bool,
) -> Result<Vec<Row<'a>>, AppError> {
    let mut seen = HashSet::new();
    let data = page["data"].as_array().ok_or_else(invalid)?;
    let project = |t: &'a Value| {
        let id = t["id"].as_str()?;
        super::validate_thread_id(id).ok()?;
        let cwd = t["cwd"].as_str()?;
        let account = match selection {
            Selection::Account { windows }
                if folders::valid_path(cwd) && windows != cwd.starts_with('/') =>
            {
                true
            }
            Selection::Directories(paths) if paths.iter().any(|allowed| allowed == cwd) => false,
            Selection::Wsl(project)
                if project
                    .wsl
                    .as_ref()?
                    .match_depth(&project.paths, cwd)
                    .is_some() =>
            {
                true
            }
            _ => return None,
        };
        if !seen.insert(id) {
            return None;
        }
        let title = t["name"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .or(t["preview"].as_str())
            .unwrap_or("")
            .chars()
            .take(200)
            .collect::<String>();
        let mut public = json!({
            "id":thread_key(workspace, id, cwd, account, archived),
            "title":title,
            "status":remote_status(&t["status"]),
            "updatedAt":t["updatedAt"].as_i64().unwrap_or(0)
        });
        if matches!(selection, Selection::Account { .. }) {
            public["cwd"] = json!(cwd);
        }
        Some(Row {
            source: t,
            id,
            public,
            cwd,
            legacy: t["historyMode"] != "paginated",
        })
    };
    Ok(data.iter().take(100).filter_map(project).collect())
}

fn list_params(cwd: &[String]) -> Value {
    json!({"cwd":cwd,"currentAccountOnly":true,"limit":100,"archived":false,"modelProviders":[],"sortKey":"updated_at"})
}

fn catalog_params(project: &catalog::Workspace, archived: bool) -> Value {
    let mut params = list_params(&project.paths);
    params["archived"] = json!(archived);
    if project.account || project.wsl.is_some() {
        params.as_object_mut().unwrap().remove("cwd");
        params["sourceKinds"] = json!(crate::codex::THREAD_SOURCES);
    }
    if project.wsl.is_some() {
        params["useStateDbOnly"] = json!(true);
    }
    params
}

fn selection<'a>(project: &'a catalog::Workspace, client: &transport::Connection) -> Selection<'a> {
    if project.account {
        Selection::Account {
            windows: client.platform == "windows",
        }
    } else if project.wsl.is_some() {
        Selection::Wsl(project)
    } else {
        Selection::Directories(&project.paths)
    }
}

async fn find_thread(
    client: &mut transport::Connection,
    project: &catalog::Workspace,
    key: &str,
    archived: bool,
) -> Result<(String, String, bool), AppError> {
    let mut params = catalog_params(project, archived);
    let direct_lookup = project.direct_thread_lookup();
    if direct_lookup {
        let id = key
            .get(..32)
            .and_then(|raw| uuid::Uuid::parse_str(raw).ok())
            .ok_or_else(denied)?;
        params["includedThreadIds"] = json!([id.to_string()]);
    }
    // 显式项目的归档汇总可能跨页。桌面按 UUID 回查，匹配完整标识后才能读取或接入。
    for _ in 0..if archived && !direct_lookup { 32 } else { 1 } {
        let page = client.request("thread/list", params.clone()).await?;
        let entries = scoped_rows(&page, &project.id, selection(project, client), archived)?;
        if let Some(row) = entries.iter().find(|e| e.public["id"] == key) {
            return Ok((row.id.to_owned(), row.cwd.to_owned(), row.legacy));
        }
        if !page["nextCursor"].is_string() || page["nextCursor"] == params["cursor"] {
            break;
        }
        params["cursor"] = page["nextCursor"].clone();
    }
    Err(denied())
}

async fn query(
    codex: &super::CodexTasks,
    project: &catalog::Workspace,
    thread: Option<&str>,
    archived: bool,
    cursor: Option<&str>,
) -> Result<Value, AppError> {
    let mut client = project.connect().await?;
    let mut params = catalog_params(project, archived);
    let Some(key) = thread else {
        let mut threads = Vec::new();
        let mut seen = HashSet::new();
        let mut cursors = HashSet::new();
        let mut next = cursor.map(str::to_owned);
        // 首屏立即返回。后续最多四页共用本次 SSH 握手，仍逐页校验游标和归属。
        let batch = if project.account && cursor.is_some() {
            4
        } else {
            1
        };
        if project.account {
            params["useStateDbOnly"] = json!(true);
        }
        let version = (project.account && project.writable())
            .then(|| codex.remote.archive_version(&project.id));
        let labels = match &project.desktop_host {
            Some(host) => labels::Index::load(codex, Some(host)).await,
            None => None,
        };
        for _ in 0..batch {
            if let Some(token) = &next {
                cursors.insert(token.clone());
                params["cursor"] = json!(token);
            }
            let page = client.request("thread/list", params.clone()).await?;
            check_page(&page, next.as_deref())?;
            for mut row in scoped_rows(&page, &project.id, selection(project, &client), archived)? {
                if !seen.insert(row.id.to_owned()) {
                    continue;
                }
                if let Some(revision) =
                    version.and_then(|v| archive::revision(row.source, &row.public["id"], v))
                {
                    row.public["archiveRevision"] = json!(revision);
                }
                if let Some(label) = labels
                    .as_ref()
                    .and_then(|index| index.find(row.id, row.cwd))
                {
                    row.public["desktopProject"] = label;
                }
                threads.push(row.public);
            }
            next = page["nextCursor"].as_str().map(str::to_owned);
            let Some(token) = &next else { break };
            if cursors.contains(token) {
                return Err(invalid());
            }
        }
        let mut result = json!({"threads":threads,"hasMore":next.is_some()});
        if project.account {
            result["nextCursor"] = json!(next);
            result["archived"] = json!(archived);
        }
        return Ok(result);
    };
    let (id, cwd, legacy) = find_thread(&mut client, project, key, archived).await?;
    let (method, mut request) = history_params(&id, legacy, cursor);
    request["deferImages"] = json!(true);
    let turns = client.request(method, request).await?;
    check_page(&turns, cursor)?;
    params["includedThreadIds"] = json!([id]);
    let after = client.request("thread/list", params).await?;
    if !scoped_rows(&after, &project.id, selection(project, &client), archived)?
        .iter()
        .any(|r| r.id == id && r.cwd == cwd && r.public["id"] == key)
    {
        return Err(denied());
    }
    let mut result = messages(&turns, legacy)?;
    result["nextCursor"] = turns["nextCursor"].clone();
    result["archived"] = json!(archived);
    Ok(result)
}

fn messages(page: &Value, legacy: bool) -> Result<Value, AppError> {
    let mut messages = Vec::new();
    let mut more = page["nextCursor"].is_string();
    let mut budget = 512 * 1024;
    for turn in page["data"].as_array().ok_or_else(invalid)? {
        let (turn_id, items) = if legacy {
            (
                &turn["id"],
                turn["items"].as_array().ok_or_else(invalid)?.as_slice(),
            )
        } else {
            (&turn["turnId"], std::slice::from_ref(&turn["item"]))
        };
        for item in items.iter().rev() {
            if budget == 0 || messages.len() >= 500 {
                more = true;
                break;
            }
            let (role, mut text) = match item["type"].as_str() {
                Some("agentMessage") => {
                    ("assistant", item["text"].as_str().unwrap_or("").to_owned())
                }
                Some("userMessage") => (
                    "user",
                    item["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|v| v["type"] == "text")
                        .filter_map(|v| v["text"].as_str())
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
                _ => continue,
            };
            if text.is_empty() {
                continue;
            }
            if text.len() > budget {
                while !text.is_char_boundary(budget) {
                    budget -= 1;
                }
                text.truncate(budget);
                more = true;
            }
            budget -= text.len();
            let mut message = json!({"role":role,"text":text});
            if let (Some(turn), Some(id)) = (turn_id.as_str(), item["id"].as_str()) {
                message["turnId"] = json!(turn);
                message["id"] = json!(id);
            }
            messages.push(message);
        }
    }
    messages.reverse();
    Ok(json!({"messages":messages,"hasMore":more}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wsl_summary_selects_the_most_specific_project_and_binds_history() {
        let local = json!({
            "a":{"name":"Root","rootPaths":[r"\\wsl.localhost\Ubuntu\home\work"]},
            "b":{"name":"Nested","rootPaths":[r"\\wsl.localhost\Ubuntu\home\work\repo"]}
        });
        let projects = wsl::projects(&[], &[], &local, &Value::Null);
        let projects = projects.iter().collect::<Vec<_>>();
        let cwd = r"\\?\UNC\wsl$\Ubuntu\home\work\repo\src";
        let id = "12345678-1234-4234-9234-123456789012";
        assert_eq!(wsl_project(&projects, cwd), Some(1));
        assert_eq!(wsl_project(&projects, r"\\wsl$\Other\home\work\repo"), None);
        let page = json!({"data":[
            {"id":id,"cwd":cwd,"name":"Allowed"},
            {"id":"12345678-1234-4234-9234-123456789013","cwd":"/home/work/repo","name":"Other protocol"}
        ]});
        let project = projects[1];
        let rows = scoped_rows(&page, &project.id, Selection::Wsl(project), false).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].public["id"],
            thread_key(&project.id, id, cwd, true, false)
        );
        assert!(rows[0].public.get("cwd").is_none());
        assert!(catalog_params(project, false).get("cwd").is_none());
    }

    #[test]
    fn history_pages_are_bounded_and_scoped() {
        let uri = "/ws/id?archived=true&cursor=a%2Bb%2F%3D".parse().unwrap();
        assert_eq!(history_scope(&uri).unwrap(), (true, Some("a+b/=".into())));
        assert!(archive_scope(&uri).is_err());
        for query in [
            "cursor=",
            "cursor=x&cursor=y",
            "archived=1",
            "archived=false&archived=true",
            "cursor=%00",
            "id=x",
        ] {
            assert!(history_scope(&format!("/ws/id?{query}").parse().unwrap()).is_err());
        }
        let (method, params) = history_params("id", false, Some("old"));
        assert_eq!(method, "thread/items/list");
        assert_eq!(params["cursor"], "old");
        assert_eq!(params["limit"], 20);
        let (method, params) = history_params("id", true, None);
        assert_eq!(method, "thread/turns/list");
        assert_eq!(params["limit"], 3);
        let page = json!({"data":[{"turnId":"t","item":{"id":"b","type":"agentMessage","text":"2"}},
            {"turnId":"t","item":{"id":"a","type":"userMessage","content":[{"type":"text","text":"1"}]}}],"nextCursor":"old"});
        assert!(check_page(&page, Some("old")).is_err());
        check_page(&page, None).unwrap();
        let result = messages(&page, false).unwrap();
        assert_eq!(result["messages"][0]["id"], "a");
        assert_eq!(result["messages"][1]["turnId"], "t");
        assert_eq!(result["hasMore"], true);
    }

    #[test]
    fn overlapping_roots_count_each_directory_once() {
        let mut paths = [
            vec!["/".into(), "/work".into(), "/work/app".into()],
            vec!["/work".into(), "/work/app".into()],
        ];
        summary_paths(&mut paths);
        assert_eq!(paths[0], ["/", "/work/app"]);
        assert_eq!(paths[1], ["/work"]);
    }

    #[test]
    fn unpinned_remote_thread_is_bound_to_host_directory_and_archive() {
        let id = uuid::Uuid::new_v4().to_string();
        let page = json!({"data":[{"id":id,"cwd":"/unpinned/repo","historyMode":"paginated"},
            {"id":uuid::Uuid::new_v4().to_string(),"cwd":"/user/.ssh"}]});
        let selection = Selection::Account { windows: false };
        let rows = scoped_rows(&page, "host", selection, false).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].public["cwd"], "/unpinned/repo");
        assert!(!rows[0].legacy);
        let key = rows[0].public["id"].as_str().unwrap();
        assert!(valid_id(key));
        assert_eq!(uuid::Uuid::parse_str(&key[..32]).unwrap().to_string(), id);
        assert_ne!(key, thread_key("host", &id, "/unpinned/repo", true, true));
        assert_ne!(key, thread_key("other", &id, "/unpinned/repo", true, false));
        assert_ne!(key, thread_key("host", &id, "/another/repo", true, false));
        assert!(
            scoped_rows(&page, "host", Selection::Account { windows: true }, false)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn remote_projection_is_workspace_scoped() {
        let id = uuid::Uuid::new_v4().to_string();
        let page = json!({"data":[{"cwd":"/repo/other","id":id,"preview":"private"},
            {"cwd":"/repo","id":id,"name":"A","status":{"type":"active","activeFlags":["waitingOnApproval"]},"other":"private"},
            {"cwd":"/repo","id":id},{"cwd":"/repo","id":"invalid"}]});
        assert_eq!(remote_status(&json!({"type":"notLoaded"})), "notLoaded");
        let a = scoped_rows(&page, "a", Selection::Directories(&["/repo".into()]), false).unwrap();
        let archived =
            scoped_rows(&page, "a", Selection::Directories(&["/repo".into()]), true).unwrap();
        assert_ne!(archived[0].public["id"], a[0].public["id"]);
        assert!(archive_scope(&"/summary/a?archived=true".parse().unwrap()).unwrap());
        assert!(
            archive_scope(&"/summary/a?archived=true&archived=false".parse().unwrap()).is_err()
        );
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].public["status"], "waiting");
        assert!(!a[0].public.to_string().contains("private"));
        assert_ne!(
            a[0].public["id"],
            scoped_rows(&page, "b", Selection::Directories(&["/repo".into()]), false).unwrap()[0]
                .public["id"]
        );
        assert!(super::super::validate_thread_id(a[0].public["id"].as_str().unwrap()).is_err());
        let page = json!({"data":[{"items":[{"type":"agentMessage","text":"2"}]},{"items":[
            {"type":"userMessage","content":[{"type":"text","text":"1"},{"type":"image","url":"private"}]},
            {"type":"reasoning","text":"private"},{"type":"commandExecution","command":"private"}]}]});
        let reply = messages(&page, true).unwrap();
        assert_eq!(
            reply,
            json!({"messages":[{"role":"user","text":"1"},{"role":"assistant","text":"2"}],"hasMore":false})
        );
    }
}

#[cfg(test)]
mod routes_test;
