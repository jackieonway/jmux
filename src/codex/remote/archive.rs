//! 仅用受管主机的官方线程接口变更归档状态。客户端不能传入 RPC 名称或删除路径。
use super::*;
use crate::{
    auth::Session,
    codex::{actions::invalid as bad_request, runtime::stale},
};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    Archive,
    Restore,
    Delete,
}

impl Action {
    fn parse(body: &Value) -> Result<Self, AppError> {
        match body["action"].as_str() {
            Some("archive") => Ok(Self::Archive),
            Some("restore") => Ok(Self::Restore),
            Some("delete") if body["confirmed"] == true => Ok(Self::Delete),
            _ => Err(bad_request()),
        }
    }
}

pub(super) fn revision(row: &Value, key: &Value, version: Uuid) -> Option<String> {
    if !matches!(remote_status(&row["status"]), "idle" | "notLoaded")
        || row["externalRunning"] == true
        || row["status"]["activeFlags"]
            .as_array()
            .is_some_and(|flags| !flags.is_empty())
    {
        return None;
    }
    Some(digest(json!([
        version.to_string(),
        key,
        row["id"],
        row["cwd"],
        row["createdAt"],
        row["updatedAt"].as_i64()?
    ])))
}

fn unknown() -> AppError {
    AppError::new(
        502,
        "OUTCOME_UNKNOWN",
        "远程操作结果未确认，请刷新会话和归档列表后核对。",
    )
}

// 不能仅凭公开标识操作线程。精确查询同一连接的当前账号，旧端不支持筛选时拒绝操作。
async fn lookup(
    client: &mut transport::Connection,
    project: &catalog::Workspace,
    id: &str,
    cwd: &str,
    archived: bool,
) -> Result<Option<Value>, AppError> {
    if (client.platform == "windows") == cwd.starts_with('/') {
        return Err(stale());
    }
    let mut params = catalog_params(project, archived);
    params["includedThreadIds"] = json!([id]);
    params["useStateDbOnly"] = json!(true);
    let page = client.request("thread/list", params).await?;
    if !page["nextCursor"].is_null() {
        return Err(stale());
    }
    match page["data"].as_array().ok_or_else(invalid)?.as_slice() {
        [] => Ok(None),
        [row] if row["id"] == id && row["cwd"] == cwd => Ok(Some(row.clone())),
        _ => Err(stale()),
    }
}

pub(super) async fn manage(
    state: &Arc<AppState>,
    session: &Session,
    project: &catalog::Workspace,
    key: &str,
    body: &Value,
) -> Result<Value, AppError> {
    let action = Action::parse(body)?;
    let archived = action != Action::Archive;
    let cwd = body["expectedRoot"].as_str().ok_or_else(bad_request)?;
    let id = key
        .get(..32)
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(denied)?
        .to_string();
    if !project.account
        || !project.writable()
        || !project.contains(cwd)
        || thread_key(&project.id, &id, cwd, true, archived) != key
    {
        return Err(stale());
    }
    let scope = Scope::for_folder(&state.codex, project, cwd)?;
    let registry = &state.codex.remote;
    let version = registry.archive_version(&project.id);
    let verify = || {
        if session.credential_id.is_none()
            || !can_read_tasks(state, session.user.id)
            || session.expires_at_seconds <= crate::util::now_ms() / 1000
            || state
                .db
                .session_version(session.user.id, session.credential_id.as_deref())
                != Some(session.version)
            || registry.archive_version(&project.id) != version
        {
            return Err(stale());
        }
        scope.verify()
    };
    verify()?;
    let preflight = |err: AppError| match err.code.as_deref() {
        Some("CODEX_FAILED" | "CODEX_UNAUTHORIZED" | "CODEX_FORBIDDEN") => AppError::new(
            502,
            "ARCHIVE_CHECK_FAILED",
            "远程会话校验失败，操作未发送。",
        ),
        _ => err,
    };
    let mut client = project.connect().await.map_err(preflight)?;
    let row = lookup(&mut client, project, &id, cwd, archived)
        .await
        .map_err(preflight)?
        .ok_or_else(stale)?;
    let expected = revision(&row, &json!(key), version).ok_or_else(stale)?;
    if body["archiveRevision"] != expected {
        return Err(stale());
    }
    // 仅按账号内的线程 ID 修改索引。原临时工作树可以已经移除，不读写其文件系统。
    if !archived {
        let latest = client
            .request(
                "thread/turns/list",
                json!({"threadId":id,
            "limit":1,"sortDirection":"desc","itemsView":"notLoaded"}),
            )
            .await
            .map_err(preflight)?;
        let turns = latest["data"].as_array().ok_or_else(invalid)?;
        if turns.iter().any(|turn| {
            !matches!(
                turn["status"].as_str(),
                Some("completed" | "interrupted" | "failed")
            )
        }) {
            return Err(stale());
        }
    }
    // 再次检查目录和当前账号的列表，避免把已恢复的归档或更新过的会话送入删除接口。
    if lookup(&mut client, project, &id, cwd, !archived)
        .await
        .map_err(preflight)?
        .is_some()
    {
        return Err(stale());
    }
    let current = lookup(&mut client, project, &id, cwd, archived)
        .await
        .map_err(preflight)?
        .ok_or_else(stale)?;
    if revision(&current, &json!(key), version).as_deref() != Some(expected.as_str()) {
        return Err(stale());
    }
    let result = client
        .archive(action, &id, || {
            verify()?;
            registry.archive_changed(&project.id);
            Ok(())
        })
        .await;
    let acknowledged = match result {
        Ok(reply) => {
            reply.is_object() && (action != Action::Restore || reply["thread"]["id"] == id)
        }
        Err(e) => match e.code.as_deref() {
            Some("CODEX_UNSUPPORTED") => {
                return Err(AppError::new(
                    502,
                    "CODEX_UNSUPPORTED",
                    "此远程 Codex 版本不支持该操作。",
                ))
            }
            Some("CODEX_OFFLINE" | "CODEX_REMOTE_OFFLINE") => false,
            _ => return Err(e),
        },
    };
    // 两个列表都没有记录也可能是账号切换。删除必须收到明确回执。
    if !acknowledged && action == Action::Delete {
        return Err(unknown());
    }
    // 归档索引可能稍晚才可见。只重试读取，连接中断时仍绑定同一授权主机、目录和线程。
    let mut reconnect = !acknowledged;
    for delay in [0, 250, 750, 1500] {
        if delay > 0 {
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
        scope.verify().map_err(|_| unknown())?;
        if reconnect {
            client = project.connect().await.map_err(|_| unknown())?;
            reconnect = false;
        }
        let check = async {
            let active = lookup(&mut client, project, &id, cwd, false).await?;
            let saved = lookup(&mut client, project, &id, cwd, true).await?;
            Ok::<_, AppError>(
                active.is_some() == (action == Action::Restore)
                    && saved.is_some() == (action == Action::Archive),
            )
        }
        .await;
        match check {
            Ok(true) => {
                scope.verify().map_err(|_| unknown())?;
                return Ok(json!({"ok":true}));
            }
            Ok(false) => {}
            Err(e)
                if matches!(
                    e.code.as_deref(),
                    Some("CODEX_OFFLINE" | "CODEX_REMOTE_OFFLINE")
                ) =>
            {
                reconnect = true
            }
            Err(_) => return Err(unknown()),
        }
    }
    Err(unknown())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_requires_idle_revision_and_explicit_delete() {
        assert!(Action::parse(&json!({"action":"delete","confirmed":"true"})).is_err());
        assert!(Action::parse(&json!({"action":"delete","confirmed":true})).is_ok());
        let versions = Registry::default();
        let a = versions.archive_version("a");
        let b = versions.archive_version("b");
        let key = json!("key");
        let mut row = json!({"id":"id","cwd":"/repo","updatedAt":1,"status":{"type":"idle"}});
        let before = revision(&row, &key, a).unwrap();
        versions.archive_changed("a");
        assert_ne!(versions.archive_version("a"), a);
        assert_eq!(versions.archive_version("b"), b);
        for field in ["cwd", "updatedAt", "id"] {
            let mut changed = row.clone();
            changed[field] = json!(2);
            assert_ne!(revision(&changed, &key, a).unwrap(), before);
        }
        for status in ["active", "unknown", "systemError"] {
            row["status"]["type"] = json!(status);
            assert!(revision(&row, &key, a).is_none());
        }
    }
}
