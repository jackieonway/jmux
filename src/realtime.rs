//! Collect only while subscribed. The watch channel holds one complete state, never a partial delta.
use crate::{tmux, util::now_ms};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Mutex,
    time::Duration,
};
use tokio::sync::watch;
type Rows = BTreeMap<String, Value>;
#[derive(Default)]
pub struct Hub(Mutex<HashMap<String, watch::Receiver<Option<Value>>>>);
impl Hub {
    fn subscribe(
        &self,
        key: String,
        target: Option<tmux::VerifiedTmuxTarget>,
    ) -> watch::Receiver<Option<Value>> {
        let mut all = self.0.lock().unwrap();
        all.retain(|_, v| v.has_changed().is_ok());
        if let Some(rx) = all.get(&key) {
            let mut rx = rx.clone();
            rx.mark_changed();
            return rx;
        }
        let (tx, rx) = watch::channel(None);
        all.insert(key, rx.clone());
        tokio::spawn(async move {
            loop {
                if tx.receiver_count() <= 1 {
                    break;
                }
                let sample = if let Some(t) = &target {
                    if tmux::revalidate(t).await.is_err() {
                        break;
                    }
                    let Ok(output) = tmux::capture_tmux_pane(t).await else {
                        break;
                    };
                    if output.len() > 200 * 1024 {
                        break;
                    }
                    json!({"outputHash":format!("{:x}",Sha256::digest(output.as_bytes())),"output":output})
                } else {
                    let data = tmux::discover_sessions().await;
                    if !data.ok {
                        Value::Null
                    } else {
                        let mut rows = Rows::new();
                        for item in data
                            .sessions
                            .iter()
                            .filter(|s| s.agent_pid.is_some() && !s.connection_issue)
                        {
                            let key = tmux::jmux_session_id(&item.tmux);
                            let modified = item
                                .transcript_path
                                .as_ref()
                                .and_then(|p| std::fs::metadata(p).ok())
                                .map(|m| m.len());
                            rows.insert(key.clone(),json!({"key":key,"lane":"external","provider":item.kind,"tmux":item.tmux,"alias":item.alias,"transcriptSize":modified,
                                "process":{"pid":item.agent_pid,"startedAtMs":item.started_at_ms}}));
                        }
                        json!(rows)
                    }
                };
                if tx.send(Some(sample)).is_err() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(400)).await;
            }
        });
        rx
    }
}
#[derive(Default)]
pub struct Feed {
    source: Option<watch::Receiver<Option<Value>>>,
    id: String,
    key: String,
    revision: u64,
    previous: Option<Value>,
}
impl Feed {
    pub fn active(&self) -> bool {
        self.source.is_some()
    }
    pub async fn subscribe(&mut self, hub: &Hub, pane: bool, data: &Value) -> Option<Value> {
        let invalid = || Some(json!({"kind":"protocol_error","code":"INVALID_SUBSCRIPTION"}));
        if data["protocolVersion"] != 1 {
            return invalid();
        }
        let target = if pane {
            if data["lane"] != "external" {
                return invalid();
            }
            let Ok(t) =
                tmux::assert_fresh_external_tmux_target(data.get("tmux"), data.get("process"))
                    .await
            else {
                return Some(json!({"kind":"pane.invalidated","reason":"target_changed"}));
            };
            Some(t)
        } else {
            if data.get("lanes").is_some_and(|v| v != &json!(["external"])) {
                return invalid();
            }
            None
        };
        self.key = target
            .as_ref()
            .map(|t| {
                format!(
                    "{}:{}:{}",
                    tmux::jmux_session_id(&t.tmux),
                    t.process.pid,
                    t.process.started_at_ms
                )
            })
            .unwrap_or_default();
        self.source = Some(hub.subscribe(self.key.clone(), target));
        self.id = uuid::Uuid::new_v4().to_string();
        self.previous = None;
        self.revision = 0;
        None
    }
    pub async fn next(&mut self) -> Option<Value> {
        let rx = self.source.as_mut()?;
        if rx.changed().await.is_err() {
            self.source = None;
            return Some(
                json!({"kind":"pane.invalidated","subscriptionId":self.id,"key":self.key,"reason":"target_changed"}),
            );
        }
        let current = rx.borrow_and_update().clone()?;
        if self.key.is_empty() {
            return self.discovery(current);
        }
        if self.previous.as_ref() == Some(&current) {
            return None;
        }
        let kind = if self.previous.is_none() {
            "pane.attached"
        } else {
            "pane.output"
        };
        self.previous = Some(current.clone());
        Some(
            json!({"kind":kind,"key":self.key,"lane":"external","capturedAtMs":now_ms(),"subscriptionId":self.id,"output":current["output"],"outputHash":current["outputHash"]}),
        )
    }
    fn discovery(&mut self, current: Value) -> Option<Value> {
        let Some(rows) = current.as_object() else {
            return Some(
                json!({"kind":"discovery.resync_required","reason":"discovery_unavailable"}),
            );
        };
        let mut msg = json!({"epoch":self.id,"takenAtMs":now_ms(),"health":"ok"});
        if let Some(old) = self.previous.as_ref().and_then(Value::as_object) {
            let mut changes = Vec::new();
            for (k, row) in rows {
                match old.get(k) {
                    None => changes.push(json!({"op":"added","row":row})),
                    Some(v) if v != row => {
                        changes.push(json!({"op":"updated","key":k,"patch":row}))
                    }
                    _ => {}
                }
            }
            for k in old.keys().filter(|k| !rows.contains_key(*k)) {
                changes.push(json!({"op":"removed","key":k,"reason":"confirmed_gone"}));
            }
            if changes.is_empty() {
                msg["kind"] = json!("discovery.heartbeat");
            } else {
                msg["kind"] = json!("discovery.delta");
                msg["prevRevision"] = json!(self.revision);
                msg["changes"] = json!(changes);
                self.revision += 1;
            }
        } else {
            msg["kind"] = json!("discovery.snapshot");
            msg["rows"] = json!(rows.values().collect::<Vec<_>>());
        }
        msg["revision"] = json!(self.revision);
        self.previous = Some(current);
        Some(msg)
    }
}
#[test]
fn snapshot_delta_and_unknown() {
    let mut feed = Feed::default();
    let initial = json!({"a":{"key":"a"}});
    assert_eq!(
        feed.discovery(initial.clone()).unwrap()["kind"],
        "discovery.snapshot"
    );
    assert_eq!(
        feed.discovery(Value::Null).unwrap()["kind"],
        "discovery.resync_required"
    );
    assert_eq!(
        feed.discovery(initial).unwrap()["kind"],
        "discovery.heartbeat"
    );
    let change = feed.discovery(json!({"b":{"key":"b"}})).unwrap();
    assert_eq!(change["prevRevision"], 0);
    assert_eq!(change["revision"], 1);
    assert_eq!(change["changes"].as_array().unwrap().len(), 2);
}
