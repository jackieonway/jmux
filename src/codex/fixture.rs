use super::*;
use futures_util::{SinkExt, StreamExt};
use std::sync::Arc;
use tokio_tungstenite::tungstenite::Message;

#[tokio::test]
async fn action_transport() {
    // Environment belongs to the test child, not the multi-threaded test runner.
    if std::env::var_os("JMUX_TEST_ACTION_CHILD").is_none() {
        let isolated_home =
            std::env::temp_dir().join(format!("jmux-attachment-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&isolated_home).unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "codex::fixture::action_transport", "--nocapture"])
            .env("JMUX_TEST_ACTION_CHILD", "1")
            .env("HOME", &isolated_home)
            .env("JMUX_UPLOAD", "1")
            .env("JMUX_TASK_WRITE", "1")
            .env("JMUX_APPROVAL", "1")
            .env("JMUX_READ_ONLY", "0")
            .status()
            .unwrap();
        std::fs::remove_dir_all(isolated_home).unwrap();
        assert!(result.success());
        return;
    }
    let (mut state, dir) = crate::tests::test_state();
    let path = dir.join("fixture.sock");
    Arc::get_mut(&mut state).unwrap().codex.socket_path = path.clone();
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let thread = id.clone();
    let session = Session {
        user: state.db.ensure_owner_user(),
        credential_id: None,
        expires_at_seconds: i64::MAX,
        version: 0,
    };
    let fresh_id = uuid::Uuid::new_v4().to_string();
    let created = fresh_id.clone();
    let (go, wait) = tokio::sync::oneshot::channel();
    let mock = tokio::spawn(async move {
        let mut ws = tokio_tungstenite::accept_async(listener.accept().await.unwrap().0)
            .await
            .unwrap();
        let fresh = tokio::spawn(async move {
            let mut ws = tokio_tungstenite::accept_async(listener.accept().await.unwrap().0)
                .await
                .unwrap();
            let mut methods = vec![];
            while let Some(Ok(Message::Text(raw))) = ws.next().await {
                let v: Value = serde_json::from_str(&raw).unwrap();
                let method = v["method"].as_str().unwrap();
                let result = match method {
                    "initialize" => json!({}),
                    "initialized" => continue,
                    "thread/start" => {
                        methods.push(method.to_string());
                        assert_eq!(v["params"]["cwd"], "/tmp");
                        json!({"thread":{"id":created}})
                    }
                    "thread/list" | "thread/turns/list" => json!({"data":[]}),
                    "thread/loaded/list" => json!({"data":[created]}),
                    "thread/read" => {
                        json!({"thread":{"id":created,"cwd":"/tmp","status":{"type":"idle"}}})
                    }
                    "turn/start" => {
                        methods.push(method.to_string());
                        let inputs = v["params"]["input"].as_array().unwrap();
                        let manifest = inputs
                            .iter()
                            .filter_map(|x| x["text"].as_str())
                            .find(|s| s.contains("notes.txt: "))
                            .unwrap();
                        let path = manifest
                            .lines()
                            .find_map(|s| s.strip_prefix("notes.txt: "))
                            .unwrap();
                        assert_eq!(std::fs::read(path).unwrap(), b"hello");
                        json!({})
                    }
                    _ => panic!("unexpected command"),
                };
                ws.send(Message::text(
                    json!({"id":v["id"],"result":result}).to_string(),
                ))
                .await
                .unwrap();
            }
            assert_eq!(methods, ["thread/start", "turn/start"]);
        });
        let mut calls = Vec::new();
        while let Some(Ok(Message::Text(raw))) = ws.next().await {
            let v: Value = serde_json::from_str(&raw).unwrap();
            if v.get("method").is_none() {
                calls.push(v);
                continue;
            }
            let active = calls.iter().any(|c| c["method"] == "turn/start");
            let result = match v["method"].as_str().unwrap() {
                "initialize" => json!({}),
                "initialized" => continue,
                "thread/list" => json!({"data":[]}),
                "thread/loaded/list" => json!({"data":[thread]}),
                "thread/read" => {
                    json!({"thread":{"id":thread,"cwd":"/tmp","status":{"type":if active{"active"}else{"idle"}}}})
                }
                "thread/turns/list" => {
                    if active {
                        json!({"data":[{"id":"turn","status":"inProgress"}]})
                    } else {
                        json!({"data":[]})
                    }
                }
                "stream" => {
                    for i in 0..v["params"].as_u64().unwrap() {
                        let packet = json!({"method":"item/agentMessage/delta","params":{"threadId":thread,"itemId":"m","turnId":"t","delta":i.to_string(),"private":"ignored"}});
                        ws.send(Message::text(packet.to_string())).await.unwrap();
                    }
                    json!({})
                }
                "inject" => {
                    for id in ["handled", "pending"] {
                        let packet = json!({"id":id,"method":"item/commandExecution/requestApproval","params":{"threadId":thread,"command":"echo ok"}});
                        ws.send(Message::text(packet.to_string())).await.unwrap();
                    }
                    let packet = json!({"method":"serverRequest/resolved","params":{"threadId":thread,"requestId":"handled"}});
                    ws.send(Message::text(packet.to_string())).await.unwrap();
                    json!({})
                }
                "thread/goal/set" => {
                    assert_eq!(v["params"]["origin"], "user");
                    json!({"goal":{"objective":v["params"]["objective"],"status":"active","timeUsedSeconds":0}})
                }
                "thread/goal/get" => {
                    json!({"goal":{"objective":"测试目标","status":"active","timeUsedSeconds":0}})
                }
                "thread/goal/clear" => {
                    assert_eq!(v["params"]["origin"], "user");
                    json!({})
                }
                "thread/archive" => json!({}),
                "thread/compact/start"
                | "review/start"
                | "turn/start"
                | "turn/steer"
                | "turn/interrupt" => {
                    calls.push(v.clone());
                    json!({})
                }
                _ => panic!("unexpected RPC"),
            };
            ws.send(Message::text(
                json!({"id":v["id"],"result":result}).to_string(),
            ))
            .await
            .unwrap();
        }
        wait.await.unwrap();
        fresh.await.unwrap();
        calls
    });
    let rt = state
        .codex
        .registry
        .open(&path, &session, &id)
        .await
        .unwrap();
    let view = rt.bind(&session).unwrap();
    {
        use super::events::Subscription;
        let mut device = session.clone();
        device.credential_id = Some("second".into());
        let second_view = rt.bind(&device).unwrap();
        let mut request = json!({"threadId":id,"attachment":view,"protocolVersion":1,"revision":0});
        assert!(Subscription::open(&state, device.clone(), &request).is_err());
        let (mut a, ack) = Subscription::open(&state, session.clone(), &request).unwrap();
        assert_eq!(ack["kind"], "task.snapshot");
        request["attachment"] = json!(second_view);
        let (mut b, _) = Subscription::open(&state, device.clone(), &request).unwrap();
        rt.call("stream", json!(1)).await.unwrap();
        let frame = a.next().await;
        assert_eq!(frame, b.next().await);
        assert_eq!(frame["delta"], "0");
        assert!(frame.get("private").is_none());
        assert_eq!(
            Subscription::open(&state, device.clone(), &request)
                .unwrap()
                .1["kind"],
            "task.resync_required"
        );
        request["threadId"] = json!(fresh_id);
        assert!(Subscription::open(&state, device, &request).is_err());
        rt.release(&second_view);
        rt.call("stream", json!(70)).await.unwrap();
        assert_eq!(a.next().await["kind"], "task.resync_required");
        assert_eq!(b.next().await["kind"], "task.invalidated");
    }
    let permit = actions::Permit {
        state: state.clone(),
        session,
        view,
        revision: rt.revision(),
        cap: crate::capabilities::Capability::Task,
    };
    let mut body = json!({"text":"test","expectedTurnId":null,"lastStoredTurnId":null});
    for command in ["compact", "review"] {
        rt.command(
            &json!({"command":command,"lastStoredTurnId":null}),
            permit.clone(),
        )
        .await
        .unwrap();
    }
    let goal = rt.command(&json!({"command":"goal","objective":"测试目标","expectedTurnId":null,"lastStoredTurnId":null}), permit.clone()).await.unwrap();
    assert_eq!(goal["result"]["goal"]["objective"], "测试目标");
    assert_eq!(rt.goal().await.unwrap()["goal"]["objective"], "测试目标");
    rt.command(
        &json!({"command":"goal_delete","expectedTurnId":null,"lastStoredTurnId":null}),
        permit.clone(),
    )
    .await
    .unwrap();
    assert!(rt
        .command(
            &json!({"command":"archive","expectedTurnId":null,"lastStoredTurnId":"stale"}),
            permit.clone()
        )
        .await
        .is_err());
    rt.command(
        &json!({"command":"archive","expectedTurnId":null,"lastStoredTurnId":null}),
        permit.clone(),
    )
    .await
    .unwrap();
    let clear = json!({"command":"clear","operationId":uuid::Uuid::new_v4().to_string(),"lastStoredTurnId":null});
    for _ in 0..2 {
        let result = rt
            .writes
            .run(
                "owner",
                "command",
                &clear,
                rt.command(&clear, permit.clone()),
            )
            .await
            .unwrap();
        assert_eq!(result["threadId"], fresh_id);
    }
    let page = state.codex.view(&permit.session, &fresh_id).await.unwrap();
    assert_eq!(page["messages"], json!([]));
    let mut first = permit.clone();
    first.view = page["attachment"].as_str().unwrap().to_owned();
    let fresh = state
        .codex
        .registry
        .bound(&first.session, &fresh_id, &first.view)
        .unwrap();
    let mut with_attachment = body.clone();
    with_attachment["attachments"] = json!([{"name":"notes.txt","data":"aGVsbG8="}]);
    fresh.send_message(&with_attachment, first).await.unwrap();
    drop(fresh);
    rt.send_message(&body, permit.clone()).await.unwrap();
    assert_eq!(
        rt.send_message(&body, permit.clone())
            .await
            .unwrap_err()
            .status,
        409
    );
    for command in ["compact", "review"] {
        assert!(rt
            .command(
                &json!({"command":command,"lastStoredTurnId":"turn"}),
                permit.clone()
            )
            .await
            .is_err());
    }
    body["expectedTurnId"] = json!("turn");
    body["lastStoredTurnId"] = json!("turn");
    rt.send_message(&body, permit.clone()).await.unwrap();
    assert!(rt
        .interrupt(&json!({"expectedTurnId":"other"}), permit.clone())
        .await
        .is_err());
    rt.interrupt(&body, permit.clone()).await.unwrap();
    assert!(rt.interrupt(&body, permit.clone()).await.is_err());
    rt.call("inject", Value::Null).await.unwrap();
    let token = {
        let s = rt.snapshot.lock().unwrap();
        assert_eq!(s.prompts.len(), 1);
        s.prompts.values().next().unwrap()["viewToken"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let mut approve = permit.clone();
    approve.cap = crate::capabilities::Capability::Approval;
    approve.revision = rt.revision();
    let mut other = approve.clone();
    other.view = rt.bind(&permit.session).unwrap();
    let yes = json!("accept");
    let no = json!("decline");
    let (a, b) = tokio::join!(
        rt.answer(&token, &yes, approve),
        rt.answer(&token, &no, other)
    );
    assert_ne!(a.is_ok(), b.is_ok());
    drop(permit);
    drop(state);
    drop(rt);
    go.send(()).unwrap();
    let calls = tokio::time::timeout(std::time::Duration::from_secs(2), mock)
        .await
        .unwrap()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(calls[0]["method"], "thread/compact/start");
    assert_eq!(calls[1]["method"], "review/start");
    let calls = &calls[2..];
    assert_eq!(calls.len(), 4);
    assert_eq!(calls[2]["params"]["turnId"], "turn");
    assert_eq!(calls[3]["id"], "pending");
    assert!(calls[3]["result"]["decision"].is_string());
    assert_eq!(calls[0]["method"], "turn/start");
    assert_eq!(calls[1]["method"], "turn/steer");
    assert_eq!(calls[1]["params"]["expectedTurnId"], "turn");
}

#[tokio::test]
async fn native_start_from_prompt() {
    if std::env::var_os("JMUX_TEST_START_CHILD").is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "codex::fixture::native_start_from_prompt",
                "--nocapture",
            ])
            .env("JMUX_TEST_START_CHILD", "1")
            .env("JMUX_TASK_WRITE", "1")
            .env("JMUX_TERMINAL_WRITE", "1")
            .env("JMUX_READ_ONLY", "0")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let (mut state, dir) = crate::tests::test_state();
    let path = dir.join("start.sock");
    Arc::get_mut(&mut state).unwrap().codex.socket_path = path.clone();
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let thread = id.clone();
    let session = Session {
        user: state.db.ensure_owner_user(),
        credential_id: None,
        expires_at_seconds: i64::MAX,
        version: 0,
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mock = tokio::spawn(async move {
        let mut ws = tokio_tungstenite::accept_async(listener.accept().await.unwrap().0)
            .await
            .unwrap();
        let mut tx = Some(tx);
        while let Some(Ok(Message::Text(raw))) = ws.next().await {
            let v: Value = serde_json::from_str(&raw).unwrap();
            let method = v["method"].as_str().unwrap_or_default();
            let result = match method {
                "initialize" => json!({}),
                "initialized" => continue,
                "thread/start" => {
                    assert_eq!(v["params"]["sandbox"], "danger-full-access");
                    assert_eq!(v["params"]["approvalPolicy"], "never");
                    json!({"thread":{"id":thread}})
                }
                "thread/list" => json!({"data":[]}),
                "thread/name/set" => {
                    assert_eq!(v["params"]["name"], "demo");
                    json!({})
                }
                "thread/loaded/list" => json!({"data":[thread]}),
                "thread/read" => {
                    json!({"thread":{"id":thread,"cwd":"/tmp","status":{"type":"idle"}}})
                }
                "thread/turns/list" => json!({"data":[]}),
                "turn/start" => {
                    assert_eq!(v["params"]["input"][0]["text"], "initial task");
                    if let Some(tx) = tx.take() {
                        tx.send(()).unwrap();
                    }
                    json!({})
                }
                _ => panic!("unexpected {method}"),
            };
            ws.send(Message::text(
                json!({"id":v["id"],"result":result}).to_string(),
            ))
            .await
            .unwrap();
        }
    });
    let result = state
        .codex
        .registry
        .start_task(
            &state,
            &session,
            runtime::StartTask {
                cwd: "/tmp",
                prompt: "initial task",
                skill_ids: &[],
                name: "demo",
                permission: "full",
                model: "",
                effort: "",
            },
        )
        .await
        .unwrap();
    assert_eq!(result["id"], id);
    assert_eq!(result["kind"], "codex");
    tokio::time::timeout(std::time::Duration::from_secs(2), rx)
        .await
        .unwrap()
        .unwrap();
    mock.abort();
    drop(state);
    let _ = std::fs::remove_dir_all(dir);
}
