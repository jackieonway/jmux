use super::*;
use crate::windows_mirror as mirror;
use std::{env, fs, process::Command};

#[test]
fn local_source() {
    if let Ok(provider) = env::var("JMUX_TEST_MIRROR_ACTOR") {
        let args = vec!["mirror".into(), "start".into(), provider];
        assert_eq!(
            tokio::runtime::Runtime::new()
                .unwrap()
                .block_on(cli::run(&args)),
            0
        );
    }
}

struct Source(std::process::Child);
impl Drop for Source {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
async fn mirror_contract() {
    if env::var_os("JMUX_TEST_MIRROR_PARENT").is_none() {
        let root = env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let pkg = root.join("node_modules/@anthropic-ai/claude-code");
        fs::create_dir_all(&pkg).unwrap();
        fs::write(
            pkg.join("package.json"),
            r#"{"name":"@anthropic-ai/claude-code","bin":{"claude":"cli.js"}}"#,
        )
        .unwrap();
        fs::write(pkg.join("cli.js"),r#"
const fs=require("node:fs");
if(!process.stdin.isTTY || !process.stdout.isTTY || Object.keys(process.env).some(k=>k.startsWith("JMUX_")))process.exit(3);
process.stdin.setRawMode(true);
process.stdin.on('data',b=>fs.appendFileSync("input","unexpected"));
const size=()=>fs.writeFileSync("size",process.stdout.columns+"x"+process.stdout.rows);
size();process.stdout.on("resize",size);
process.stdout.write("MIRROR-READY");
let sent=false;
setInterval(()=>{if(fs.existsSync("exit"))process.exit();if(!sent&&fs.existsSync("refresh")){sent=true;process.stdout.write("MIRROR-REFRESH")}},60);
"#).unwrap();
        let codex = root.join("node_modules/@openai/codex");
        fs::create_dir_all(codex.join("bin")).unwrap();
        fs::write(
            codex.join("package.json"),
            r#"{"name":"@openai/codex","bin":{"codex":"bin/codex.js"}}"#,
        )
        .unwrap();
        fs::copy(pkg.join("cli.js"), codex.join("bin/codex.js")).unwrap();
        let status = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::windows_shell_test::mirrors::mirror_contract",
                "--nocapture",
            ])
            .env("HOME", &root)
            .env("USERPROFILE", &root)
            .env("CLAUDE_CONFIG_DIR", &root)
            .env("JMUX_DATA_DIR", root.join("data"))
            .env("JMUX_TEST_MIRROR_PARENT", &root)
            .env("JMUX_WORKSPACE_HOME", &root)
            .env_remove("JMUX_WORKSPACE_ROOTS")
            .env("JMUX_CLI_PATH", &root)
            .env_remove("JMUX_ENV_FILE")
            .env_remove("DATABASE_PATH")
            .env("JMUX_READ_ONLY", "0")
            .env("JMUX_TERMINAL_WRITE", "0")
            .env("JMUX_PREFERENCES", "1")
            .env("JMUX_MIRROR_READ", "1")
            .status()
            .unwrap();
        fs::remove_dir_all(root).unwrap();
        assert!(status.success());
        return;
    }
    tokio::time::timeout(Duration::from_secs(55), exercise_mirrors())
        .await
        .unwrap();
}

async fn exercise_mirrors() {
    let root = std::path::PathBuf::from(env::var_os("JMUX_TEST_MIRROR_PARENT").unwrap());
    windows_data::prepare(true).unwrap();
    let (mut state, dir) = test_state();
    Arc::get_mut(&mut state).unwrap().db = db::Db::open(&config::database_path()).unwrap();
    let owner = state.db.ensure_owner_user();
    let credential = |id: &str| {
        let (code, _, _) = state.db.create_pairing_token(60000);
        state
            .db
            .consume_pairing_token_and_create_credential(&code, id, b"fixture", 0, id, &[])
            .unwrap();
        auth::generate_token(&state, &owner, Some(id.into()))
    };
    let a = credential("mirror-one");
    let b = credential("mirror-two");
    let router = build_router(state.clone());
    let origin = "http://127.0.0.1";
    let signed = |method: &str, path: &str, body: Value| {
        let mut req = request(method, path);
        for (k, v) in [
            ("origin", origin),
            ("x-jmux-boot", state.boot_id.as_str()),
            ("x-jmux-assets", asset_revision()),
            ("x-jmux-protocol", "2"),
        ] {
            req.headers_mut().insert(k, v.parse().unwrap());
        }
        req.headers_mut()
            .insert("cookie", format!("jmux_auth={b}").parse().unwrap());
        if !body.is_null() {
            *req.body_mut() = Body::from(body.to_string())
        }
        req
    };
    let (tx, rx) = tokio::sync::mpsc::channel(5);
    let app = router
        .clone()
        .layer(Extension(ConnectInfo(SocketAddr::from((
            [127, 0, 0, 1],
            12345,
        )))));
    let server = tokio::spawn(async move { axum::serve(Local(rx), app).await.unwrap() });
    let get = |path: String| {
        let app = router.clone();
        let req = signed("GET", &path, Value::Null);
        async move {
            let (code, data) = call(&app, req).await;
            assert_eq!(code, 200, "{path}");
            serde_json::from_str::<Value>(&data).unwrap()
        }
    };
    let list = "/api/jmux/sessions";
    let caps = get("/api/jmux/capabilities".into()).await;
    assert_eq!(caps["capabilities"]["mirrorRead"], true);
    assert_eq!(caps["capabilities"]["tmuxDiscovery"], false);
    assert_eq!(caps["capabilities"]["terminalWrite"], false);
    assert_eq!(get(list.into()).await["sessions"], json!([]));
    let source = |provider: &str| {
        let mut cmd = if let Some(exe) = env::var_os("JMUX_TEST_MIRROR_BINARY") {
            let mut c = Command::new(exe);
            c.args(["mirror", "start", provider]);
            c
        } else {
            let mut c = Command::new(env::current_exe().unwrap());
            c.args([
                "--exact",
                "tests::windows_shell_test::mirrors::local_source",
            ]);
            c.env("JMUX_TEST_MIRROR_ACTOR", provider);
            c
        };
        Source(cmd.spawn().unwrap())
    };
    let mut desktop = source("claude");
    let live = |state: Arc<AppState>| async move {
        loop {
            if let Some(row) = mirror::list(&state.db, owner.id)
                .unwrap()
                .into_iter()
                .next()
            {
                let id = row["id"].as_str().unwrap();
                if mirror::snapshot(&state.db, owner.id, id, &row["generation"])
                    .is_some_and(|s| s.contains("MIRROR-READY"))
                {
                    return row;
                }
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
    };
    let row = live(state.clone()).await;
    let id = row["id"].as_str().unwrap();
    let detail = format!("{list}/{id}/detail");
    assert_eq!(get(detail.clone()).await["session"], row);
    assert!(row["tmux"].is_null());
    assert!(mirror::row(&state.db, owner.id + 1, id).is_none());
    assert_eq!(state.terminals.occupied(owner.id), 0);
    let init = json!({"type":"init","mode":"mirror","sessionId":id,"generation":row["generation"],
        "shellProtocolVersion":1,"bootId":state.boot_id,"assetRevision":asset_revision()});
    for field in ["bootId", "assetRevision", "generation", "sessionId"] {
        let mut fake = init.clone();
        fake[field] = json!("fake");
        let mut ws = attach(&tx, &a, origin, &fake).await.unwrap();
        assert!(!matches!(
            ws.next().await,
            Some(Ok(Message::Text(_) | Message::Binary(_)))
        ));
    }
    let mut reader = attach(&tx, &a, origin, &init).await.unwrap();
    wait_for(&mut reader, "MIRROR-READY").await;
    fs::write(root.join("refresh"), "").unwrap();
    wait_for(&mut reader, "MIRROR-REFRESH").await;
    let size = fs::read(root.join("size")).unwrap();
    for frame in [
        json!({"type":"input","data":"bad"}),
        json!({"type":"resize","cols":387,"rows":119}),
        json!({"type":"rename","title":"bad","sessionId":id}),
        json!({"type":"close","sessionId":id}),
        json!({"type":"approval","approved":true}),
    ] {
        let mut ws = attach(&tx, &b, origin, &init).await.unwrap();
        wait_for(&mut ws, "MIRROR-READY").await;
        send(&mut ws, frame).await;
        wait_for(&mut ws, "SHARED_READ_ONLY").await;
    }
    for (method, suffix) in [
        ("POST", "input"),
        ("POST", "close"),
        ("PUT", "alias"),
        ("POST", "prompt"),
    ] {
        assert_eq!(
            call(
                &router,
                signed(method, &format!("{list}/{id}/{suffix}"), json!({}))
            )
            .await
            .0,
            403
        );
    }
    assert!(!root.join("input").exists());
    assert_eq!(size, fs::read(root.join("size")).unwrap());
    assert!(desktop.0.try_wait().unwrap().is_none());
    assert_eq!(
        call(
            &router,
            signed("DELETE", "/api/auth/devices/mirror-one", Value::Null)
        )
        .await
        .0,
        200
    );
    assert_closed(reader).await;
    let mut observer = attach(&tx, &b, origin, &init).await.unwrap();
    wait_for(&mut observer, "MIRROR-READY").await;
    let archive = |generation: &Value, archived: bool| {
        signed(
            "PUT",
            "/api/jmux/claude/archive",
            json!({"id":id,"kind":"session","generation":generation,"archived":archived}),
        )
    };
    assert_eq!(
        call(&router, archive(&json!({"epoch":"stale"}), true))
            .await
            .0,
        404
    );
    assert_eq!(
        call(&router, archive(&row["generation"], true)).await.0,
        200
    );
    assert_eq!(get(list.into()).await["sessions"][0]["archived"], true);
    let key = format!("mirror:{}:{id}", owner.id);
    let raw = state.db.get_config(&key).unwrap();
    let other_db = db::Db::open(&dir.join("other.db")).unwrap();
    other_db.set_config(&key, &raw);
    assert!(mirror::row(&other_db, owner.id, id).is_none());
    drop(other_db);
    let _next = mirror::rotate_fixture(&state.db, owner.id, id);
    assert_closed(observer).await;
    let rows = get(list.into()).await;
    assert_eq!(rows["sessions"].as_array().unwrap().len(), 2);
    assert_eq!(rows["sessions"][0]["archived"], false);
    assert_eq!(rows["sessions"][1]["archiveOnly"], true);
    let mut next_init = init.clone();
    next_init["generation"] = rows["sessions"][0]["generation"].clone();
    assert_eq!(
        call(&router, archive(&next_init["generation"], true))
            .await
            .0,
        200
    );
    assert_eq!(
        call(&router, archive(&next_init["generation"], false))
            .await
            .0,
        200
    );
    assert_eq!(
        call(&router, archive(&row["generation"], false)).await.0,
        200
    );
    let mut observer = attach(&tx, &b, origin, &next_init).await.unwrap();
    wait_for(&mut observer, "NEXT-GENERATION").await;
    assert_eq!(
        cli::run(&["mirror".into(), "remove".into(), id.into()]).await,
        0
    );
    assert_closed(observer).await;
    assert!(desktop.0.try_wait().unwrap().is_none());
    assert_eq!(
        call(&router, signed("GET", &detail, Value::Null)).await.0,
        404
    );
    fs::write(root.join("exit"), "").unwrap();
    while desktop.0.try_wait().unwrap().is_none() {
        tokio::time::sleep(Duration::from_millis(40)).await
    }
    fs::remove_file(root.join("exit")).unwrap();
    let mut other = source("codex");
    let second = live(state.clone()).await;
    assert_eq!(second["provider"], "codex");
    let mut init = init;
    init["sessionId"] = second["id"].clone();
    init["generation"] = second["generation"].clone();
    let mut ws = attach(&tx, &b, origin, &init).await.unwrap();
    wait_for(&mut ws, "MIRROR-READY").await;
    other.0.kill().unwrap();
    other.0.wait().unwrap();
    assert_closed(ws).await;
    assert_eq!(get(list.into()).await["sessions"], json!([]));
    server.abort();
    let _ = server.await;
    drop((router, state));
    fs::remove_dir_all(dir).unwrap();
}
async fn assert_closed(mut ws: Socket) {
    tokio::time::timeout(Duration::from_secs(3), async {
        while let Some(Ok(m)) = ws.next().await {
            assert!(!m.is_text() && !m.is_binary())
        }
    })
    .await
    .unwrap()
}
