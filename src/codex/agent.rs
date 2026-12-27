//! 子线程可能没有独立的账号目录行。在父视图中核实关系，此后使用子线程自己的连接和操作队列。
use super::{history, runtime::Runtime, validate_thread_id, CodexTasks, Session};
use crate::errors::AppError;
use serde_json::{json, Value};

fn unavailable() -> AppError {
    AppError::new(404, "TASK_NOT_FOUND", "Unknown task.")
}

// 只缓存已解析的路由，手机切到后台导致连接回收后仍能重连。每次接入都要复核账号及关系。
#[derive(Default)]
pub(super) struct Links(std::sync::Mutex<std::collections::VecDeque<(i64, String, Binding)>>);
impl Links {
    pub(super) fn remember(&self, user: i64, key: &str, binding: Binding) {
        let mut rows = self.0.lock().unwrap();
        rows.retain(|(owner, id, _)| *owner != user || id != key);
        rows.push_front((user, key.to_owned(), binding));
        rows.truncate(128);
    }
    pub(super) fn lookup(&self, user: i64, key: &str) -> Option<Binding> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .find(|(owner, id, _)| *owner == user && id == key)
            .map(|row| row.2.clone())
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct Binding {
    pub(super) cwd: String,
    pub(super) id: String,
    parents: Vec<String>,
}

async fn member(rt: &Runtime, id: &str, parent: &str, cwd: &str) -> Result<Value, AppError> {
    let mut result = rt
        .call("thread/read", json!({"threadId":id,"includeTurns":false}))
        .await?;
    let child = &result["thread"];
    let declared = &child["parentThreadId"];
    let source = &child["source"]["subAgent"]["thread_spawn"]["parent_thread_id"];
    if child["id"] != id
        || child["cwd"] != cwd
        || !(declared == parent || source == parent)
        || !(declared.is_null() || declared == parent)
        || !(source.is_null() || source == parent)
    {
        return Err(unavailable());
    }
    Ok(result["thread"].take())
}

impl Binding {
    pub(super) async fn child(rt: &Runtime, id: &str) -> Result<Self, AppError> {
        validate_thread_id(id)?;
        let mut parents = rt
            .agent
            .get()
            .map(|v| v.parents.clone())
            .unwrap_or_default();
        parents.push(rt.thread.clone());
        if parents.len() > 16 || parents.iter().any(|p| p == id) {
            return Err(unavailable());
        }
        let current = rt.current().await?;
        let cwd = current["cwd"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(unavailable)?;
        member(rt, id, &rt.thread, cwd).await?;
        Ok(Self {
            cwd: cwd.to_owned(),
            id: id.to_owned(),
            parents,
        })
    }

    pub(super) fn bind(self, rt: &Runtime) -> Result<(), AppError> {
        if rt.thread != self.id {
            return Err(unavailable());
        }
        if let Err(other) = rt.agent.set(self) {
            if rt.agent.get() != Some(&other) {
                return Err(unavailable());
            }
        }
        Ok(())
    }

    pub(super) async fn current(&self, rt: &Runtime) -> Result<Value, AppError> {
        let (root, rest) = self.parents.split_first().ok_or_else(unavailable)?;
        let mut params = history::scope(None);
        params["includedThreadIds"] = json!([root]);
        params["limit"] = json!(1);
        params["cwd"] = json!(self.cwd);
        let catalog = rt.call("thread/list", params).await?;
        let row = &catalog["data"][0];
        if row["id"] != *root || row["cwd"] != self.cwd {
            return Err(unavailable());
        }
        #[cfg(windows)]
        let _pin = if let Some(scope) = &rt.remote {
            scope.verify()?;
            None
        } else {
            Some(rt.pin_workspace(&self.cwd)?)
        };
        let mut parent = root;
        for id in rest {
            member(rt, id, parent, &self.cwd).await?;
            parent = id;
        }
        let child = member(rt, &rt.thread, parent, &self.cwd).await?;
        #[cfg(windows)]
        if let Some(scope) = &rt.remote {
            return Ok(scope.with_options(child));
        }
        Ok(child)
    }
}

impl CodexTasks {
    pub(crate) async fn resolve_agent(
        &self,
        session: &Session,
        parent: &str,
        view: &str,
        child: &str,
    ) -> Result<Value, AppError> {
        let rt = self.registry.bound(session, parent, view)?;
        let binding = Binding::child(&rt, child).await?;
        rt.verify(session, view)?;
        self.agents.remember(session.user.id, child, binding);
        Ok(json!({"id":child}))
    }
}

#[cfg(test)]
mod tests;
