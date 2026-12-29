//! Web Push. Only a generic event and a navigation target leave the host.
use crate::{
    state::AppState,
    util::{b64url_decode, b64url_encode, now_ms},
};
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use reqwest::{Client, Url};
use serde_json::{json, Value};
use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};

// Subscription URLs are supplied by browsers, not trusted server configuration.
pub fn endpoint(raw: &str) -> Option<Url> {
    if raw.len() > 2048 || raw.chars().any(char::is_whitespace) {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    let host = url.host_str()?;
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.path() == "/"
        || !(matches!(
            host,
            "fcm.googleapis.com"
                | "web.push.apple.com"
                | "updates.push.services.mozilla.com"
                | "push.services.mozilla.com"
        ) || host.ends_with(".notify.windows.com")
            || host.ends_with(".push.apple.com"))
    {
        return None;
    }
    Some(url)
}

pub fn keys(public: &str, secret: &str) -> Option<(p256::PublicKey, web_push_native::Auth)> {
    if public.len() != 87 || secret.len() != 22 {
        return None;
    }
    let public = p256::PublicKey::from_sec1_bytes(&b64url_decode(public).ok()?).ok()?;
    let secret: [u8; 16] = b64url_decode(secret).ok()?.try_into().ok()?;
    Some((public, secret.into()))
}

fn authorization(url: &Url, subject: &str, public: &str, private: &str) -> Option<String> {
    let key = SigningKey::from_slice(&b64url_decode(private).ok()?).ok()?;
    let header = b64url_encode(br#"{"typ":"JWT","alg":"ES256"}"#);
    let claims =
        json!({"aud":url.origin().ascii_serialization(),"exp":now_ms()/1000+3600,"sub":subject});
    let token = format!("{header}.{}", b64url_encode(claims.to_string().as_bytes()));
    let sig: Signature = key.try_sign(token.as_bytes()).ok()?;
    Some(format!(
        "vapid t={token}.{}, k={public}",
        b64url_encode(&sig.to_bytes())
    ))
}

fn request(
    state: &AppState,
    user: i64,
    raw: &str,
    event: &Value,
) -> Option<reqwest::RequestBuilder> {
    static CLIENT: LazyLock<Option<Client>> = LazyLock::new(|| {
        Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()
            .ok()
    });
    let url = endpoint(raw)?;
    let (key, auth) = state.db.push_keys(user, raw)?;
    let (key, auth) = keys(&key, &auth)?;
    let (public, private) = state.db.get_vapid_keys();
    let authorization = authorization(
        &url,
        state.boot_config.public_origin.as_deref()?,
        &public,
        &private,
    )?;
    let payload = web_push_native::encrypt(event.to_string().into_bytes(), &key, &auth).ok()?;
    Some(
        CLIENT
            .as_ref()?
            .post(url)
            .header("Authorization", authorization)
            .header("TTL", "3600")
            .header("Urgency", "high")
            .header("Content-Encoding", "aes128gcm")
            .header("Content-Type", "application/octet-stream")
            .body(payload),
    )
}

#[cfg(test)]
#[derive(Default)]
pub(crate) struct Stub {
    pub status: Option<reqwest::StatusCode>,
    pub requests: Vec<reqwest::Request>,
}

pub async fn deliver(state: &AppState, user: i64, raw: &str, event: &Value) -> bool {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(8);
    let Ok(_slot) = SLOTS.acquire().await else {
        return false;
    };
    if event["kind"] != "test" && !enabled(state, user) {
        return false;
    }
    let Some(request) = request(state, user, raw, event) else {
        return false;
    };
    #[cfg(not(test))]
    let status = match request.send().await {
        Ok(result) => result.status(),
        Err(_) => return false,
    };
    // 单元与路由测试只构造加密请求，禁止触达真实推送网关。
    #[cfg(test)]
    let status = {
        let mut stub = state.push_stub.lock().unwrap();
        let Some(status) = stub.status else {
            return false;
        };
        stub.requests.push(request.build().unwrap());
        status
    };
    if matches!(status.as_u16(), 404 | 410) {
        state.db.delete_push_subscription_for_user(user, raw);
    }
    status.is_success()
}

fn enabled(state: &AppState, user: i64) -> bool {
    if !crate::capabilities::Capability::Preferences.enabled()
        || state.db.completion_global_paused(user)
    {
        return false;
    }
    let prefs = state.db.get_preferences(user);
    prefs["channels"]["webPush"] == true && prefs["events"]["stop"] == true
}

/// 缓存随服务实例存活，避免控制连接重建后重复提醒。
pub fn codex_completed(state: Arc<AppState>, user: i64, id: &str, turn: &str) {
    if turn.is_empty() || turn.len() > 256 || id.len() > 160 {
        return;
    }
    {
        let mut recent = state.recent_codex_turns.lock().unwrap();
        let key = (user, id.to_string(), turn.to_string());
        if recent.contains(&key) {
            return;
        }
        if recent.len() >= 4096 {
            recent.pop_front();
        }
        recent.push_back(key);
    }
    completed(state, user, "codex-task", id);
}

pub fn completed(state: Arc<AppState>, user: i64, kind: &str, id: &str) {
    let event = json!({"kind":kind,"id":id});
    tokio::spawn(async move {
        if !enabled(&state, user) {
            return;
        }
        let endpoints = state.db.push_subscription_endpoints(user);
        futures_util::future::join_all(
            endpoints
                .iter()
                .map(|raw| deliver(&state, user, raw, &event)),
        )
        .await;
    });
}

#[cfg(target_os = "linux")]
fn claude_end(path: &std::path::Path, after: u64) -> Option<(u64, bool)> {
    use std::{
        io::{Read, Seek, SeekFrom},
        os::unix::fs::MetadataExt,
    };
    let mut file = crate::workspace::pinned(path, false, Some(".claude")).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.nlink() != 1 {
        return None;
    }
    if after >= meta.len() {
        return Some((meta.len(), false));
    }
    let start = after.max(meta.len().saturating_sub(512 * 1024));
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    file.take(meta.len() - start).read_to_end(&mut buf).ok()?;
    let end = buf.iter().rposition(|b| *b == b'\n')?;
    let done = buf[..end]
        .split(|b| *b == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .any(|v| {
            v["type"] == "assistant"
                && v["isSidechain"] != true
                && matches!(
                    v["message"]["stop_reason"].as_str(),
                    Some("end_turn" | "stop_sequence" | "max_tokens")
                )
        });
    Some((start + end as u64 + 1, done))
}

/// Use only process-bound transcripts. Never infer a Claude session from a directory alone.
#[cfg(target_os = "linux")]
pub async fn watch_claude(state: Arc<AppState>) {
    use std::collections::HashMap;
    let mut offsets = HashMap::new();
    let mut timer = tokio::time::interval(Duration::from_secs(4));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        timer.tick().await;
        let users: Vec<_> = state
            .db
            .push_users()
            .into_iter()
            .filter(|u| enabled(&state, *u))
            .collect();
        if users.is_empty() {
            offsets.clear();
            continue;
        }
        let host = crate::tmux::discover_sessions().await;
        let mut next = HashMap::new();
        for user in users {
            let mut tracked = Vec::new();
            for meta in crate::dedicated::list(&state, user) {
                if let Ok(path) = crate::dedicated::transcript_path(&meta) {
                    tracked.push((
                        "dedicated",
                        meta["id"].as_str().unwrap_or_default().to_owned(),
                        path,
                    ));
                }
            }
            for pane in &host.sessions {
                if pane.kind == "claude" && pane.binding_verified && !pane.connection_issue {
                    if let Some(path) = &pane.transcript_path {
                        tracked.push((
                            "session",
                            crate::tmux::jmux_session_id(&pane.tmux),
                            path.into(),
                        ));
                    }
                }
            }
            for (kind, id, path) in tracked {
                let key = (user, path);
                // First observation records the current file size; do not replay historical turns.
                let offset = offsets.get(&key).copied().unwrap_or(u64::MAX);
                let (pos, done) = claude_end(&key.1, offset)
                    .unwrap_or((if offset == u64::MAX { 0 } else { offset }, false));
                if next.insert(key, pos).is_none() && done {
                    completed(state.clone(), user, kind, &id);
                }
            }
        }
        offsets = next;
    }
}

#[cfg(windows)]
type ClaudeOffsets =
    std::collections::HashMap<(i64, String), Arc<std::collections::HashSet<String>>>;

#[cfg(windows)]
fn claude_changes(state: &AppState, previous: &mut ClaudeOffsets) -> Vec<(i64, String)> {
    let mut next = ClaudeOffsets::new();
    let mut changed = Vec::new();
    if crate::capabilities::Capability::Terminal.enabled() {
        for user in state
            .db
            .push_users()
            .into_iter()
            .filter(|u| enabled(state, *u))
        {
            for row in state.terminals.list(user) {
                if row["provider"] != "claude" {
                    continue;
                }
                let Some(id) = row["id"].as_str() else {
                    continue;
                };
                let Some(current) = state.terminals.finished_turns(user, id) else {
                    continue;
                };
                let key = (user, id.to_owned());
                // 首次观察或恢复偏好时建立基线，不重放暂停期间的记录。
                if let Some(last) = previous.get(&key) {
                    if !Arc::ptr_eq(last, &current) && current.difference(last).next().is_some() {
                        changed.push(key.clone());
                    }
                }
                next.insert(key, current);
            }
        }
    }
    *previous = next;
    changed
}

#[cfg(windows)]
pub async fn watch_claude(state: Arc<AppState>) {
    let mut previous = ClaudeOffsets::new();
    let mut timer = tokio::time::interval(Duration::from_secs(4));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        timer.tick().await;
        let server = state.clone();
        let Ok((next, changes)) = tokio::task::spawn_blocking(move || {
            let changes = claude_changes(&server, &mut previous);
            (previous, changes)
        })
        .await
        else {
            return;
        };
        previous = next;
        for (user, id) in changes {
            completed(state.clone(), user, "dedicated", &id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::elliptic_curve::sec1::ToEncodedPoint;
    #[test]
    fn push_request_is_encrypted_and_account_scoped() {
        for bad in [
            "https://localhost/a",
            "http://web.push.apple.com/a",
            "https://fcm.googleapis.com@localhost/x",
            "https://fcm.googleapis.com.example.org/a",
            "https://fcm.googleapis.com:8080/a",
        ] {
            assert!(endpoint(bad).is_none());
        }
        let (mut state, dir) = crate::tests::test_state();
        Arc::get_mut(&mut state).unwrap().boot_config.public_origin =
            Some("https://jmux.example.org".into());
        let user = state.db.ensure_owner_user().id;
        let (code, _, _) = state.db.create_pairing_token(30000);
        state
            .db
            .consume_pairing_token_and_create_credential(&code, "device", b"key", 0, "test", &[])
            .unwrap();
        let raw = "https://web.push.apple.com/abc";
        let secret = p256::SecretKey::random(&mut rand::rngs::OsRng);
        let auth = [3u8; 16];
        state
            .db
            .create_push_subscription(
                user,
                Some("device"),
                state.db.session_version(user, Some("device")).unwrap(),
                raw,
                &b64url_encode(secret.public_key().to_encoded_point(false).as_bytes()),
                &b64url_encode(&auth),
            )
            .unwrap();
        let event = json!({"kind":"test"});
        assert!(request(&state, user + 1, raw, &event).is_none());
        let req = request(&state, user, raw, &event).unwrap().build().unwrap();
        assert!(req.headers()["Authorization"]
            .to_str()
            .unwrap()
            .starts_with("vapid t="));
        let decrypted = web_push_native::decrypt(
            req.body().unwrap().as_bytes().unwrap().to_vec(),
            &secret,
            &auth.into(),
        )
        .unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&decrypted).unwrap(), event);
        assert!(!enabled(&state, user));
        state.db.set_web_push_consent(user, true, true);
        state
            .db
            .merge_preferences(user, &json!({"channels":{"webPush":true}}));
        assert!(enabled(&state, user));
        state
            .db
            .merge_preferences(user, &json!({"events":{"stop":false}}));
        assert!(!enabled(&state, user));
        assert!(state.db.logout_device(user, Some("device")));
        assert!(request(&state, user, raw, &event).is_none());
        state.db.revoke_credential("device").unwrap();
        assert!(state.db.push_subscription_endpoints(user).is_empty());
        drop(state);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn claude_notifies_only_on_new_finished_turns() {
        use std::io::Write;
        let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let mut f = std::fs::File::create(&path).unwrap();
        let done = json!({"type":"assistant","message":{"stop_reason":"end_turn"}});
        writeln!(f, "{done}").unwrap();
        let (start, notify) = claude_end(&path, u64::MAX).unwrap();
        assert!(!notify);
        writeln!(
            f,
            "{}",
            json!({"type":"assistant","message":{"stop_reason":"tool_use"}})
        )
        .unwrap();
        assert!(!claude_end(&path, start).unwrap().1);
        writeln!(f, "{done}").unwrap();
        let (end, notify) = claude_end(&path, start).unwrap();
        assert!(notify);
        assert!(!claude_end(&path, end).unwrap().1);
        std::fs::remove_file(path).unwrap();
    }
}

#[cfg(all(windows, test))]
#[path = "push/windows_test.rs"]
pub(crate) mod windows_test;
