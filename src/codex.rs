// SPDX-License-Identifier: MIT
//! Shared Codex task client. Talks JSON-RPC over the local Codex
//! `app-server-control` WebSocket socket (Unix domain), mapping transport and
//! protocol failures onto the public error contract.

use std::path::PathBuf;

use serde_json::{json, Value};

use crate::config::RUNNING_VERSION;
use crate::errors::AppError;

#[cfg(windows)]
pub(crate) mod desktop;
#[cfg(windows)]
mod desktop_bridge;
#[cfg(windows)]
pub(crate) mod remote;
#[cfg(windows)]
mod windows_control;
#[cfg(windows)]
use windows_control::{connect_control, ControlStream};
#[cfg(unix)]
type ControlStream = tokio::net::UnixStream;
#[cfg(unix)]
async fn connect_control(path: &std::path::Path) -> Result<ControlStream, AppError> {
    ControlStream::connect(path)
        .await
        .map_err(|_| codex_offline())
}

pub mod actions;
mod agent;
pub mod events;
mod git;
mod history;
mod images;
mod options;
mod prompts;
#[cfg(any(windows, target_os = "linux"))]
pub(crate) mod quota;
pub mod runtime;
use crate::auth::Session;

pub struct CodexTasks {
    pub registry: runtime::Registry,
    agents: agent::Links,
    #[cfg(windows)]
    remote: remote::Registry,
    pub(crate) socket_path: PathBuf,
}

pub(crate) fn codex_home() -> PathBuf {
    std::env::var("CODEX_HOME")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::config::home_dir().join(".codex"))
}

impl CodexTasks {
    #[cfg(windows)]
    pub fn release_device(&self, device: Option<&str>) {
        self.registry.release_device(device);
        self.remote.release_device(device);
    }
    pub async fn initial_skills(&self, cwd: &str) -> Result<Value, AppError> {
        let page = self
            .rpc("skills/list", json!({"cwds":[cwd],"forceReload":false}))
            .await?;
        Ok(json!({"skills":options::skills(&page,cwd)?}))
    }

    pub fn new() -> Self {
        Self {
            registry: Default::default(),
            agents: Default::default(),
            #[cfg(windows)]
            remote: Default::default(),
            socket_path: codex_home()
                .join("app-server-control")
                .join("app-server-control.sock"),
        }
    }

    pub async fn control_status(&self) -> &'static str {
        match self
            .rpc_before(
                "model/list",
                json!({"limit":1}),
                std::time::Duration::from_millis(if cfg!(windows) { 2000 } else { 600 }),
            )
            .await
        {
            Ok(value) if value["data"].is_array() => "ready",
            Ok(_) => "unsupported",
            Err(e) => match e.code.as_deref() {
                Some("CODEX_OFFLINE") => "offline",
                Some("CODEX_TIMEOUT") => "timeout",
                Some("CODEX_UNTRUSTED_ENDPOINT") => "untrusted",
                Some("CODEX_UNSUPPORTED") => "unsupported",
                _ => "failed",
            },
        }
    }

    /// Performs one JSON-RPC round trip on a dedicated control connection:
    /// `initialize` -> `initialized` -> request -> close.
    pub async fn rpc(&self, method: &str, params: Value) -> Result<Value, AppError> {
        self.rpc_before(method, params, std::time::Duration::from_secs(15))
            .await
    }

    async fn rpc_before(
        &self,
        method: &str,
        params: Value,
        wait: std::time::Duration,
    ) -> Result<Value, AppError> {
        self.rpc_checked(method, params, wait, || Ok(())).await
    }

    async fn rpc_checked(
        &self,
        method: &str,
        params: Value,
        wait: std::time::Duration,
        verify: impl FnOnce() -> Result<(), AppError>,
    ) -> Result<Value, AppError> {
        let path = self.socket_path.clone();
        let method = method.to_string();
        let fut = async move {
            use futures_util::SinkExt;
            use tokio_tungstenite::tungstenite::Message;

            let stream = connect_control(&path).await?;
            let (mut ws, _) = tokio_tungstenite::client_async("ws://localhost/", stream)
                .await
                .map_err(|_| codex_offline())?;

            let initialize = json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "clientInfo": {
                        "name": "jmux",
                        "title": "JMux",
                        "version": RUNNING_VERSION
                    }
                }
            });
            ws.send(Message::Text(initialize.to_string().into()))
                .await
                .map_err(|_| codex_offline())?;
            let _ = read_response(&mut ws, 1).await?;
            let initialized = json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} });
            let _ = ws.send(Message::Text(initialized.to_string().into())).await;

            let request = json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": method,
                "params": params
            });
            verify()?;
            ws.send(Message::Text(request.to_string().into()))
                .await
                .map_err(|_| codex_offline())?;
            let value = read_response(&mut ws, 2).await?;
            let _ = ws.close(None).await;
            Ok::<Value, AppError>(value)
        };
        match tokio::time::timeout(wait, fut).await {
            Ok(result) => result,
            Err(_) => Err(AppError::new(
                502,
                "CODEX_TIMEOUT",
                "Codex request timed out.",
            )),
        }
    }

    #[cfg(not(windows))]
    pub async fn detail(&self, id: &str) -> Result<Value, AppError> {
        validate_thread_id(id)?;
        let value = self
            .rpc(
                "thread/read",
                json!({ "threadId": id, "includeTurns": false }),
            )
            .await?;
        Ok(value.get("thread").cloned().unwrap_or(value))
    }

    pub async fn git_changes(
        &self,
        session: &Session,
        id: &str,
        body: &Value,
    ) -> Result<Value, AppError> {
        let stale = runtime::stale;
        let view = body["attachment"].as_str().ok_or_else(stale)?;
        let rt = self.registry.bound(session, id, view)?;
        let current = rt.current().await?;
        let cwd = current["cwd"]
            .as_str()
            .filter(|path| {
                std::path::Path::new(path).is_absolute() && body["expectedRoot"] == *path
            })
            .ok_or_else(stale)?;
        #[cfg(windows)]
        let _directory = rt.verify_workspace()?;
        #[cfg(target_os = "linux")]
        let directory = crate::workspace::open(std::path::Path::new(cwd), true)?;
        let changes = git::inspect(cwd, body, git::local).await?;
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::MetadataExt;
            let identity = |dir: &std::fs::File| {
                dir.metadata()
                    .map(|meta| (meta.dev(), meta.ino()))
                    .map_err(|_| stale())
            };
            let current = crate::workspace::open(std::path::Path::new(cwd), true)?;
            if identity(&directory)? != identity(&current)? {
                return Err(stale());
            }
        }
        if rt.current().await?["cwd"] != cwd {
            return Err(stale());
        }
        rt.verify(session, view)?;
        Ok(changes)
    }

    pub async fn file_text(
        &self,
        session: &Session,
        id: &str,
        body: &Value,
    ) -> Result<axum::response::Response, AppError> {
        let view = body["attachment"].as_str().ok_or_else(runtime::stale)?;
        let rt = self.registry.bound(session, id, view)?;
        let detail = rt.current().await?;
        let cwd = detail["cwd"].as_str().ok_or_else(runtime::stale)?;
        let expected = body["expectedRoot"].as_str().ok_or_else(runtime::stale)?;
        let path = body["path"].as_str().ok_or_else(actions::invalid)?;
        if cwd != expected || !std::path::Path::new(path).is_absolute() {
            return Err(runtime::stale());
        }
        #[cfg(windows)]
        let _dir = rt.verify_workspace()?;
        #[cfg(windows)]
        let response = crate::workspace::windows::browser_file(cwd, path, body)?;
        #[cfg(not(windows))]
        let relative = path.strip_prefix('/').ok_or_else(actions::invalid)?;
        #[cfg(not(windows))]
        let response = crate::workspace::file_response(cwd, relative, body["download"] == true)?;
        if rt.current().await?["cwd"] != detail["cwd"] {
            return Err(runtime::stale());
        }
        rt.verify(session, view)?;
        Ok(response)
    }

    /// Workspace file listing for a task's working directory. The daemon owns
    /// the cwd, so the thread is read first, then the same guarded listing as
    /// the tmux takeover API is reused.
    pub async fn files(
        &self,
        session: &Session,
        id: &str,
        body: &Value,
    ) -> Result<Value, AppError> {
        let view = body["attachment"].as_str().ok_or_else(runtime::stale)?;
        let rt = self.registry.bound(session, id, view)?;
        let detail = rt.current().await?;
        let expected = body["expectedRoot"].as_str();
        #[cfg(not(windows))]
        let page = body["page"].as_i64().ok_or_else(actions::invalid)?;
        let cwd = detail["cwd"].as_str().ok_or_else(runtime::stale)?;
        if Some(cwd) != expected {
            return Err(runtime::stale());
        }
        let directory = body["directory"].as_str().ok_or_else(actions::invalid)?;
        #[cfg(windows)]
        let _dir = rt.verify_workspace()?;
        #[cfg(windows)]
        let items = crate::workspace::windows::browser_listing(cwd, directory, body).await?;
        #[cfg(not(windows))]
        let relative = directory.strip_prefix('/').ok_or_else(actions::invalid)?;
        #[cfg(not(windows))]
        let items = match body["query"].as_str().filter(|q| !q.is_empty()) {
            Some(query) => crate::transcript::search_files(relative, query).await?,
            None => crate::transcript::list_workspace_files(
                Some("/"),
                Some("/"),
                Some(relative),
                Some(page),
            )?,
        };
        if rt.current().await?["cwd"] != detail["cwd"] {
            return Err(runtime::stale());
        }
        rt.verify(session, view)?;
        Ok(items)
    }
}

#[cfg(windows)]
const THREAD_SOURCES: [&str; 10] = [
    "cli",
    "vscode",
    "exec",
    "appServer",
    "subAgent",
    "subAgentReview",
    "subAgentCompact",
    "subAgentThreadSpawn",
    "subAgentOther",
    "unknown",
];

fn validate_thread_id(id: &str) -> Result<(), AppError> {
    if uuid::Uuid::parse_str(id).is_err() {
        return Err(AppError::new(404, "TASK_NOT_FOUND", "Unknown task."));
    }
    Ok(())
}

fn codex_offline() -> AppError {
    AppError::new(503, "CODEX_OFFLINE", "Codex control socket is unavailable.")
}

async fn read_response<S>(
    ws: &mut tokio_tungstenite::WebSocketStream<S>,
    expected_id: i64,
) -> Result<Value, AppError>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    loop {
        let Some(frame) = ws.next().await else {
            return Err(codex_offline());
        };
        let message = frame.map_err(|_| codex_offline())?;
        match message {
            Message::Text(text) => {
                let parsed: Value = match serde_json::from_str(text.as_str()) {
                    Ok(value) => value,
                    Err(_) => continue,
                };
                if parsed.get("method").is_some()
                    || parsed.get("id").and_then(|v| v.as_i64()) != Some(expected_id)
                {
                    continue;
                }
                if let Some(error) = parsed.get("error") {
                    return Err(map_rpc_error(error));
                }
                return Ok(parsed.get("result").cloned().unwrap_or(Value::Null));
            }
            Message::Ping(payload) => {
                let _ = ws.send(Message::Pong(payload)).await;
            }
            Message::Close(_) => return Err(codex_offline()),
            _ => {}
        }
    }
}

fn map_rpc_error(error: &Value) -> AppError {
    let code = error.get("code").and_then(|v| v.as_i64()).unwrap_or(0);
    let message = error
        .get("message")
        .and_then(|v| v.as_str())
        .unwrap_or("Codex request failed.");
    let lower = message.to_ascii_lowercase();
    // Windows 控制端错误可能包含未授权路径。分类仍使用原始信息。
    #[cfg(windows)]
    let message = "Codex request failed.";
    #[cfg(windows)]
    if code == 403 || lower.starts_with("403 ") || lower.contains("forbidden") {
        return AppError::new(502, "CODEX_FORBIDDEN", message);
    }
    #[cfg(windows)]
    if code == 401
        || [
            "login",
            "sign in",
            "not authenticated",
            "authentication required",
            "unauthorized",
        ]
        .iter()
        .any(|s| lower.contains(s))
        || lower.starts_with("401 ")
    {
        return AppError::new(502, "CODEX_UNAUTHORIZED", message);
    }
    if lower.contains("unmaterialized") || lower.contains("not materialized") {
        AppError::new(409, "UNMATERIALIZED", "No stored turns yet.")
    } else if lower.contains("unsupported") || code == -32601 {
        AppError::new(502, "CODEX_UNSUPPORTED", message)
    } else if lower.contains("stale") || lower.contains("cursor") {
        AppError::new(409, "CODEX_STALE", message)
    } else if lower.contains("active writer") || lower.contains("already attached") {
        AppError::new(409, "CODEX_ACTIVE_WRITER", message)
    } else if lower.contains("not found") {
        AppError::new(404, "TASK_NOT_FOUND", message)
    } else {
        AppError::new(502, "CODEX_FAILED", message)
    }
}

#[cfg(all(unix, test))]
mod fixture;

#[cfg(all(test, windows))]
#[test]
fn redacted_quota_error() {
    let err = map_rpc_error(&json!({"message":"Authentication required: private"}));
    assert_eq!(err.code.as_deref(), Some("CODEX_UNAUTHORIZED"));
    assert!(!err.message.contains("private"));
    for input in [
        json!({"code":403,"message":"Authentication required: private"}),
        json!({"code":-32600,"message":"Forbidden: private"}),
    ] {
        let err = map_rpc_error(&input);
        assert_eq!(err.code.as_deref(), Some("CODEX_FORBIDDEN"));
        assert!(!err.message.contains("private"));
    }
}
