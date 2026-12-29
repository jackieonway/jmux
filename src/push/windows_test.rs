//! 临时端点、真实 Web Push 封装与测试进程内的接收桩。
use super::*;
use crate::auth::Session;
use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::Request,
};
use p256::elliptic_curve::sec1::ToEncodedPoint;
use std::net::SocketAddr;
use tower::ServiceExt;

struct Device {
    state: Arc<AppState>,
    token: String,
    session: Session,
    key: p256::SecretKey,
    endpoint: &'static str,
}
impl Device {
    fn new(state: Arc<AppState>, device: &str) -> Self {
        let owner = state.db.ensure_owner_user();
        let (code, _, _) = state.db.create_pairing_token(60_000);
        state
            .db
            .consume_pairing_token_and_create_credential(
                &code,
                device,
                b"fixture",
                0,
                "fixture",
                &[],
            )
            .unwrap();
        let token = crate::auth::generate_token(&state, &owner, Some(device.into()));
        let session = crate::auth::get_authenticated_session(&state, &token).unwrap();
        state.push_stub.lock().unwrap().status = Some(reqwest::StatusCode::CREATED);
        Self {
            state,
            token,
            session,
            key: p256::SecretKey::random(&mut rand::rngs::OsRng),
            endpoint: "https://web.push.apple.com/fixture",
        }
    }
    async fn api(&self, path: &str, body: Value, status: u16) -> Value {
        let mut req = Request::builder()
            .method(if body.is_null() {
                "GET"
            } else if path == "notification-preferences" {
                "PUT"
            } else {
                "POST"
            })
            .uri(format!("/api/settings/{path}"))
            .header("host", "127.0.0.1")
            .header("origin", "https://jmux.example.org")
            .header("cookie", format!("jmux_auth={}", self.token))
            .header("x-jmux-boot", &self.state.boot_id)
            .header("x-jmux-assets", crate::asset_revision())
            .header("x-jmux-protocol", "2")
            .body(if body.is_null() {
                Body::empty()
            } else {
                Body::from(body.to_string())
            })
            .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 12345))));
        let response = crate::build_router(self.state.clone())
            .oneshot(req)
            .await
            .unwrap();
        assert_eq!(response.status(), status, "{path}");
        serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap()
    }
    async fn subscribe(&self) {
        assert!(self.api("push/vapid-public-key", Value::Null, 200).await["publicKey"].is_string());
        let sub = json!({"endpoint":self.endpoint,"keys":{"auth":b64url_encode(&[3;16]),"p256dh":b64url_encode(self.key.public_key().to_encoded_point(false).as_bytes())}});
        assert_eq!(
            self.api("push/subscribe", sub, 200).await["device"]["registered"],
            true
        );
        assert_eq!(
            self.api("notification-preferences", Value::Null, 200).await["delivery"]["registered"],
            true
        );
    }
    async fn take(&self) -> Value {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(req) = self.state.push_stub.lock().unwrap().requests.pop() {
                    assert_eq!(req.url().as_str(), self.endpoint);
                    assert!(req.headers()["Authorization"]
                        .to_str()
                        .unwrap()
                        .starts_with("vapid t="));
                    let raw = web_push_native::decrypt(
                        req.body().unwrap().as_bytes().unwrap().to_vec(),
                        &self.key,
                        &[3; 16].into(),
                    )
                    .unwrap();
                    return serde_json::from_slice(&raw).unwrap();
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("推送桩未收到请求")
    }
    async fn empty(&self) {
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(self.state.push_stub.lock().unwrap().requests.is_empty());
    }
}

pub(crate) async fn claude_contract(state: Arc<AppState>, id: &str, append: &impl Fn(Value)) {
    let d = Device::new(state.clone(), "push-device");
    let user = d.session.user.id;
    let target = json!({"endpoint":d.endpoint});
    d.api(
        "push/subscribe",
        json!({"endpoint":"https://localhost/blocked"}),
        400,
    )
    .await;
    d.subscribe().await;
    let other = Device::new(state.clone(), "other-device");
    other.api("push/test", target.clone(), 400).await;
    other.api("push/unsubscribe", target.clone(), 200).await;
    assert!(state
        .db
        .has_push_device(user, Some("push-device"), d.session.version));
    assert_eq!(d.api("push/test", target.clone(), 200).await["sent"], 1);
    assert_eq!(d.take().await, json!({"kind":"test"}));
    let mut previous = ClaudeOffsets::new();
    let finish = |key: &str, reason: &str, side: bool| {
        append(
            json!({"type":"assistant","uuid":uuid::Uuid::new_v4().to_string(),"isSidechain":side,"message":{"id":key,"stop_reason":reason,"content":"private"}}),
        )
    };
    finish("old", "end_turn", false);
    assert!(claude_changes(&state, &mut previous).is_empty());
    finish("tool", "tool_use", false);
    finish("side", "end_turn", true);
    finish("old", "end_turn", false);
    assert!(claude_changes(&state, &mut previous).is_empty());
    finish("new", "end_turn", false);
    let events = claude_changes(&state, &mut previous);
    assert_eq!(events, vec![(user, id.to_owned())]);
    for (owner, session) in events {
        completed(state.clone(), owner, "dedicated", &session);
    }
    let event = json!({"kind":"dedicated","id":id});
    assert_eq!(d.take().await, event);
    finish("new", "end_turn", false);
    assert!(claude_changes(&state, &mut previous).is_empty());
    d.api(
        "notification-preferences",
        json!({"events":{"stop":false}}),
        200,
    )
    .await;
    finish("paused", "end_turn", false);
    assert!(claude_changes(&state, &mut previous).is_empty());
    completed(state.clone(), user, "dedicated", id);
    d.empty().await;
    d.api(
        "notification-preferences",
        json!({"events":{"stop":true}}),
        200,
    )
    .await;
    assert!(claude_changes(&state, &mut previous).is_empty());
    d.api("push/unsubscribe", target, 200).await;
    assert!(!deliver(&state, user, d.endpoint, &event).await);
    d.subscribe().await;
    for status in [reqwest::StatusCode::GONE, reqwest::StatusCode::NOT_FOUND] {
        state.push_stub.lock().unwrap().status = Some(status);
        assert!(!deliver(&state, user, d.endpoint, &event).await);
        assert_eq!(d.take().await, event);
        assert!(!deliver(&state, user, d.endpoint, &event).await);
        d.subscribe().await;
    }
    state.db.revoke_credential("push-device").unwrap();
    assert!(!deliver(&state, user, d.endpoint, &event).await);
    d.empty().await;
}

#[tokio::test]
#[ignore = "tests/windows_notifications.py 运行独立 App Server、TUI 和回环模型桩"]
async fn codex_contract() {
    use crate::codex::{runtime::StartTask, CodexTasks};
    let (mut state, db) = crate::tests::test_state();
    let app = Arc::get_mut(&mut state).unwrap();
    app.boot_config.public_origin = Some("https://jmux.example.org".into());
    app.codex = CodexTasks::new();
    assert_eq!(
        app.codex.socket_path,
        std::path::PathBuf::from(std::env::var_os("JMUX_TEST_CODEX_SOCKET").unwrap())
    );
    let d = Device::new(state.clone(), "push-device");
    d.subscribe().await;
    let external = std::env::var("JMUX_TEST_CODEX_THREAD").unwrap();
    let previous = state
        .codex
        .snapshot_for(&d.session, &external, None)
        .await
        .unwrap();
    assert!(previous["activeTurnId"].is_null());
    d.empty().await;
    let root = crate::config::workspace_home();
    let created = state
        .codex
        .registry
        .start_task(
            &state,
            &d.session,
            StartTask {
                cwd: root.to_str().unwrap(),
                prompt: "fixture-complete",
                skill_ids: &[],
                name: "fixture",
                permission: "restricted",
                model: "",
                effort: "",
            },
        )
        .await
        .unwrap();
    let id = created["id"].as_str().unwrap();
    let event = json!({"kind":"codex-task","id":id});
    assert_eq!(d.take().await, event);
    let current = state
        .codex
        .snapshot_for(&d.session, id, None)
        .await
        .unwrap();
    let turn = current["lastStoredTurnId"].as_str().unwrap();
    assert!(current["activeTurnId"].is_null());
    crate::codex::runtime::replay_completions(&state, d.session.user.id, id, turn).await;
    d.empty().await;
    assert!(state
        .db
        .logout_device(d.session.user.id, Some("push-device")));
    assert!(!deliver(&state, d.session.user.id, d.endpoint, &event).await);
    d.empty().await;
    drop((state, d));
    std::fs::remove_dir_all(db).unwrap();
}
