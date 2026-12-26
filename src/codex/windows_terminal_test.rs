use super::*;

#[tokio::test]
#[ignore = "由 tests/windows_task_terminal.py 在临时控制端点执行"]
async fn terminal_contract() {
    terminal_case(false).await;
}

#[tokio::test]
#[ignore = "由 tests/windows_task_terminal.py 提供受保护的重叠目录"]
async fn home_conflict() {
    terminal_case(true).await;
}

async fn terminal_case(overlap: bool) {
    let root = crate::config::workspace_home();
    let home = env::temp_dir().join("h");
    assert_eq!(
        root,
        env::temp_dir().join(if overlap { "h" } else { "work" })
    );
    assert_eq!(root, env::current_dir().unwrap());
    let (mut state, db) = crate::tests::test_state();
    Arc::get_mut(&mut state).unwrap().codex = CodexTasks::new();
    let client = &state.codex;
    assert_eq!(
        client.socket_path,
        PathBuf::from(env::var_os("JMUX_TEST_CODEX_SOCKET").unwrap())
    );
    assert!(client.socket_path.starts_with(&home));
    assert!(env::var_os("JMUX_TEST_STORED").is_some());
    let owner = state.db.ensure_owner_user();
    let token = crate::auth::generate_token(&state, &owner, None);
    let other = state
        .db
        .create_user("other", "disabled:passkey-only")
        .unwrap();
    let outsider = crate::auth::generate_token(&state, &other, None);
    let router = crate::build_router(state.clone());
    let request = |path: &str, body: Value, expected: u16, auth: &str| {
        let app = router.clone();
        let mut req = Request::builder()
            .method(if body.is_null() { "GET" } else { "POST" })
            .uri(path)
            .header("host", "127.0.0.1")
            .header("origin", "http://127.0.0.1")
            .header("cookie", format!("jmux_auth={auth}"))
            .header("x-jmux-boot", &state.boot_id)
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
        let endpoint = path.split('/').next_back().unwrap().to_owned();
        async move {
            let response = app.oneshot(req).await.unwrap();
            let status = response.status();
            let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
            let value: Value = serde_json::from_slice(&bytes).unwrap_or_default();
            assert_eq!(
                status, expected,
                "接口 {endpoint} 错误码 {:?}",
                value["code"]
            );
            value
        }
    };
    let api = |path: &str, body: Value, status: u16| request(path, body, status, &token);
    let caps = api("/api/jmux/capabilities", Value::Null, 200).await;
    assert_eq!(caps["capabilities"]["taskTerminal"], true);
    assert_eq!(caps["capabilities"]["taskArchive"], true);
    let first = env::var("JMUX_TEST_CODEX_THREAD").unwrap();
    let base = "/api/jmux/codex-tasks";
    let create = "/api/providers/dedicated";
    let dir = crate::workspace::windows::page(&root, "~", 0, false, "").unwrap();
    let task = api(create, json!({
        "operationId":operation(),"kind":"codex","cli":"codex","name":"other-task",
        "prompt":"fixture-second","permission":"restricted","cwd":root,"directoryId":dir["directoryId"]
    }), 201).await;
    let second = task["data"]["id"].as_str().unwrap();
    assert_ne!(first, second);
    wait_for(client, second, "completed", 1).await;
    let terminal = |v: &Value| json!({"operationId":operation(),"attachment":v["attachment"],"expectedRoot":v["cwd"]});
    for (id, marker, unexpected) in [
        (&*first, "fixture-seed", "fixture-second"),
        (second, "fixture-second", "fixture-seed"),
    ] {
        let path = format!("{base}/{id}");
        let route = format!("{path}/terminal");
        let view = api(&path, Value::Null, 200).await;
        assert_eq!(view["cwd"], json!(root));
        request(&route, terminal(&view), 403, &outsider).await;
        let mut wrong = terminal(&view);
        wrong["expectedRoot"] = json!("C:\\outside");
        api(&route, wrong, 409).await;
        let mut stale = terminal(&view);
        stale["attachment"] = json!("stale");
        api(&route, stale, 409).await;
        let (a, b) = tokio::join!(
            api(&route, terminal(&view), 200),
            api(&route, terminal(&view), 200)
        );
        assert_eq!(a, b);
        assert_eq!(a["threadId"], id);
        let sid = a["id"].as_str().unwrap();
        assert!(state.terminals.connect(other.id, sid).is_none());
        let mut pipe = state.terminals.connect(owner.id, sid).unwrap();
        let mut output = Vec::new();
        tokio::time::timeout(Duration::from_secs(12), async {
            loop {
                output.extend(pipe.read().await.expect("CLI 提前退出"));
                let text = crate::screen::strip_ansi_sequences(&String::from_utf8_lossy(&output));
                assert!(!text.contains(unexpected));
                if text.contains(marker) {
                    break;
                }
                if output.len() > 128 * 1024 {
                    output.drain(..64 * 1024);
                }
            }
        })
        .await
        .expect("未回放指定线程的测试标识");
        let loaded = client
            .rpc("thread/loaded/list", json!({"limit":10}))
            .await
            .unwrap();
        assert!(loaded["data"].as_array().unwrap().iter().any(|v| v == id));
        assert_eq!(turns(client, id).await.len(), 1);
        let replay = terminal(&view);
        let again = api(&route, replay.clone(), 200).await;
        assert_eq!(a, again);
        api(
            &format!("{path}/release"),
            json!({"attachment":view["attachment"]}),
            204,
        )
        .await;
        api(&route, replay, 409).await;
    }
    let terminals = state.terminals.list(owner.id);
    assert_eq!(terminals.len(), 2);
    assert_ne!(terminals[0]["id"], terminals[1]["id"]);
    assert_eq!(state.terminals.occupied(owner.id), 2);
    let listing = api(create, Value::Null, 200).await;
    assert_eq!(listing["active"], 2);
    assert_eq!(listing["sessions"], json!([]));
    assert_eq!(
        client.catalog(None, false).await.unwrap()["tasks"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    println!("同目录两个线程的回放、复用、容量、目录、旧视图和账号隔离通过");
    assert!(state.terminals.confirm_exit(|list| list.len() == 2));
    tokio::time::timeout(Duration::from_secs(5), async {
        while !state.terminals.empty() {
            tokio::time::sleep(Duration::from_millis(30)).await
        }
    })
    .await
    .unwrap();
    let path = format!("{base}/{second}");
    let manage = format!("{path}/archived");
    let command = format!("{path}/commands");
    let change = |row: &Value, delete: bool| {
        json!({"operationId":operation(),"action":if delete{"delete"}else{"restore"},
        "confirmed":delete,"expectedRoot":root,"archiveRevision":row["archiveRevision"]})
    };
    api(&manage, change(&Value::Null, true), 409).await;
    for delete in [false, true] {
        let view = api(&path, Value::Null, 200).await;
        let archive = json!({"command":"archive","attachment":view["attachment"],"expectedRoot":view["cwd"],
            "expectedTurnId":null,"lastStoredTurnId":view["lastStoredTurnId"],"operationId":operation()});
        let mut bad = archive.clone();
        bad["attachment"] = json!("stale");
        api(&command, bad, 409).await;
        request(&command, archive.clone(), 403, &outsider).await;
        api(&command, archive, 200).await;
        let archived = api(&format!("{base}/catalog?archived=true"), Value::Null, 200).await;
        let row = &archived["tasks"][0];
        assert_eq!(row["id"], second);
        assert!(row["archiveRevision"].is_string());
        request(&manage, change(row, delete), 403, &outsider).await;
        let mut stale = change(row, delete);
        stale["archiveRevision"] = json!("unknown");
        api(&manage, stale, 409).await;
        if delete {
            let mut unconfirmed = change(row, true);
            unconfirmed["confirmed"] = json!(false);
            api(&manage, unconfirmed, 400).await;
            if overlap {
                let response = api(&manage, change(row, true), 409).await;
                assert_eq!(response["code"], "CODEX_HOME_CONFLICT");
                assert_eq!(
                    client.catalog(None, true).await.unwrap()["tasks"][0]["id"],
                    second
                );
                println!("重叠目录在删除前被拒绝，归档保留");
                drop((router, state));
                fs::remove_dir_all(db).unwrap();
                return;
            }
        }
        api(&manage, change(row, delete), 200).await;
        assert_eq!(
            client.catalog(None, true).await.unwrap()["tasks"],
            json!([])
        );
    }
    let final_page = client.catalog(None, false).await.unwrap();
    assert_eq!(final_page["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(final_page["tasks"][0]["id"], first);
    if let Ok(index) = fs::read_to_string(home.join("session_index.jsonl")) {
        assert!(!index.contains(second));
    }
    println!("未归档删除拒绝、归档、恢复与二次确认删除通过");
    drop((router, state));
    fs::remove_dir_all(db).unwrap();
}
