use super::*;
use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::Request,
};
use std::{env, fs, net::SocketAddr};
use tower::ServiceExt;

fn operation() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[tokio::test]
#[ignore = "仅在 tests/windows_interactions.py 创建的临时端点与本地模型桩中执行"]
async fn interaction_contract() {
    let (mut state, db) = crate::tests::test_state();
    Arc::get_mut(&mut state).unwrap().codex = CodexTasks::new();
    let client = &state.codex;
    assert_eq!(
        client.socket_path,
        PathBuf::from(env::var_os("JMUX_TEST_CODEX_SOCKET").unwrap())
    );
    let owner = state.db.ensure_owner_user();
    let (code, _, _) = state.db.create_pairing_token(60_000);
    state
        .db
        .consume_pairing_token_and_create_credential(
            &code,
            "fixture-device",
            b"fixture",
            0,
            "device",
            &[],
        )
        .unwrap();
    let token = crate::auth::generate_token(&state, &owner, Some("fixture-device".into()));
    let session = crate::auth::get_authenticated_session(&state, &token).unwrap();
    let router = crate::build_router(state.clone());
    let request = |path: &str, body: Value, view: &str| {
        let app = router.clone();
        let mut req = Request::builder()
            .method(if body.is_null() { "GET" } else { "POST" })
            .uri(path)
            .header("host", "127.0.0.1")
            .header("origin", "http://127.0.0.1")
            .header("cookie", format!("jmux_auth={token}"))
            .header("x-jmux-boot", &state.boot_id)
            .header("x-jmux-assets", crate::asset_revision())
            .header("x-jmux-protocol", "2")
            .body(if body.is_null() {
                Body::empty()
            } else {
                Body::from(body.to_string())
            })
            .unwrap();
        if !view.is_empty() {
            req.headers_mut()
                .insert("x-jmux-view", view.parse().unwrap());
        }
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 12345))));
        async move {
            let response = app.oneshot(req).await.unwrap();
            let status = response.status();
            let data = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
            let value = serde_json::from_slice::<Value>(&data).unwrap_or_default();

            (status.as_u16(), value)
        }
    };
    let api = |path: &str, body: Value, view: &str, expected: u16| {
        let future = request(path, body, view);
        async move {
            let (status, value) = future.await;
            assert_eq!(status, expected, "{:?}", value["code"]);
            value
        }
    };
    let id = env::var("JMUX_TEST_CODEX_THREAD").unwrap();
    let base = format!("/api/jmux/codex-tasks/{id}");
    let caps = api("/api/jmux/capabilities", Value::Null, "", 200).await;
    let task =
        env::var("JMUX_TASK_WRITE").unwrap() == "1" && env::var("JMUX_READ_ONLY").unwrap() == "0";
    let approval =
        env::var("JMUX_APPROVAL").unwrap() == "1" && env::var("JMUX_READ_ONLY").unwrap() == "0";
    assert_eq!(caps["capabilities"]["approval"], approval);
    assert_eq!(caps["capabilities"]["taskWrite"], task);
    assert_eq!(caps["capabilities"]["taskGoal"], true);
    let snapshot = api(&base, Value::Null, "", 200).await;
    let view = snapshot["attachment"].as_str().unwrap();
    let command = |name: &str, objective: &str| json!({"attachment":view,"operationId":operation(),"expectedTurnId":snapshot["activeTurnId"],"lastStoredTurnId":snapshot["lastStoredTurnId"],"command":name,"objective":objective});
    let commands = format!("{base}/commands");
    let goal = format!("{base}/goal");
    assert_eq!(
        api(&goal, Value::Null, view, 200).await["goal"],
        Value::Null
    );
    if !task {
        api(&commands, command("goal", "forbidden"), "", 403).await;
        api(&commands, command("review", ""), "", 403).await;
        assert_eq!(
            api(&goal, Value::Null, view, 200).await["goal"],
            Value::Null
        );
    } else {
        let mut wrong = command("goal", "wrong");
        wrong["lastStoredTurnId"] = json!("wrong");
        api(&commands, wrong, "", 409).await;
        for (name, objective, status) in [
            ("goal", "first", "active"),
            ("goal", "edited", "active"),
            ("goal_pause", "edited", "paused"),
            ("goal_resume", "edited", "active"),
            ("goal_delete", "", ""),
        ] {
            let receipt = api(&commands, command(name, objective), "", 200).await;
            let read = api(&goal, Value::Null, view, 200).await;
            let current = &read["goal"];
            let list = api("/api/jmux/codex-tasks", Value::Null, "", 200).await;
            let selected = list["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["id"] == id)
                .expect("原线程应出现在活动列表");
            if name == "goal_delete" {
                assert!(selected["goalStatus"].is_null());
            } else {
                assert_eq!(selected["goalStatus"], status);
            }
            if name == "goal_delete" {
                assert_eq!(current, &Value::Null);
                assert_eq!(receipt["result"]["goal"], Value::Null);
            } else {
                for item in [current, &receipt["result"]["goal"]] {
                    assert_eq!(item["threadId"], id);
                    assert_eq!(item["status"], status);
                    assert_eq!(item["objective"], objective);
                }
            }
            eprintln!("已回读 {name} {status}");
        }
        let clear = api(&commands, command("clear", ""), "", 200).await;
        let fresh = clear["threadId"].as_str().unwrap();
        assert_ne!(fresh, id);
        let new = api(
            &format!("/api/jmux/codex-tasks/{fresh}"),
            Value::Null,
            "",
            200,
        )
        .await;
        assert_eq!(new["cwd"], snapshot["cwd"]);
        assert_eq!(new["lastStoredTurnId"], Value::Null);
        let review = command("review", "");
        let receipt = api(&commands, review.clone(), "", 200).await;
        assert_eq!(receipt["result"]["reviewThreadId"], id);
        let turn = &receipt["result"]["turn"]["id"];
        assert!(turn.is_string());
        assert_eq!(api(&commands, review, "", 200).await, receipt);
        tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                let latest = client
                    .rpc(
                        "thread/turns/list",
                        json!({"threadId":id,"limit":10,"sortDirection":"desc"}),
                    )
                    .await
                    .unwrap();
                if latest["data"][0]["status"] == "completed" && &latest["data"][0]["id"] == turn {
                    assert_eq!(
                        latest["data"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .filter(|row| &row["id"] == turn)
                            .count(),
                        1
                    );
                    break;
                }
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
        })
        .await
        .unwrap();
        eprintln!("/clear 与 /review 已回读");
    }

    // 原生 CLI 的问题类型没有 multiSelect。用独立的双工连接验证显式扩展和并发。
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let fixture = operation();
    let (rt, mut peer) = isolation::pair(&fixture, Some(owner.id)).await;
    let root = crate::config::workspace_home();
    rt.pin_workspace(root.to_str().unwrap()).unwrap();
    client.registry.0.lock().unwrap().insert(
        (owner.id, fixture.clone()),
        Arc::new(OnceCell::new_with(Some(rt.clone()))),
    );
    let view1 = rt.bind(&session).unwrap();
    let view2 = rt.bind(&session).unwrap();
    let thread = json!({"id":fixture,"cwd":root,"status":{"type":"active"}});
    let (wire, mut received) = tokio::sync::mpsc::unbounded_channel();
    let server = tokio::spawn(async move {
        while let Some(Ok(Message::Text(bytes))) = peer.next().await {
            let msg: Value = serde_json::from_str(&bytes).unwrap();
            let value = match msg["method"].as_str() {
                None => {
                    wire.send(msg).unwrap();
                    continue;
                }
                Some("thread/list") => json!({"data":[thread]}),
                Some("thread/loaded/list") => json!({"data":[thread["id"]]}),
                Some("thread/read") => json!({"thread":thread}),
                Some("thread/turns/list") => json!({"data":[{"id":"turn","status":"inProgress"}]}),
                Some("thread/items/list") => {
                    json!({"data":[{"turnId":"turn","item":{"type":"agentMessage","id":"item","delivery":"async","questions":[{"title":"问题","options":["A","B"]}]}}]})
                }
                Some("turn/steer") => {
                    wire.send(msg.clone()).unwrap();
                    json!({"turnId":"turn"})
                }
                other => panic!("意外的方法 {other:?}"),
            };
            peer.send(Message::text(
                json!({"id":msg["id"],"result":value}).to_string(),
            ))
            .await
            .unwrap();
        }
    });
    let base = format!("/api/jmux/codex-tasks/{fixture}");
    let packet = |id: u64, questions: Value| {
        let method = if questions.is_null() {
            "item/commandExecution/requestApproval"
        } else {
            "item/tool/requestUserInput"
        };
        assert!(rt.observe(json!({"method":method,"id":id,"params":{"threadId":fixture,"turnId":"turn","command":"fixture","availableDecisions":["accept","decline"],"questions":questions}})));
        let token = rt.snapshot.lock().unwrap().prompts[&id.to_string()]["viewToken"]
            .as_str()
            .unwrap()
            .to_owned();
        format!("{base}/prompts/{token}")
    };
    let resolve = |id: u64| {
        assert!(rt.observe(
            json!({"method":"serverRequest/resolved","params":{"threadId":fixture,"requestId":id}})
        ))
    };
    let answer = |view: &str, answer: Value| json!({"expectedTurnId":"turn","lastStoredTurnId":"turn","answer":answer,"attachment":view,"operationId":operation()});
    let approve = packet(101, Value::Null);
    if approval {
        let mut wrong = answer(&view1, json!("accept"));
        wrong["expectedTurnId"] = json!("old");
        api(&approve, wrong, "", 409).await;
        api(
            &format!("{base}/prompts/fake"),
            answer(&view1, json!("accept")),
            "",
            409,
        )
        .await;
        api(&approve, answer(&view1, json!("cancel")), "", 400).await;
        let (a, b) = tokio::join!(
            request(&approve, answer(&view1, json!("accept")), ""),
            request(&approve, answer(&view2, json!("accept")), "")
        );
        assert!(matches!((a.0, b.0), (204, 409) | (409, 204)));
        assert_eq!(
            received.recv().await.unwrap(),
            json!({"id":101,"result":{"decision":"accept"}})
        );
        let decline = packet(102, Value::Null);
        api(&decline, answer(&view1, json!("decline")), "", 204).await;
        assert_eq!(
            received.recv().await.unwrap(),
            json!({"id":102,"result":{"decision":"decline"}})
        );
        let expired = packet(103, Value::Null);
        resolve(103);
        api(&expired, answer(&view1, json!("accept")), "", 409).await;
        let options = json!([{"label":"A"},{"label":"B"}]);
        let questions = packet(
            104,
            json!([
                {"id":"one","question":"选一","options":options},
                {"id":"many","question":"多选","options":options,"multiSelect":true},
                {"id":"text","question":"填写"}
            ]),
        );
        let valid = json!({"one":"A","many":["B","A"],"text":"中文"});
        for (key, bad) in [
            ("one", json!(["A"])),
            ("many", json!(["A", "A"])),
            ("many", json!(["unknown"])),
            ("text", json!(" ")),
            ("extra", json!("A")),
        ] {
            let mut invalid = valid.clone();
            invalid[key] = bad;
            api(&questions, answer(&view1, invalid), "", 400).await;
        }
        api(&questions, answer(&view1, valid), "", 204).await;
        assert_eq!(
            received.recv().await.unwrap(),
            json!({"id":104,"result":{"answers":{"one":{"answers":["A"]},"many":{"answers":["B","A"]},"text":{"answers":["中文"]}}}})
        );
    } else {
        api(&approve, answer(&view1, json!("accept")), "", 403).await;
        resolve(101);
    }
    let messages = format!("{base}/messages");
    let text="<send_user_message_question_reply>\n[{\"question\":\"问题\",\"answer\":\"B\"}]\n</send_user_message_question_reply>";
    let reply = |view: &str, token: &str| json!({"expectedTurnId":"turn","lastStoredTurnId":"turn","text":text,"attachment":view,"operationId":operation(),"questionToken":token});
    let question = "async:turn:item";
    if task {
        api(&messages, reply(&view1, "async:turn:old"), "", 409).await;
        let mut bad = reply(&view1, question);
        bad["text"] = json!(text.replace("问题", "别的问题"));
        api(&messages, bad, "", 400).await;
        let (a, b) = tokio::join!(
            request(&messages, reply(&view1, question), ""),
            request(&messages, reply(&view2, question), "")
        );
        assert!(matches!((a.0, b.0), (204, 409) | (409, 204)));
        api(&messages, reply(&view1, question), "", 409).await;
        let sent = received.recv().await.unwrap();
        assert_eq!(sent["method"], "turn/steer");
        assert_eq!(sent["params"]["threadId"], fixture);
        assert_eq!(sent["params"]["expectedTurnId"], "turn");
        assert_eq!(sent["params"]["input"][0]["text"], text);
    } else {
        api(&messages, reply(&view1, question), "", 403).await;
    }
    // 读请求用作写入后的顺序屏障，确保所有已发送的帧都已被对端处理。
    rt.latest().await.unwrap();
    assert!(received.try_recv().is_err());
    server.abort();
    eprintln!("协议夹具已核对原始 ID、回复内容与派发次数");
    drop((router, state));
    fs::remove_dir_all(db).unwrap();
}
