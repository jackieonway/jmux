use super::{catalog, transport, AppState, Arc, Value};
use crate::codex::quota::{latest_codex_event, snapshot, MAX_DAYS, MAX_FILES};
use serde_json::json;
use std::process::Stdio;

async fn read(guid: &str) -> Option<Value> {
    let output = transport::wsl_command(guid, r#"exec /usr/bin/python3 -I -S -c "$1" "$2" "$3""#)
        .ok()?
        .arg(include_str!("wsl_quota.py"))
        .arg(MAX_DAYS.to_string())
        .arg(MAX_FILES.to_string())
        .stdin(Stdio::null())
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let events = std::str::from_utf8(&output.stdout)
        .ok()?
        .lines()
        .filter_map(latest_codex_event)
        .collect();
    let mut sample = snapshot(events);
    sample["source"] = json!("rollout");
    Some(sample)
}

pub(crate) async fn wsl_quotas(state: &Arc<AppState>) -> Vec<Value> {
    let Ok(list) = catalog::authorized(state).await else {
        return vec![];
    };
    let targets: Vec<_> = list
        .iter()
        .filter_map(|p| {
            let catalog::Host::Wsl { guid, .. } = p.host.as_ref()? else {
                return None;
            };
            let name = p.desktop_host.as_deref()?.strip_prefix("remote-wsl:")?;
            p.account.then_some((&p.id, name, guid))
        })
        .collect();
    if targets.is_empty() {
        return vec![];
    }
    let running = transport::running_wsl().await;
    let mut samples = Vec::new();
    for (id, name, guid) in targets {
        if !running.lines().any(|line| line == name) {
            continue;
        }
        if let Some(mut q) = read(guid).await {
            q["distribution"] = json!(name);
            samples.push((id, q));
        }
    }
    if samples.is_empty() {
        return vec![];
    }
    let Ok(current) = catalog::authorized(state).await else {
        return vec![];
    };
    samples
        .into_iter()
        .filter_map(|(id, q)| {
            current
                .iter()
                .any(|p| p.account && &p.id == id)
                .then_some(q)
        })
        .collect()
}
