use super::*;
use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::Request,
};
use std::{env, fs, net::SocketAddr};
use tower::ServiceExt;

#[tokio::test]
#[ignore = "仅由 tests/windows_history.py 在临时工作区和隔离控制端点执行"]
async fn browse() {
    let (mut state, db) = crate::tests::test_state();
    std::sync::Arc::get_mut(&mut state).unwrap().codex = CodexTasks::new();
    let client = &state.codex;
    assert_eq!(
        client.socket_path,
        PathBuf::from(env::var_os("JMUX_TEST_CODEX_SOCKET").unwrap())
    );
    let owner = state.db.ensure_owner_user();
    let other = state
        .db
        .create_user("other", "disabled:passkey-only")
        .unwrap();
    let token = crate::auth::generate_token(&state, &owner, None);
    let outsider = crate::auth::generate_token(&state, &other, None);
    let session = crate::auth::get_authenticated_session(&state, &token).unwrap();
    let stored = env::var_os("JMUX_TEST_STORED").is_some();
    let id = env::var("JMUX_TEST_CODEX_THREAD").unwrap();
    let router = crate::build_router(state.clone());
    let request = |suffix: &str, auth: &str, view: Option<&str>, expected: u16| {
        let app = router.clone();
        let mut req = Request::builder()
            .method(if suffix.ends_with("/release") {
                "POST"
            } else {
                "GET"
            })
            .uri(format!("/api/jmux/codex-tasks{suffix}"))
            .header("host", "127.0.0.1")
            .header("origin", "http://127.0.0.1")
            .header("cookie", format!("jmux_auth={auth}"))
            .header("x-jmux-boot", &state.boot_id)
            .header("x-jmux-assets", crate::asset_revision())
            .header("x-jmux-protocol", "2");
        if let Some(view) = view {
            req = req.header("x-jmux-view", view);
        }
        let mut req = req
            .body(Body::from(json!({"attachment":view}).to_string()))
            .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 12345))));
        async move {
            let response = app.oneshot(req).await.unwrap();
            let status = response.status();
            let data = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
            let value = serde_json::from_slice::<Value>(&data).unwrap_or_default();
            assert_eq!(status, expected, "错误码 {:?}", value["code"]);
            value
        }
    };
    request("", &outsider, None, 403).await;
    let active = request("", &token, None, 200).await;
    let matches = |list: &Value| {
        list["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["id"] == id)
    };
    assert_eq!(matches(&active), !stored);
    assert!(matches(&request("/catalog", &token, None, 200).await));
    assert!(!matches(
        &request("/catalog?archived=true", &token, None, 200).await
    ));
    let path = format!("/{id}");
    request(&path, &outsider, None, 403).await;
    let snapshot = request(&path, &token, None, 200).await;
    assert_eq!(snapshot["id"], id);
    assert_eq!(snapshot["status"] == "notLoaded", stored);
    assert!(snapshot["messages"].as_array().unwrap().len() >= 2);
    assert!(snapshot["activeTurnId"].is_null());
    let view = snapshot["attachment"].as_str().unwrap();
    let cursor = snapshot["nextCursor"]
        .as_str()
        .expect("44 条消息应有历史游标");
    let cursor: String = cursor.bytes().map(|v| format!("%{v:02X}")).collect();
    let older = request(
        &format!("{path}/history?cursor={cursor}"),
        &token,
        Some(view),
        200,
    )
    .await;
    assert!(!older["messages"].as_array().unwrap().is_empty());
    assert!(older["messages"]
        .as_array()
        .unwrap()
        .iter()
        .all(|row| !snapshot["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|newer| row["id"] == newer["id"])));
    let rt = state.codex.registry.bound(&session, &id, view).unwrap();
    assert_eq!(rt.subscribed.get().is_some(), !stored);
    let req = json!({"threadId":id,"attachment":view,"protocolVersion":1,"revision":snapshot["revision"]});
    let (sub, _) = events::Subscription::open(&state, session.clone(), &req).unwrap();
    assert!(sub.valid());
    request(&path, &token, Some("wrong"), 409).await;
    request(
        &format!("{path}/history?cursor=invalid"),
        &token,
        Some("wrong"),
        409,
    )
    .await;
    request(
        &format!("{path}/history?cursor=x&attachment=wrong"),
        &token,
        Some(view),
        400,
    )
    .await;
    let page = request(&path, &token, Some(view), 200).await;
    assert_eq!(page["attachment"], view);
    assert_eq!(page["lastStoredTurnId"], snapshot["lastStoredTurnId"]);
    request(&format!("{path}/release"), &token, Some(view), 204).await;
    assert!(!sub.valid());
    assert_eq!(matches(&request("", &token, None, 200).await), !stored);
    assert_eq!(rt.subscribed.get().is_some(), !stored);

    let root = crate::config::workspace_home();
    let left = root.join("项目 甲/同名");
    let right = root.join("项目 乙/同名");
    fs::create_dir_all(&left).unwrap();
    fs::create_dir_all(&right).unwrap();
    let second = uuid::Uuid::new_v4().to_string();
    let outside = uuid::Uuid::new_v4().to_string();
    let rows = json!({"data":[{"id":id,"cwd":left},{"id":id,"cwd":left},{"id":second,"cwd":right},{"id":outside,"cwd":root.parent(),"preview":"not-visible"}]});
    let tasks = authorized_rows(&client.registry, &rows, None).unwrap();
    assert_eq!(tasks.len(), 2);
    assert_ne!(tasks[0]["cwd"], tasks[1]["cwd"]);
    assert!(!json!(tasks).to_string().contains("not-visible"));
    let extra = client
        .registry
        .open(&client.socket_path, &session, &second)
        .await
        .unwrap();
    assert!(extra
        .pin_workspace(root.parent().unwrap().to_str().unwrap())
        .is_err());
    extra.pin_workspace(left.to_str().unwrap()).unwrap();
    assert!(extra.pin_workspace(right.to_str().unwrap()).is_err());
    let prior = extra.bind(&session).unwrap();
    fs::rename(&left, left.with_file_name("old")).unwrap();
    fs::create_dir(&left).unwrap();
    assert!(extra.verify(&session, &prior).is_err());
    drop((router, state));
    fs::remove_dir_all(db).unwrap();
    println!("已保存状态 {stored}，列表、详情、账户拒绝、目录替换、订阅和释放通过");
}
