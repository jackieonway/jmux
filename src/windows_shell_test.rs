// 使用 Axum 自定义 Listener 验证完整 Upgrade 与帧处理，不依赖系统端口。
use super::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::io::DuplexStream;
use tokio_tungstenite::{
    client_async,
    tungstenite::{client::IntoClientRequest, Message},
    WebSocketStream,
};

struct Local(tokio::sync::mpsc::Receiver<DuplexStream>);
impl axum::serve::Listener for Local {
    type Io = DuplexStream;
    type Addr = ();
    async fn accept(&mut self) -> (DuplexStream, ()) {
        match self.0.recv().await {
            Some(s) => (s, ()),
            None => std::future::pending().await,
        }
    }
    fn local_addr(&self) -> std::io::Result<()> {
        Ok(())
    }
}
type Socket = WebSocketStream<DuplexStream>;
async fn attach(
    tx: &tokio::sync::mpsc::Sender<DuplexStream>,
    token: &str,
    origin: &str,
    init: &Value,
) -> Result<Socket, tokio_tungstenite::tungstenite::Error> {
    let (server, client) = tokio::io::duplex(65536);
    tx.send(server).await.unwrap();
    let mut req = "ws://127.0.0.1/shell".into_client_request().unwrap();
    req.headers_mut().insert("origin", origin.parse().unwrap());
    req.headers_mut()
        .insert("cookie", format!("jmux_auth={token}").parse().unwrap());
    let (mut ws, _) = client_async(req, client).await?;
    ws.send(Message::Text(init.to_string().into())).await?;
    Ok(ws)
}
async fn send(ws: &mut Socket, v: Value) {
    ws.send(Message::Text(v.to_string().into())).await.unwrap()
}
async fn wait_for(ws: &mut Socket, s: &str) {
    let mut seen = String::new();
    while let Some(Ok(m)) = ws.next().await {
        seen.push_str(&String::from_utf8_lossy(&m.into_data()));
        if seen.contains(s) {
            return;
        }
    }
    panic!("未收到夹具响应 {s}")
}

#[tokio::test]
async fn shell_contract() {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    if std::env::var_os("JMUX_TEST_SHELL_CHILD").is_none() {
        let home = root.join("工作区 甲");
        let extra = root.join("工作区 乙");
        for base in [&home, &extra] {
            std::fs::create_dir_all(base.join("同名 项目")).unwrap();
        }
        let pkg = root.join("node_modules/@openai/codex");
        std::fs::create_dir_all(pkg.join("bin")).unwrap();
        std::fs::write(
            pkg.join("package.json"),
            r#"{"name":"@openai/codex","bin":{"codex":"bin/codex.js"}}"#,
        )
        .unwrap();
        std::fs::write(pkg.join("bin/codex.js"),r#"if(!require('fs').existsSync('selected-root'))process.exit(2);process.stdin.setRawMode(true);process.stdin.on('data',b=>process.stdout.write('ECHO='+b+';'));process.stdout.write('TTY-READY')"#).unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::windows_shell_test::shell_contract"])
            .env("JMUX_CLI_PATH", &root)
            .env("JMUX_WORKSPACE_HOME", &home)
            .env("JMUX_WORKSPACE_ROOTS", json!([extra]).to_string())
            .env("JMUX_TEST_SHELL_CHILD", "1")
            .env("JMUX_READ_ONLY", "0")
            .env("JMUX_TERMINAL_WRITE", "1")
            .status()
            .unwrap();
        std::fs::remove_dir_all(root).unwrap();
        assert!(result.success());
        return;
    }
    tokio::time::timeout(Duration::from_secs(30), exercise())
        .await
        .unwrap()
}

async fn exercise() {
    let (state, dir) = test_state();
    let user = state.db.ensure_owner_user();
    let issue = |id: &str| {
        let (code, _, _) = state.db.create_pairing_token(60000);
        state
            .db
            .consume_pairing_token_and_create_credential(&code, id, b"fixture", 0, id, &[])
            .unwrap();
        auth::generate_token(&state, &user, Some(id.into()))
    };
    let a = issue("device-one");
    let b = issue("device-two");
    let router = build_router(state.clone());
    let origin = "http://127.0.0.1";
    let signed = |method: &str, path: &str, token: &str| {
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
            .insert("cookie", format!("jmux_auth={token}").parse().unwrap());
        req
    };
    let (status, body) = call(
        &router,
        signed(
            "GET",
            "/api/providers/fs/dir-suggestions?scope=account&prefix=~",
            &a,
        ),
    )
    .await;
    assert_eq!(status, 200);
    let page = serde_json::from_str::<Value>(&body).unwrap()["data"].clone();
    assert_eq!(
        page["current"],
        std::env::var("JMUX_WORKSPACE_HOME").unwrap()
    );
    let extra = &page["roots"][1];
    let id = extra["id"].as_str().unwrap();
    let project = std::path::PathBuf::from(extra["path"].as_str().unwrap()).join("同名 项目");
    let encoded: String = project
        .to_str()
        .unwrap()
        .bytes()
        .map(|v| format!("%{v:02X}"))
        .collect();
    let path = format!("/api/providers/fs/dir-suggestions?scope=account&prefix={encoded}");
    // account 不能从主根越界，即便该路径另有显式授权。
    assert_eq!(call(&router, signed("GET", &path, &a)).await.0, 400);
    let path = format!("{path}&rootId={id}");
    let browse = || async {
        let (status, body) = call(&router, signed("GET", &path, &a)).await;
        assert_eq!(status, 200);
        let data = serde_json::from_str::<Value>(&body).unwrap()["data"].clone();
        assert_eq!(data["current"], json!(project));
        json!({"kind":"terminal","cli":"codex","name":"fixture","operationId":uuid::Uuid::new_v4().to_string(),
            "cwd":data["current"],"rootId":data["rootId"],"directoryId":data["directoryId"],"prompt":"中 & text"})
    };
    let old = browse().await;
    std::fs::rename(&project, project.with_file_name("old")).unwrap();
    std::fs::create_dir(&project).unwrap();
    std::fs::write(project.join("selected-root"), "").unwrap();
    let payload = browse().await;
    assert_ne!(old["directoryId"], payload["directoryId"]);
    let mut invalid = payload.clone();
    invalid["rootId"] = json!("unknown");
    for bad in [old, invalid] {
        let mut req = signed("POST", "/api/providers/dedicated", &a);
        *req.body_mut() = Body::from(bad.to_string());
        let (status, body) = call(&router, req).await;
        assert_eq!(status, 409, "{body}");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["code"],
            "WORKSPACE_CHANGED"
        );
        assert!(state.terminals.list(user.id).is_empty());
    }
    let mut id = String::new();
    for _ in 0..2 {
        let mut req = signed("POST", "/api/providers/dedicated", &a);
        *req.body_mut() = Body::from(payload.to_string());
        let (status, body) = call(&router, req).await;
        assert_eq!(status, 201, "{body}");
        let v = serde_json::from_str::<Value>(&body).unwrap();
        assert_eq!(v["data"]["kind"], "terminal");
        let got = v["data"]["id"].as_str().unwrap();
        assert!(id.is_empty() || id == got);
        id = got.into();
    }
    assert_eq!(state.terminals.list(user.id).len(), 1);
    let (tx, rx) = tokio::sync::mpsc::channel(2);
    let app = router
        .clone()
        .layer(Extension(ConnectInfo(SocketAddr::from((
            [127, 0, 0, 1],
            12345,
        )))));
    let server = tokio::spawn(async move {
        axum::serve(Local(rx), app.into_make_service())
            .await
            .unwrap()
    });
    let init = json!({"type":"init","mode":"dedicated","shellProtocolVersion":2,"sessionId":id,"assetRevision":asset_revision(),"bootId":state.boot_id});
    assert!(
        matches!(attach(&tx,&a,"https://bad.invalid",&init).await,Err(tokio_tungstenite::tungstenite::Error::Http(r)) if r.status()==403)
    );
    let mut wrong = init.clone();
    wrong["purpose"] = json!("claude");
    let mut refused=attach(&tx,&a,origin,&wrong).await.unwrap();
    wait_for(&mut refused,"TRANSCRIPT_UNAVAILABLE").await;
    for k in ["bootId", "assetRevision", "shellProtocolVersion"] {
        let mut stale = init.clone();
        stale[k] = json!("old");
        let mut ws = attach(&tx, &a, origin, &stale).await.unwrap();
        assert!(!matches!(ws.next().await, Some(Ok(Message::Text(_)))));
    }
    for bad in [
        json!({"type":"resize","cols":1,"rows":10}),
        json!({"type":"input","data":"x".repeat(16385)}),
        json!({"type":"close","sessionId":"wrong"}),
    ] {
        let mut ws = attach(&tx, &a, origin, &init).await.unwrap();
        wait_for(&mut ws, "TTY-READY").await;
        send(&mut ws, bad).await;
        while let Some(Ok(m)) = ws.next().await {
            assert!(!m.is_text() && !m.is_binary())
        }
    }
    let mut first = attach(&tx, &a, origin, &init).await.unwrap();
    wait_for(&mut first, "TTY-READY").await;
    let mut busy = attach(&tx, &b, origin, &init).await.unwrap();
    wait_for(&mut busy, r#""SESSION_BUSY""#).await;
    send(&mut first, json!({"type":"probe"})).await;
    wait_for(&mut first, "alive").await;
    send(
        &mut first,
        json!({"type":"rename","sessionId":id,"title":"新名字"}),
    )
    .await;
    wait_for(&mut first, "\"ok\":true").await;
    assert_eq!(
        call(
            &router,
            signed("DELETE", "/api/auth/devices/device-one", &b)
        )
        .await
        .0,
        200
    );
    while let Some(Ok(m)) = first.next().await {
        assert!(!m.is_text() && !m.is_binary())
    }
    let mut second = attach(&tx, &b, origin, &init).await.unwrap();
    wait_for(&mut second, "TTY-READY").await;
    let (server_side, client_side) = tokio::io::duplex(65536);
    tx.send(server_side).await.unwrap();
    let mut req = "ws://127.0.0.1/ws".into_client_request().unwrap();
    req.headers_mut().insert("origin", origin.parse().unwrap());
    req.headers_mut().insert("cookie", format!("jmux_auth={b}").parse().unwrap());
    let (mut events, _) = client_async(req, client_side).await.unwrap();
    assert!(events.next().await.unwrap().unwrap().is_text());
    state.set_paused(true).unwrap();
    tokio::time::timeout(Duration::from_secs(3), async {
        while let Some(Ok(frame)) = events.next().await {
            if frame.is_close(){break}
        }
    }).await.expect("暂停后事件连接未关闭");
    assert_eq!(call(&router, signed("GET", "/health", &b)).await.0, 200);
    for path in ["/api/jmux/capabilities", "/api/auth/status", "/shell", "/ws"] {
        assert_eq!(call(&router, signed("GET", path, &b)).await.0, 503);
    }
    while let Some(Ok(m)) = second.next().await {
        assert!(!m.is_text() && !m.is_binary());
    }
    assert_eq!(state.terminals.list(user.id).len(), 1);
    state.set_paused(false).unwrap();
    assert_eq!(call(&router, signed("GET", "/api/jmux/capabilities", &b)).await.0, 401);
    let renewed = auth::generate_token(&state, &user, Some("device-two".into()));
    let mut second = attach(&tx, &renewed, origin, &init).await.unwrap();
    wait_for(&mut second, "TTY-READY").await;
    send(&mut second, json!({"type":"input","data":"q"})).await;
    wait_for(&mut second, "ECHO=q;").await;
    send(&mut second, json!({"type":"close","sessionId":id})).await;
    while !state.terminals.list(user.id).is_empty() {
        tokio::time::sleep(Duration::from_millis(10)).await
    }
    wait_for(&mut second, "SESSION_EXITED").await;
    let mut gone = attach(&tx, &renewed, origin, &init).await.unwrap();
    wait_for(&mut gone, "SESSION_GONE").await;
    drop((first, second, busy, gone));
    server.abort();
    let _ = server.await;
    drop((router, state));
    tokio::time::sleep(Duration::from_millis(50)).await;
    std::fs::remove_dir_all(dir).unwrap();
}

mod mirrors {
    include!("windows_mirror_test.rs");
}

/// 在原生测试程序内使用与线上一致的路由和托盘。每个 HTTP 请求走一个
/// DuplexStream。夹具父进程负责隔离的 TLS 端点，正式程序不提供该入口。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "由 tests/windows_wizard.py 在私有临时目录创建"]
async fn tray_fixture() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use std::io::BufRead;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    assert_eq!(std::env::var("JMUX_WIZARD_FIXTURE").as_deref(), Ok("1"));
    windows_data::verify_env().unwrap();
    config::load_env_file();
    let mut config = config::require_production_config().unwrap();
    // 模拟只允许异机 frpc 接入的固定网卡。所有流量仍通过测试专用内存监听器。
    config.bind_host = "192.0.2.20".into();
    config.trusted_proxies = vec!["192.0.2.1".into()];
    assert!(config
        .public_origin
        .as_deref()
        .unwrap()
        .starts_with("https://localhost:"));
    let _lock = windows_tray::claim(true, &["--native".into()])
        .unwrap()
        .unwrap();
    let db = db::Db::open(&config::database_path()).unwrap();
    let state = Arc::new(AppState::new(db, config));
    let app = build_router(state.clone()).layer(Extension(ConnectInfo(SocketAddr::from((
        [192, 0, 2, 1],
        50001,
    )))));
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let server = tokio::spawn(async move {
        axum::serve(Local(rx), app.into_make_service())
            .await
            .unwrap()
    });
    windows_tray::ready(&state, "127.0.0.1");
    println!("READY");
    for line in std::io::stdin().lock().lines() {
        let raw = STANDARD.decode(line.unwrap()).unwrap();
        let (mut client, server) = tokio::io::duplex(65536);
        tx.send(server).await.unwrap();
        client.write_all(&raw).await.unwrap();
        let mut out = Vec::new();
        tokio::time::timeout(Duration::from_secs(10), client.read_to_end(&mut out))
            .await
            .unwrap()
            .unwrap();
        println!("REPLY {}", STANDARD.encode(out));
    }
    server.abort();
}
