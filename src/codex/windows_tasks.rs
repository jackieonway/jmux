use super::*;
use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::Request,
};
use std::{env, fs, net::SocketAddr};
use tower::ServiceExt;

mod event_stream {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use tokio::io::DuplexStream;
    use tokio_tungstenite::{
        client_async,
        tungstenite::{client::IntoClientRequest, Message},
        WebSocketStream,
    };

    // 经真实的 Axum Upgrade 及事件路由，不监听系统端口。
    struct Local(Option<DuplexStream>);
    impl axum::serve::Listener for Local {
        type Io = DuplexStream;
        type Addr = ();
        async fn accept(&mut self) -> (DuplexStream, ()) {
            match self.0.take() {
                Some(io) => (io, ()),
                None => std::future::pending().await,
            }
        }
        fn local_addr(&self) -> std::io::Result<()> {
            Ok(())
        }
    }

    pub(super) struct Stream {
        ws: WebSocketStream<DuplexStream>,
        listener: tokio::task::JoinHandle<()>,
    }

    impl Drop for Stream {
        fn drop(&mut self) {
            self.listener.abort();
        }
    }

    impl Stream {
        pub(super) async fn open(router: &axum::Router, token: &str, boot: &str) -> Self {
            let (server, client) = tokio::io::duplex(65536);
            let app = router
                .clone()
                .layer(axum::Extension(ConnectInfo(SocketAddr::from((
                    [127, 0, 0, 1],
                    12345,
                )))));
            let listener = tokio::spawn(async move {
                axum::serve(Local(Some(server)), app.into_make_service())
                    .await
                    .unwrap();
            });
            let mut req = "ws://127.0.0.1/ws".into_client_request().unwrap();
            req.headers_mut()
                .insert("origin", "http://127.0.0.1".parse().unwrap());
            req.headers_mut()
                .insert("cookie", format!("jmux_auth={token}").parse().unwrap());
            let (ws, _) = client_async(req, client).await.unwrap();
            let mut connection = Self { ws, listener };
            let hello = connection.read().await;
            assert_eq!(hello["type"], "server_hello");
            assert_eq!(hello["protocolVersion"], 2);
            assert_eq!(hello["bootId"], boot);
            connection
        }

        async fn read(&mut self) -> Value {
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    match self.ws.next().await.unwrap().unwrap() {
                        Message::Text(raw) => {
                            let msg: Value = serde_json::from_str(&raw).unwrap();
                            assert_ne!(
                                msg["code"], "PROTOCOL_UNSUPPORTED",
                                "Windows 拒绝了任务订阅"
                            );
                            if msg["type"] != "jmux_event" {
                                return msg;
                            }
                        }
                        Message::Ping(_) | Message::Pong(_) => continue,
                        _ => panic!("任务事件连接提前关闭"),
                    }
                }
            })
            .await
            .expect("未收到任务事件")
        }

        pub(super) async fn subscribe(&mut self, view: &Value, stale: bool) {
            let frame = json!({"type":"task.subscribe","threadId":view["id"],"attachment":view["attachment"],
                "protocolVersion":1,"revision":view["revision"]});
            self.ws
                .send(Message::text(frame.to_string()))
                .await
                .unwrap();
            let ack = self.read().await;
            if stale {
                assert_eq!(ack["kind"], "task.invalidated");
            } else {
                assert_eq!(ack["kind"], "task.snapshot");
                assert_eq!(ack["threadId"], view["id"]);
                assert_eq!(ack["revision"], view["revision"]);
            }
        }

        pub(super) async fn turn(&mut self, view: &Value, id: &Value, end: &str) {
            let mut revision = view["revision"].as_u64().unwrap();
            // 订阅前已开始的轮次由快照确认，不应再收到一次 started。
            let mut started = id.is_string() && view["activeTurnId"] == *id;
            loop {
                let msg = self.read().await;
                assert_eq!(msg["threadId"], view["id"]);
                revision += 1;
                assert_eq!(msg["revision"], revision);
                if msg["kind"] == "task.turn.started" {
                    assert_eq!(msg["turnId"], *id);
                    assert!(!started);
                    started = true;
                }
                if msg["kind"] == end {
                    assert!(started);
                    assert_eq!(msg["turnId"], *id);
                    break;
                }
            }
            self.ws
                .send(Message::text(
                    json!({"type":"task.unsubscribe"}).to_string(),
                ))
                .await
                .unwrap();
            self.ws.close(None).await.unwrap();
        }
    }
}

fn operation() -> String {
    uuid::Uuid::new_v4().to_string()
}

async fn turns(client: &CodexTasks, id: &str) -> Vec<Value> {
    client
        .rpc(
            "thread/turns/list",
            json!({"threadId":id,"itemsView":"full","limit":10,"sortDirection":"desc"}),
        )
        .await
        .unwrap()["data"]
        .as_array()
        .unwrap()
        .clone()
}

async fn wait_for(client: &CodexTasks, id: &str, status: &str, count: usize) -> Value {
    tokio::time::timeout(Duration::from_secs(12), async {
        loop {
            let rows = turns(client, id).await;
            if rows.len() == count && rows[0]["status"] == status {
                return rows[0].clone();
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
    })
    .await
    .expect("轮次状态未按预期改变")
}

#[tokio::test]
#[ignore = "仅在 tests/windows_tasks.py 创建的临时端点与本地模型桩中执行"]
async fn write_contract() {
    let (mut state, db) = crate::tests::test_state();
    Arc::get_mut(&mut state).unwrap().codex = CodexTasks::new();
    let client = &state.codex;
    assert_eq!(
        client.socket_path,
        PathBuf::from(env::var_os("JMUX_TEST_CODEX_SOCKET").unwrap())
    );
    let mode = env::var("JMUX_TEST_LIVE_TUI").ok();
    let live_tui = mode.is_some();
    assert_ne!(live_tui, env::var_os("JMUX_TEST_STORED").is_some());
    let account = crate::workspace::windows::account_mode();
    let root = if account {
        std::env::current_dir().unwrap()
    } else {
        crate::config::workspace_home()
    };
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
    let router = crate::build_router(state.clone());
    let api = |path: &str, body: Value, expected: u16| {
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
                String::new()
            } else {
                body.to_string()
            })
            .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 12345))));
        let endpoint = path.to_owned();
        async move {
            // 加入时控制端可能正在补发审批。仅快照 GET 可以像手机端一样重新同步。
            let retry = (live_tui && req.method() == "GET" && expected == 200).then(|| req.clone());
            let mut response = app.clone().oneshot(req.map(Body::from)).await.unwrap();
            if response.status().as_u16() == 409 {
                if let Some(get) = retry {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    response = app.oneshot(get.map(Body::from)).await.unwrap();
                }
            }
            let status = response.status();
            let data = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
            let value = serde_json::from_slice::<Value>(&data).unwrap_or_default();
            assert_eq!(
                status,
                expected,
                "{} 返回 {:?}",
                endpoint.split('/').next_back().unwrap(),
                value["code"]
            );
            value
        }
    };
    let directory = if account {
        let path = root.to_str().unwrap();
        let url = reqwest::Url::parse_with_params(
            "https://jmux.test/",
            [("drive", &path[..2]), ("prefix", path)],
        )
        .unwrap();
        let query = url.query().unwrap();
        api(
            &format!("/api/providers/fs/dir-suggestions?{query}"),
            Value::Null,
            200,
        )
        .await["data"]
            .clone()
    } else {
        crate::workspace::windows::page(&root, "~", 0, false, "").unwrap()
    };
    let new_task = |prompt: &str| json!({"operationId":operation(),"kind":"codex","cli":"codex","name":"fixture-task","prompt":prompt,"cwd":root,"directoryId":directory["directoryId"],"permission":"restricted"});
    let create = "/api/providers/dedicated";
    let base = "/api/jmux/codex-tasks";
    let saved = env::var("JMUX_TEST_CODEX_THREAD").unwrap();
    let saved_path = format!("{base}/{saved}");
    if account {
        assert!(crate::workspace::windows::open_thread(root.to_str().unwrap()).is_none());
        let mut request = new_task("fixture-account");
        request["rootId"] = directory["rootId"].clone();
        let mut stale = request.clone();
        stale["operationId"] = json!(operation());
        stale["rootId"] = json!("drive:C:stale");
        api(create, stale, 409).await;
        let mut stale = request.clone();
        stale["operationId"] = json!(operation());
        stale["directoryId"] = json!("stale");
        api(create, stale, 409).await;
        let file = root.join("项目 文件.txt");
        fs::write(&file, "test").unwrap();
        let mut lookup = json!({"cli":"codex","directory":root,"expectedRoot":root,"directoryId":directory["directoryId"],"rootId":directory["rootId"],"query":"项目"});
        let result = api("/api/providers/initial/files", lookup.clone(), 200).await;
        assert!(result.to_string().contains("项目 文件.txt"));
        lookup["directory"] = json!(root.parent().unwrap());
        api("/api/providers/initial/files", lookup, 404).await;
        let result = api(create, request.clone(), 201).await;
        assert_eq!(api(create, request, 201).await, result);
        let id = result["data"]["id"].as_str().unwrap();
        wait_for(client, id, "completed", 1).await;
        let project = root.to_str().unwrap();
        assert!(client.registry.project_directory(id, project).is_some());
        assert!(client.registry.project_directory(&saved, project).is_none());
        let db2 = crate::db::Db::open(&db.join("jmux.db")).unwrap();
        let reopened = crate::state::AppState::new(db2, state.boot_config.clone());
        let projects = &reopened.codex.registry;
        assert!(projects.project_directory(id, project).is_some());
        assert!(projects.project_directory(&saved, project).is_none());
        assert!(projects
            .remember_project(
                &reopened.db,
                owner.id + 1,
                &saved,
                project,
                directory["directoryId"].as_str().unwrap()
            )
            .is_err());
        let items = reopened.codex.catalog(None, false).await.unwrap();
        let items = items["tasks"].as_array().unwrap();
        assert!(items.iter().any(|v| v["id"] == id));
        assert!(!items.iter().any(|v| v["id"] == saved));
        assert_eq!(
            state
                .db
                .config_values_with_prefix("windows-project:v1:")
                .unwrap()
                .len(),
            1
        );
        return;
    }
    // 先独立核实电脑已在等待。此时 JMux 尚未订阅线程。
    let pending = match mode.as_deref() {
        Some("approval") => Some("waitingOnApproval"),
        Some("questions") => Some("waitingOnUserInput"),
        _ => None,
    };
    if let Some(flag) = pending {
        tokio::time::timeout(Duration::from_secs(8), async {
            loop {
                let before = client
                    .rpc("thread/read", json!({"threadId":saved}))
                    .await
                    .unwrap();
                if before["thread"]["status"]["activeFlags"] == json!([flag]) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
        })
        .await
        .expect("电脑端未进入等待状态");
    }
    let snapshot = api(&saved_path, Value::Null, 200).await;
    let write = |v: &Value, text: &str| {
        json!({"operationId":operation(),"attachment":v["attachment"],
        "expectedTurnId":v["activeTurnId"],"lastStoredTurnId":v["lastStoredTurnId"],"text":text})
    };
    if live_tui {
        let active = wait_for(client, &saved, "inProgress", 1).await;
        assert_eq!(snapshot["status"], "active");
        assert_ne!(snapshot["externalRunning"], true);
        assert_eq!(snapshot["activeTurnId"], active["id"]);
        assert_eq!(snapshot["lastStoredTurnId"], active["id"]);
        if let Some(flag) = pending {
            assert_eq!(snapshot["activeFlags"], json!([flag]));
            let prompt = &snapshot["prompts"][0];
            assert_eq!(prompt["kind"], mode.as_deref().unwrap());
            let path = format!("{saved_path}/prompts/{}", prompt["token"].as_str().unwrap());
            let mut answer = write(&snapshot, "");
            let end = if prompt["kind"] == "questions" {
                answer["answer"] = json!({"color":"Blue"});
                "completed"
            } else {
                assert!(prompt["choices"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("cancel")));
                answer["answer"] = json!("cancel");
                "interrupted"
            };
            api(&path, answer.clone(), 204).await;
            assert_eq!(wait_for(client, &saved, end, 1).await["id"], active["id"]);
            answer["operationId"] = json!(operation());
            api(&path, answer, 409).await;
            println!("已接续 {flag}，原轮次 {end}，重复响应被拒绝");
            drop((router, state));
            fs::remove_dir_all(db).unwrap();
            return;
        }
        let mut stream = event_stream::Stream::open(&router, &token, &state.boot_id).await;
        stream.subscribe(&snapshot, false).await;
        let path = format!("{saved_path}/messages");
        let interrupt = format!("{saved_path}/interrupt");
        let mut wrong = write(&snapshot, "wrong-turn");
        wrong["expectedTurnId"] = json!(operation());
        api(&path, wrong.clone(), 409).await;
        wrong["operationId"] = json!(operation());
        api(&interrupt, wrong, 409).await;
        api(&path, write(&snapshot, "fixture-mobile-steer"), 204).await;
        let same = wait_for(client, &saved, "inProgress", 1).await;
        assert_eq!(same["id"], active["id"]);
        api(&interrupt, write(&snapshot, ""), 204).await;
        let stopped = wait_for(client, &saved, "interrupted", 1).await;
        assert_eq!(stopped["id"], active["id"]);
        stream
            .turn(&snapshot, &active["id"], "task.turn.interrupted")
            .await;
        drop(stream);
        api(&path, write(&snapshot, "stale-turn"), 409).await;
        assert_eq!(turns(client, &saved).await.len(), 1);
        assert_eq!(state.terminals.occupied(owner.id), 0);
        println!("电脑发起、手机路由订阅、追问和中断、原轮次事件及过期拒绝通过");
        drop((router, state));
        fs::remove_dir_all(db).unwrap();
        return;
    }
    assert_eq!(snapshot["status"], "notLoaded");
    let caps = api("/api/jmux/capabilities", Value::Null, 200).await;
    if caps["capabilities"]["taskWrite"] != true || caps["capabilities"]["terminalWrite"] != true {
        api(create, new_task("forbidden"), 403).await;
        if caps["capabilities"]["taskWrite"] != true {
            api(
                &format!("{saved_path}/messages"),
                write(&snapshot, "forbidden"),
                403,
            )
            .await;
        }
        assert_eq!(turns(client, &saved).await.len(), 1);
        drop((router, state));
        fs::remove_dir_all(db).unwrap();
        return;
    }
    let mut invalid = new_task("");
    invalid["model"] = json!("fixture-missing");
    assert_eq!(api(create, invalid, 409).await["code"], "MODEL_UNAVAILABLE");
    let mut invalid = new_task("demo");
    invalid["skillIds"] = json!(vec!["missing"; 9]);
    api(create, invalid, 400).await;
    let mut invalid = new_task("demo");
    invalid["skillIds"] = json!(["missing"]);
    assert_eq!(api(create, invalid, 400).await["code"], "SKILL_CHANGED");
    let mut invalid = new_task("demo");
    invalid["directoryId"] = json!("stale");
    api(create, invalid, 409).await;
    assert!(api(base, Value::Null, 200).await["tasks"]
        .as_array()
        .unwrap()
        .is_empty());

    let request = new_task("");
    let blank = api(create, request.clone(), 201).await;
    assert_eq!(api(create, request, 201).await, blank);
    let empty = blank["data"]["id"].as_str().unwrap();
    assert_ne!(empty, saved);
    assert_eq!(blank["data"]["kind"], "codex");
    assert_eq!(state.terminals.occupied(owner.id), 0);
    let empty_path = format!("{base}/{empty}");
    let first = api(&empty_path, Value::Null, 200).await;
    assert!(first["lastStoredTurnId"].is_null());
    assert!(first["messages"].as_array().unwrap().is_empty());
    assert!(api(base, Value::Null, 200).await["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["id"] == empty));
    api(
        &format!("{empty_path}/release"),
        json!({"attachment":first["attachment"]}),
        204,
    )
    .await;
    client
        .registry
        .0
        .lock()
        .unwrap()
        .remove(&(owner.id, empty.into()));
    let fresh = api(&empty_path, Value::Null, 200).await;
    assert_ne!(first["attachment"], fresh["attachment"]);
    let file = root.join("同名 文件.txt");
    fs::write(&file, "任务预览").unwrap();
    let result=api("/api/providers/initial/files",json!({"cli":"codex","directory":root,"expectedRoot":root,"directoryId":directory["directoryId"],"query":"同名"}),200).await;
    assert_eq!(result["entries"][0]["name"], "同名 文件.txt");
    let listing=api(&format!("{empty_path}/files"),json!({"attachment":fresh["attachment"],"expectedRoot":root,"directory":root,"page":0,"query":"同名"}),200).await;
    assert_eq!(listing["entries"], result["entries"]);
    let preview = |attachment: &Value| json!({"kind":"file","path":file,"expectedRoot":root,"attachment":attachment});
    let endpoint = format!("{empty_path}/file");
    api(&endpoint, preview(&first["attachment"]), 409).await;
    assert_eq!(
        api(&endpoint, preview(&fresh["attachment"]), 200).await["content"],
        "任务预览"
    );
    let path = format!("{empty_path}/messages");
    api(&path, write(&first, "old"), 409).await;
    let mut wrong = write(&fresh, "wrong");
    wrong["expectedRoot"] = json!("C:\\other");
    api(&path, wrong, 409).await;
    let mut invalid = write(&fresh, "bad-model");
    invalid["model"] = json!("fixture-removed");
    assert_eq!(api(&path, invalid, 409).await["code"], "MODEL_UNAVAILABLE");
    assert!(turns(client, empty).await.is_empty());
    println!("空白任务、重复创建、重连与拒绝用例通过");

    for i in 0..8 {
        let folder = std::path::PathBuf::from(env::var_os("CODEX_HOME").unwrap())
            .join("skills")
            .join(format!("p05-skill-{i}"));
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("SKILL.md"),
            format!(
                "---\nname: p05-skill-{i}\ndescription: isolated smoke fixture {i}\n---\nfixture"
            ),
        )
        .unwrap();
    }
    let catalog = api(
        "/api/providers/initial/skills",
        json!({"cli":"codex","expectedRoot":root,"directoryId":directory["directoryId"]}),
        200,
    )
    .await;
    let skills: Vec<_> = catalog["skills"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| {
            s["name"]
                .as_str()
                .is_some_and(|n| n.starts_with("p05-skill-"))
        })
        .map(|s| s["id"].clone())
        .collect();
    assert_eq!(skills.len(), 8);
    let mut prompted = new_task("fixture-first");
    prompted["skillIds"] = json!(skills);
    let models = api("/api/providers/models", Value::Null, 200).await;
    let model = models["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["default"] == true)
        .unwrap();
    prompted["model"] = model["model"].clone();
    prompted["effort"] = model["defaultEffort"].clone();
    let result = api(create, prompted.clone(), 201).await;
    assert_eq!(api(create, prompted, 201).await, result);
    let created = result["data"]["id"].as_str().unwrap();
    let first_turn = wait_for(client, created, "completed", 1).await;
    assert_eq!(
        first_turn["items"][0]["content"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|part| part["text"] == "fixture-first")
            .count(),
        1
    );
    let mut saved_events = event_stream::Stream::open(&router, &token, &state.boot_id).await;
    saved_events.subscribe(&first, true).await;
    saved_events.subscribe(&snapshot, false).await;
    let send = format!("{saved_path}/messages");
    crate::windows_data::verify_private_path(&crate::config::data_dir(), true).unwrap();
    let upload = crate::uploads::windows::fixture();
    let mut first_send = write(&snapshot, "fixture-resume");
    first_send["images"] = upload["images"].clone();
    first_send["attachments"] = upload["attachments"].clone();
    let mut invalid = first_send.clone();
    invalid["operationId"] = json!(operation());
    invalid["attachments"]
        .as_array_mut()
        .unwrap()
        .push(upload["attachments"][0].clone());
    api(&send, invalid, 400).await;
    for _ in 0..2 {
        api(&send, first_send.clone(), 204).await;
    }
    let second_turn = wait_for(client, &saved, "completed", 2).await;
    saved_events
        .turn(&snapshot, &second_turn["id"], "task.turn.completed")
        .await;
    drop(saved_events);
    println!("真实 /ws 拒绝旧视图，已保存线程订阅、发送及同轮完成事件通过");
    assert_eq!(
        second_turn["items"][0]["content"][0]["text"],
        "fixture-resume"
    );
    let items = &second_turn["items"][0]["content"];
    assert!(items.to_string().contains("中文 文件.txt"));
    assert!(items
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v["type"] == "localImage" || v["type"] == "image"));
    assert_eq!(
        fs::read_dir(crate::uploads::bucket(&saved))
            .unwrap()
            .count(),
        4
    );
    println!("带提示任务和已保存线程原 ID 上图片与附件单次发起通过");

    let mut fresh_events = event_stream::Stream::open(&router, &token, &state.boot_id).await;
    fresh_events.subscribe(&fresh, false).await;
    // 超过移动端 10 秒订阅超时和两次服务端授权检查，仍以原视图派发。
    let idle = if env::var_os("JMUX_TEST_LONG_IDLE").is_some() {
        TTL + Duration::from_secs(10)
    } else {
        Duration::from_secs(11)
    };
    tokio::time::sleep(idle).await;
    println!("保持订阅 {} 秒后用原视图发送", idle.as_secs());
    let pending = write(&fresh, "fixture-wait-for-interrupt");
    api(&path, pending, 204).await;
    let active = wait_for(client, empty, "inProgress", 1).await;
    let active_list = api(base, Value::Null, 200).await;
    let current_row = active_list["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == empty)
        .expect("正在运行的任务缺失");
    assert_eq!(current_row["status"], "active");
    assert_ne!(current_row["externalRunning"], true);
    let current = api(&empty_path, Value::Null, 200).await;
    assert_eq!(current["activeTurnId"], active["id"]);
    let mut bad = write(&current, "wrong-turn");
    bad["expectedTurnId"] = json!(operation());
    api(&path, bad, 409).await;
    let steer = write(&current, "fixture-steer");
    for _ in 0..2 {
        api(&path, steer.clone(), 204).await;
    }
    let steering = turns(client, empty).await;
    assert_eq!(steering.len(), 1);
    assert_eq!(steering[0]["id"], active["id"]);
    let interrupt = format!("{empty_path}/interrupt");
    let stop = write(&current, "");
    for _ in 0..2 {
        api(&interrupt, stop.clone(), 204).await;
    }
    let interrupted = wait_for(client, empty, "interrupted", 1).await;
    assert_eq!(interrupted["id"], active["id"]);
    fresh_events
        .turn(&fresh, &interrupted["id"], "task.turn.interrupted")
        .await;
    drop(fresh_events);
    println!("真实 /ws 空白任务重连订阅与同轮中断事件通过");
    assert!(state
        .db
        .revoke_credential("fixture-device")
        .unwrap()
        .is_some());
    api(&path, write(&current, "revoked"), 401).await;
    assert_eq!(turns(client, empty).await.len(), 1);
    assert_eq!(state.terminals.occupied(owner.id), 0);
    println!("追问、轮次中断、撤销与防重复通过");
    drop((router, state));
    fs::remove_dir_all(db).unwrap();
}

mod terminal {
    include!("windows_terminal_test.rs");
}
