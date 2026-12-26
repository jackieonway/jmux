//! Per-runtime events. Never forward the daemon packet or publish it on AppState.events.
use super::runtime::{stale, Runtime};
use crate::{auth::Session, errors::AppError, state::AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::broadcast;

pub fn project(packet: &Value) -> Option<Value> {
    let params = &packet["params"];
    let kind = match packet["method"].as_str()? {
        "item/tool/call" => return None,
        _ if packet.get("id").is_some() => "task.prompt.created",
        "serverRequest/resolved" => "task.prompt.resolved",
        "turn/started" => "task.turn.started",
        "turn/completed" if params["turn"]["status"] == "interrupted" => "task.turn.interrupted",
        "turn/completed" => "task.turn.completed",
        "thread/status/changed" => "task.status.changed",
        "item/started" => "task.item.started",
        "item/completed" => "task.item.completed",
        "item/agentMessage/delta" => "task.message.delta",
        "item/reasoning/summaryTextDelta" => "task.summary.delta",
        _ => return None,
    };
    let mut msg = json!({"kind":kind});
    if let Some(turn) = params["turnId"].as_str().or(params["turn"]["id"].as_str()) {
        msg["turnId"] = json!(turn);
    }
    if let Some(item) = params["itemId"].as_str().or(params["item"]["id"].as_str()) {
        msg["itemId"] = json!(item);
    }
    if kind == "task.summary.delta" {
        msg["summaryIndex"] = json!(params["summaryIndex"].as_u64().filter(|i| *i < 64)?);
    }
    if matches!(kind, "task.message.delta" | "task.summary.delta") {
        msg["delta"] = json!(params["delta"].as_str()?);
    }
    if msg.to_string().len() > 32768 {
        return Some(json!({"kind":"task.resync_required"}));
    }
    Some(msg)
}

pub struct Subscription {
    rt: Arc<Runtime>,
    session: Session,
    view: String,
    rx: broadcast::Receiver<Value>,
    revision: u64,
}
impl Subscription {
    pub fn open(
        state: &AppState,
        session: Session,
        request: &Value,
    ) -> Result<(Self, Value), AppError> {
        #[cfg(windows)]
        if !crate::capabilities::can_read_tasks(state, session.user.id) {
            return Err(stale());
        }
        if request["protocolVersion"] != 1 {
            return Err(stale());
        }
        let id = request["threadId"].as_str().ok_or_else(stale)?;
        let view = request["attachment"].as_str().ok_or_else(stale)?;
        let rt = state.codex.registry.bound(&session, id, view)?;
        let (rx, revision) = {
            let s = rt.snapshot.lock().unwrap();
            (rt.events.subscribe(), s.sequence)
        };
        let kind = if request["revision"].as_u64() == Some(revision) {
            "task.snapshot"
        } else {
            "task.resync_required"
        };
        let ack = json!({"kind":kind,"revision":revision,"threadId":id});
        Ok((
            Self {
                rt,
                session,
                view: view.into(),
                rx,
                revision,
            },
            ack,
        ))
    }
    pub fn valid(&self) -> bool {
        self.rt.verify(&self.session, &self.view).is_ok()
    }
    pub fn invalid(&self) -> Value {
        json!({"kind":"task.invalidated","threadId":self.rt.thread})
    }
    pub async fn next(&mut self) -> Value {
        if !self.valid() {
            return self.invalid();
        }
        let frame = self.rx.recv().await;
        if !self.valid() {
            return self.invalid();
        }
        if let Ok(frame) = frame {
            if frame["threadId"] == self.rt.thread
                && frame["revision"].as_u64() == Some(self.revision + 1)
            {
                self.revision += 1;
                return frame;
            }
        }
        json!({"kind":"task.resync_required","threadId":self.rt.thread})
    }
}

#[test]
fn reasoning_events_allow_only_display_summary() {
    let mut packet = json!({"method":"item/reasoning/summaryTextDelta","params":{
        "turnId":"t","itemId":"r","delta":"检查配置","summaryIndex":1,"content":"private"}});
    assert_eq!(
        project(&packet).unwrap(),
        json!({"kind":"task.summary.delta",
        "turnId":"t","itemId":"r","delta":"检查配置","summaryIndex":1})
    );
    packet["method"] = json!("item/reasoning/textDelta");
    assert!(project(&packet).is_none());
}
