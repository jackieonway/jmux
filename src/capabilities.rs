//! Control operations are denied unless both this build and the operator permit them.
use crate::{auth, errors::AppError, state::AppState};
use axum::{
    extract::{MatchedPath, Request, State},
    http::{HeaderMap, Method},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    Task,
    Pending,
    Approval,
    Terminal,
    Session,
    Upload,
    Preferences,
}
use Capability::*;

impl Capability {
    pub fn enabled(self) -> bool {
        let flag = match self {
            Pending => "",
            Task => "JMUX_TASK_WRITE",
            Approval => "JMUX_APPROVAL",
            Terminal => "JMUX_TERMINAL_WRITE",
            Session => "JMUX_SESSION_WRITE",
            Upload => "JMUX_UPLOAD",
            Preferences => "JMUX_PREFERENCES",
        };
        if self == Pending {
            return false;
        }
        let global = std::env::var_os("JMUX_READ_ONLY");
        let setting = std::env::var_os(flag);
        self.allowed(global.as_deref(), setting.as_deref())
    }
    fn allowed(self, global: Option<&std::ffi::OsStr>, setting: Option<&std::ffi::OsStr>) -> bool {
        if global.is_some_and(|v| v != "0")
            || (cfg!(windows) && !matches!(self, Terminal | Preferences | Task | Approval | Upload))
        {
            return false;
        }
        // An operator flag must not activate an unfinished dispatch path.
        match self {
            Terminal => {
                cfg!(any(windows, target_os = "linux")) && setting.is_some_and(|v| v == "1")
            }
            Task | Approval | Upload => setting.is_some_and(|v| v == "1"),
            Preferences => setting.is_none_or(|v| v == "1"),
            _ => false,
        }
    }
}

fn provider(cli: &str, available: bool, tasks: bool) -> serde_json::Value {
    let mut kinds = vec![];
    if available {
        kinds.push("terminal");
    }
    if tasks && cli == "codex" {
        kinds.push("codex");
    }
    json!({"available":available,"kinds":kinds})
}

fn mirror_read() -> bool {
    #[cfg(windows)]
    {
        crate::windows_mirror::enabled()
    }
    #[cfg(not(windows))]
    {
        cfg!(target_os = "linux")
    }
}

pub(crate) fn can_read_tasks(state: &AppState, user: i64) -> bool {
    #[cfg(windows)]
    {
        state
            .db
            .get_first_user()
            .is_some_and(|owner| owner.id == user)
            && crate::workspace::windows::workspaces().is_some()
    }
    #[cfg(not(windows))]
    {
        let _ = (state, user);
        cfg!(target_os = "linux")
    }
}

fn task_route(path: &str) -> bool {
    matches!(
        path,
        "/api/jmux/codex-tasks"
            | "/api/jmux/codex-remote"
            | "/api/jmux/codex-remote/{workspace}/directories"
            | "/api/jmux/codex-remote/{workspace}/claude"
            | "/api/jmux/codex-remote/{workspace}/models"
            | "/api/jmux/codex-remote/{workspace}/initial/{kind}"
            | "/api/jmux/codex-remote/{workspace}/start"
            | "/api/jmux/codex-remote/summary/{workspace}"
            | "/api/jmux/codex-remote/{workspace}"
            | "/api/jmux/codex-remote/{workspace}/{thread}"
            | "/api/jmux/codex-remote/{workspace}/{thread}/control"
            | "/api/jmux/codex-remote/{workspace}/{thread}/{resource}"
            | "/api/jmux/codex-remote/{workspace}/{thread}/prompts/{prompt}"
            | "/api/jmux/codex-tasks/catalog"
            | "/api/jmux/codex-tasks/{id}"
            | "/api/jmux/codex-tasks/{id}/history"
            | "/api/jmux/codex-tasks/{id}/agent"
            | "/api/jmux/codex-tasks/{id}/files"
            | "/api/jmux/codex-tasks/{id}/file"
            | "/api/jmux/codex-tasks/{id}/changes"
            | "/api/jmux/codex-tasks/{id}/item-image"
            | "/api/jmux/codex-tasks/{id}/release"
            | "/api/jmux/codex-tasks/{id}/models"
            | "/api/jmux/codex-tasks/{id}/skills"
            | "/api/jmux/codex-tasks/{id}/messages"
            | "/api/jmux/codex-tasks/{id}/interrupt"
            | "/api/jmux/codex-tasks/{id}/terminal"
            | "/api/jmux/codex-tasks/{id}/archived"
            | "/api/jmux/codex-tasks/{id}/commands"
            | "/api/jmux/codex-tasks/{id}/goal"
            | "/api/jmux/codex-tasks/{id}/prompts/{prompt}"
            | "/api/providers/models"
            | "/api/providers/initial/{kind}"
    )
}

pub(crate) fn quota_access(state: &AppState, user: i64) -> bool {
    cfg!(target_os = "linux")
        || (cfg!(windows)
            && state
                .db
                .get_first_user()
                .is_some_and(|owner| owner.id == user))
}

pub async fn status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let session = match auth::require_auth(&state, &headers) {
        Ok(session) => session,
        Err(r) => return r,
    };
    let linux = cfg!(target_os = "linux");
    let read = can_read_tasks(&state, session.user.id);
    let transport = if read {
        state.codex.control_status().await
    } else {
        "disabled"
    };
    if let Err(r) = auth::require_auth(&state, &headers) {
        return r;
    }
    #[cfg(windows)]
    let files = read || (Terminal.enabled() && crate::workspace::windows::workspaces().is_some());
    #[cfg(not(windows))]
    let files = linux;
    #[cfg(windows)]
    let remote = read && session.credential_id.is_some() && crate::codex::remote::enabled();
    #[cfg(not(windows))]
    let remote = false;
    let control = read && transport == "ready";
    let describe = |cli: &str| provider(cli, crate::provider_cli::resolve(cli).is_some(), read);
    Json(json!({"platform":std::env::consts::OS,"codexTransport":transport,"providers":{"codex":describe("codex"),"claude":describe("claude")},"protocolVersion":crate::config::PROTOCOL_VERSION,"assetRevision":crate::asset_revision(),
        "serverVersion":crate::config::RUNNING_VERSION,"bootId":state.boot_id,"capabilities":{
        "contractVersion":1,"taskRead":read,"codexControl":control,"remoteCodex":remote,
        "taskTerminal":linux || (control && Terminal.enabled()),"taskModels":read,"taskGoal":read,"taskArchive":linux || (control && Task.enabled()),
        "fileRead":files,"gitChanges":read,"download":files,"notifications":cfg!(any(windows,target_os="linux")),"quota":quota_access(&state,session.user.id),"mirrorRead":mirror_read(),
        "tmuxDiscovery":linux,"terminalRecovery":linux,"claudeChat":linux || (cfg!(windows) && Terminal.enabled()),
        "claudeHistory":linux || (cfg!(windows) && Terminal.enabled()),
        "taskWrite":read && Task.enabled(),"approval":read && Approval.enabled(),"terminalWrite":Terminal.enabled(),
        "sessionWrite":Session.enabled(),"upload":Upload.enabled() && (linux || (read && Task.enabled()) || Terminal.enabled()),"preferences":Preferences.enabled()
    }})).into_response()
}

fn required(path: &str) -> Option<Capability> {
    let path = path.strip_prefix("/api/jmux").unwrap_or(path);
    if path.starts_with("/api/settings/")
        || path == "/status/claude-quota"
        || path == "/claude/archive"
    {
        return Some(Preferences);
    }
    if path == "/diagnostics" || path == "/codex-tasks/{id}/release" {
        return None;
    }
    if matches!(
        path,
        "/sessions/{id}/files"
            | "/codex-tasks/{id}/files"
            | "/codex-tasks/{id}/file"
            | "/codex-tasks/{id}/changes"
    ) {
        return None;
    }
    if path.starts_with("/sessions/") {
        return Some(Pending);
    }
    if path.contains("/prompts/") {
        return Some(Approval);
    }
    if path == "/api/providers/dedicated/{id}/attachments" {
        return Some(Upload);
    }
    if path == "/api/providers/dedicated/{id}/files" {
        return None;
    }
    if path == "/api/providers/dedicated/{id}/goal"
        || path == "/api/providers/initial/{kind}"
        || path == "/api/providers/dedicated"
        || path == "/codex-tasks/{id}/terminal"
    {
        return Some(Terminal);
    }
    if path == "/codex-remote/{workspace}/{thread}/{resource}"
        || path == "/codex-remote/{workspace}/{thread}/control"
        || path == "/codex-remote/{workspace}/initial/{kind}"
        || path == "/codex-remote/{workspace}/start"
    {
        return Some(Task);
    }
    if path.starts_with("/codex-tasks/") {
        return Some(
            if path.ends_with("/messages")
                || path.ends_with("/interrupt")
                || path.ends_with("/commands")
                || path.ends_with("/archived")
            {
                Task
            } else {
                Pending
            },
        );
    }
    Some(Session)
}

pub async fn guard(State(state): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    if cfg!(windows) {
        if let Some(route) = req.extensions().get::<MatchedPath>() {
            let path = route.as_str();
            let task_allowed = if path == "/api/providers/initial/{kind}"
                && req.uri().path() == "/api/providers/initial/files"
            {
                Terminal.enabled()
            } else if task_route(path) {
                let session = match auth::require_auth(&state, req.headers()) {
                    Ok(session) => session,
                    Err(r) => return r,
                };
                can_read_tasks(&state, session.user.id)
            } else {
                false
            };
            // 下载票据由两类文件接口签发。取件时仍在 download 内核验当前账号、设备及会话版本。
            #[cfg(windows)]
            let transfer = path == "/api/jmux/downloads/{ticket}/{name}"
                && crate::workspace::windows::workspaces().is_some();
            #[cfg(not(windows))]
            let transfer = false;
            if !task_allowed
                && !transfer
                && (path.starts_with("/api/jmux/")
                    || path.starts_with("/api/providers/")
                    || path.starts_with("/api/settings/"))
                && !(mirror_read()
                    && matches!(
                        path,
                        "/api/jmux/sessions"
                            | "/api/jmux/sessions/{id}/detail"
                            | "/api/jmux/claude/archive"
                    ))
                && !(matches!(
                    path,
                    "/api/providers/dedicated/{id}/history"
                        | "/api/jmux/claude/archive"
                        | "/api/providers/dedicated/{id}/goal"
                        | "/api/providers/dedicated/{id}/skills"
                        | "/api/providers/dedicated/{id}/attachments"
                        | "/api/providers/dedicated/{id}/files"
                        | "/api/providers/dedicated/{id}/{kind}/{message}/{index}"
                ) && Terminal.enabled())
                && !matches!(
                    path,
                    "/api/jmux/capabilities"
                        | "/api/jmux/status"
                        | "/api/jmux/status/claude-quota"
                        | "/api/jmux/diagnostics"
                        | "/api/jmux/claude/models"
                        | "/api/providers/fs/dir-suggestions"
                        | "/api/providers/dedicated"
                        | "/api/settings/locale"
                        | "/api/settings/access"
                        | "/api/settings/notification-preferences"
                        | "/api/settings/completion-notifications/status"
                        | "/api/settings/completion-notifications"
                        | "/api/settings/push/vapid-public-key"
                        | "/api/settings/push/subscribe"
                        | "/api/settings/push/register"
                        | "/api/settings/push/unsubscribe"
                        | "/api/settings/push/test"
                        | "/api/settings/push/test/{id}"
                )
            {
                if let Err(r) = auth::require_auth(&state, req.headers()) {
                    return r;
                }
                return AppError::new(403, "CONTROL_DISABLED", "当前平台不支持此功能。")
                    .into_response();
            }
        }
    }
    if !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS) {
        if let Some(route) = req.extensions().get::<MatchedPath>() {
            let path = route.as_str();
            if path.starts_with("/api/jmux/")
                || path.starts_with("/api/providers/")
                || path.starts_with("/api/settings/")
            {
                if let Some(cap) = required(path) {
                    if let Err(r) = auth::require_auth(&state, req.headers()) {
                        return r;
                    }
                    if !cap.enabled() {
                        return AppError::new(
                            403,
                            "CONTROL_DISABLED",
                            "Control disabled. Refresh to check capabilities.",
                        )
                        .into_response();
                    }
                    let matches = |key: &str, expected: &str| {
                        req.headers().get(key).is_some_and(|v| v == expected)
                    };
                    if !matches("x-jmux-boot", &state.boot_id)
                        || !matches("x-jmux-assets", crate::asset_revision())
                        || !matches(
                            "x-jmux-protocol",
                            &crate::config::PROTOCOL_VERSION.to_string(),
                        )
                    {
                        return AppError::new(
                            409,
                            "CLIENT_STALE",
                            "Refresh this page before submitting.",
                        )
                        .into_response();
                    }
                }
            }
        }
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn provider_matrix() {
        assert_eq!(provider("codex", true, false)["kinds"], json!(["terminal"]));
        assert_eq!(provider("claude", false, false)["kinds"], json!([]));
        assert_eq!(provider("claude", true, true)["kinds"], json!(["terminal"]));
        assert_eq!(
            provider("codex", true, true)["kinds"],
            json!(["terminal", "codex"])
        );
    }
    #[test]
    fn shared_is_always_read_only() {
        for suffix in [
            "prompt",
            "prompt/custom",
            "model",
            "close",
            "alias",
            "send",
            "input",
        ] {
            assert_eq!(
                required(&format!("/api/jmux/sessions/{{id}}/{suffix}")),
                Some(Pending)
            );
        }
        assert_eq!(
            required("/api/jmux/codex-tasks/{id}/prompts/{prompt}"),
            Some(Approval)
        );
    }
    #[test]
    fn disabled_at_dispatch() {
        for cap in [Task, Approval, Terminal, Session, Upload, Preferences] {
            assert!(!cap.allowed(Some("1".as_ref()), Some("1".as_ref())));
            assert!(!cap.allowed(None, Some("0".as_ref())));
        }
    }
}
