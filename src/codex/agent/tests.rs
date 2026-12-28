#![cfg(unix)]

use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::Request,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
};
use tokio::net::{UnixListener, UnixStream};
use tokio_tungstenite::tungstenite::Message;
use tower::ServiceExt;

const PARENT: &str = "10000000-0000-4000-8000-000000000001";
const CHILD: &str = "10000000-0000-4000-8000-000000000002";
const OTHER: &str = "10000000-0000-4000-8000-000000000003";
const OUTSIDE: &str = "10000000-0000-4000-8000-000000000004";

#[derive(Default)]
struct Fixture {
    calls: Vec<(usize, String, Value)>,
    running: bool,
}

impl Fixture {
    fn reply(&mut self, connection: usize, method: &str, params: &Value) -> Value {
        self.calls
            .push((connection, method.to_owned(), params.clone()));
        let id = params["threadId"].as_str().unwrap_or_default();
        match method {
            "initialize" => json!({}),
            "thread/list" => {
                assert_eq!(params["currentAccountOnly"], true);
                // 父会话在当前账号下可见。子线程只能通过父子关系授权。
                if params["includedThreadIds"] == json!([PARENT]) {
                    json!({"data":[{"id":PARENT,"cwd":"/work","status":{"type":"notLoaded"},"historyMode":"paginated"}]})
                } else {
                    json!({"data":[]})
                }
            }
            "thread/loaded/list" => json!({"data":[]}),
            "thread/read" | "thread/resume" => {
                assert!(matches!(id, CHILD | OTHER | OUTSIDE));
                let parent = if id == OTHER { OUTSIDE } else { PARENT };
                let cwd = if id == OUTSIDE { "/different" } else { "/work" };
                json!({"thread":{"id":id,"cwd":cwd,"parentThreadId":parent,
                    "source":{"subAgent":{"thread_spawn":{"parent_thread_id":parent}}},
                    "status":{"type":if self.running {"active"} else {"idle"}},
                    "historyMode":"paginated"}})
            }
            "thread/turns/list" if id == PARENT => json!({"data":[]}),
            "thread/turns/list" if id == CHILD => {
                if self.running {
                    json!({"data":[{"id":"child-turn","status":"inProgress"}]})
                } else {
                    json!({"data":[{"id":"previous","status":"completed"}]})
                }
            }
            "thread/items/list" if id == CHILD => {
                json!({"data":[{"turnId":"previous","item":{"id":"a","type":"agentMessage","text":"子线程记录","private":"secret"}}]})
            }
            "turn/start" => {
                assert_eq!(id, CHILD);
                assert!(!self.running);
                assert_eq!(params["input"][0]["text"], "新一轮");
                self.running = true;
                json!({"turn":{"id":"child-turn"}})
            }
            "turn/steer" => {
                assert_eq!(id, CHILD);
                assert!(self.running);
                assert_eq!(params["expectedTurnId"], "child-turn");
                assert_eq!(params["input"][0]["text"], "补充");
                json!({})
            }
            "turn/interrupt" => {
                assert_eq!(id, CHILD);
                assert!(self.running);
                assert_eq!(params["turnId"], "child-turn");
                self.running = false;
                json!({})
            }
            _ => panic!("unexpected RPC {method}"),
        }
    }
}

async fn respond(stream: UnixStream, connection: usize, fixture: Arc<Mutex<Fixture>>) {
    let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
    while let Some(Ok(Message::Text(text))) = ws.next().await {
        let req: Value = serde_json::from_str(&text).unwrap();
        let method = req["method"].as_str().unwrap();
        if method == "initialized" {
            continue;
        }
        let result = fixture
            .lock()
            .unwrap()
            .reply(connection, method, &req["params"]);
        ws.send(Message::text(
            json!({"id":req["id"],"result":result}).to_string(),
        ))
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn child_task_control() {
    // 仅在测试子进程中开启任务写入，套接字、数据库和 HOME 均隔离。
    if std::env::var_os("JMUX_TEST_AGENT_CONTROL").is_none() {
        let home = std::env::temp_dir().join(format!("jmux-agent-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&home).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "codex::agent::tests::child_task_control",
                "--nocapture",
            ])
            .env("JMUX_TEST_AGENT_CONTROL", "1")
            .env("JMUX_TASK_WRITE", "1")
            .env("JMUX_READ_ONLY", "0")
            .env("HOME", &home)
            .env("CODEX_HOME", home.join(".codex"))
            .status()
            .unwrap();
        std::fs::remove_dir_all(home).unwrap();
        assert!(status.success());
        return;
    }
    let (state, dir) = crate::tests::test_state();
    let listener = UnixListener::bind(&state.codex.socket_path).unwrap();
    let fixture = Arc::new(Mutex::new(Fixture::default()));
    let shared = fixture.clone();
    let service = tokio::spawn(async move {
        for connection in 0..2 {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::spawn(respond(stream, connection, shared.clone()));
        }
    });

    let token = crate::auth::generate_token(&state, &state.db.ensure_owner_user(), None);
    let session = crate::auth::get_authenticated_session(&state, &token).unwrap();
    let app = crate::build_router(state.clone());
    let api = |path: &str, header: Option<&str>, body: Value, expected: u16| {
        let mut req = Request::builder()
            .method(if body.is_null() { "GET" } else { "POST" })
            .uri(format!("/api/jmux/codex-tasks/{path}"))
            .header("host", "127.0.0.1")
            .header("origin", "http://127.0.0.1")
            .header("content-type", "application/json")
            .header("x-jmux-boot", &state.boot_id)
            .header("x-jmux-assets", crate::asset_revision())
            .header(
                "x-jmux-protocol",
                crate::config::PROTOCOL_VERSION.to_string(),
            )
            .header("cookie", format!("jmux_auth={token}"));
        if let Some(value) = header {
            req = req.header("x-jmux-view", value);
        }
        let mut req = req
            .body(if body.is_null() {
                Body::empty()
            } else {
                Body::from(body.to_string())
            })
            .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 12345))));
        let router = app.clone();
        async move {
            let response = router.oneshot(req).await.unwrap();
            let status = response.status();
            let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
            let page = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
            assert_eq!(status, expected, "{page}");
            page
        }
    };
    let parent = api(PARENT, None, Value::Null, 200).await;
    let parent_view = parent["attachment"].as_str().unwrap();
    let link = format!("{PARENT}/agent?child={CHILD}");
    api(&link, None, Value::Null, 400).await;
    api(&link, Some("expired"), Value::Null, 409).await;
    api(
        &format!("{OTHER}/agent?child={CHILD}"),
        Some(parent_view),
        Value::Null,
        409,
    )
    .await;
    for invalid in [PARENT, OTHER, OUTSIDE] {
        api(
            &format!("{PARENT}/agent?child={invalid}"),
            Some(parent_view),
            Value::Null,
            404,
        )
        .await;
    }
    let opened = api(&link, Some(parent_view), Value::Null, 200).await;
    assert_eq!(opened["id"], CHILD);
    let snapshot = api(CHILD, None, Value::Null, 200).await;
    assert_eq!(snapshot["id"], CHILD);
    assert_eq!(snapshot["actions"], json!(["send"]));
    assert_eq!(snapshot["messages"][0]["text"], "子线程记录");
    assert!(!snapshot.to_string().contains("secret"));
    let view = snapshot["attachment"].as_str().unwrap();
    assert_ne!(parent_view, view);
    let bound = |thread, attachment| state.codex.registry.bound(&session, thread, attachment);
    assert!(!Arc::ptr_eq(
        &bound(PARENT, parent_view).unwrap(),
        &bound(CHILD, view).unwrap()
    ));
    assert!(bound(CHILD, parent_view).is_err());
    assert!(bound(PARENT, view).is_err());
    api(
        &format!("{PARENT}/release"),
        None,
        json!({"attachment":parent_view}),
        204,
    )
    .await;
    api(&link, Some(parent_view), Value::Null, 409).await;

    let send = format!("{CHILD}/messages");
    let stop = format!("{CHILD}/interrupt");
    let start = json!({"attachment":view,"text":"新一轮","expectedTurnId":null,
        "lastStoredTurnId":snapshot["lastStoredTurnId"],"operationId":uuid::Uuid::new_v4().to_string()});
    let mut wrong = start.clone();
    wrong["attachment"] = json!(parent_view);
    api(&send, None, wrong, 409).await;
    // 同一操作重复提交只应触发一次子线程 RPC。
    api(&send, None, start.clone(), 204).await;
    api(&send, None, start, 204).await;
    let active = api(CHILD, Some(view), Value::Null, 200).await;
    assert_eq!(active["activeTurnId"], "child-turn");
    assert_eq!(active["attachment"], view);
    api(
        &send,
        None,
        json!({"attachment":view,"text":"补充","expectedTurnId":"child-turn",
        "lastStoredTurnId":"child-turn","operationId":uuid::Uuid::new_v4().to_string()}),
        204,
    )
    .await;
    for (turn, expected) in [("old-turn", 409), ("child-turn", 204)] {
        api(&stop,None,json!({"attachment":view,"expectedTurnId":turn,"operationId":uuid::Uuid::new_v4().to_string()}),expected).await;
    }
    api(
        &format!("{CHILD}/release"),
        None,
        json!({"attachment":view}),
        204,
    )
    .await;
    assert!(bound(CHILD, view).is_err());
    let calls = &fixture.lock().unwrap().calls;
    let connection = calls
        .iter()
        .find(|(_, m, p)| m == "thread/resume" && p["threadId"] == CHILD)
        .unwrap()
        .0;
    assert_ne!(connection, 0);
    let writes: Vec<_> = calls
        .iter()
        .filter(|(_, m, _)| m.starts_with("turn/"))
        .map(|(conn, m, _)| (*conn, m.as_str()))
        .collect();
    assert_eq!(
        writes,
        [
            (connection, "turn/start"),
            (connection, "turn/steer"),
            (connection, "turn/interrupt")
        ]
    );
    service.abort();
    std::fs::remove_dir_all(dir).unwrap();
}
