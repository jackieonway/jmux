use super::*;
use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::Request,
    Router,
};
use std::net::SocketAddr;
use tower::ServiceExt;

const BASE: &str = "/api/jmux/codex-remote";

async fn get(app: &Router, token: &str, path: &str) -> (u16, Value) {
    let req = Request::builder()
        .uri(path)
        .header("host", "127.0.0.1")
        .header("cookie", format!("jmux_auth={token}"))
        .extension(ConnectInfo(
            "127.0.0.1:10000".parse::<SocketAddr>().unwrap(),
        ))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status().as_u16();
    assert_eq!(res.headers()["cache-control"], "no-store");
    let bytes = to_bytes(res.into_body(), 5 * 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}
fn paired(state: &AppState) -> String {
    let owner = state.db.ensure_owner_user();
    let (code, _, _) = state.db.create_pairing_token(60000);
    state
        .db
        .consume_pairing_token_and_create_credential(&code, "pair", b"fixture", 0, "pair", &[])
        .unwrap();
    crate::auth::generate_token(state, &owner, Some("pair".into()))
}

#[tokio::test]
async fn remote_routes() {
    let key = digest(json!(["workspace", "h", "/project", null]));
    if std::env::var_os("JMUX_REMOTE_TEST_CHILD").is_none() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&dir).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "codex::remote::routes_test::remote_routes"])
            .env("JMUX_REMOTE_TEST_CHILD", "1")
            .env("JMUX_WORKSPACE_HOME", &dir)
            .env_remove("JMUX_WORKSPACE_ROOTS")
            .env("JMUX_CODEX_REMOTE_WORKSPACES", &key)
            .status()
            .unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert!(status.success());
        return;
    }
    let (mut state, dir) = crate::tests::test_state();
    let home = dir.join(".codex");
    std::fs::create_dir(&home).unwrap();
    Arc::get_mut(&mut state).unwrap().codex.socket_path =
        home.join("app-server-control/control.sock");
    let path = home.join(".codex-global-state.json");
    std::fs::write(
        &path,
        json!({"remote-projects":[
        {"hostId":"h","remotePath":"/project","label":"A"},
        {"hostId":"h","remotePath":"/private","label":"B"}]})
        .to_string(),
    )
    .unwrap();
    let token = paired(&state);
    let app = crate::build_router(state.clone());
    assert_eq!(get(&app, "", BASE).await.0, 401);
    let unpaired = crate::auth::generate_token(&state, &state.db.ensure_owner_user(), None);
    assert_eq!(get(&app, &unpaired, BASE).await.0, 404);
    let (status, data) = get(&app, &token, BASE).await;
    assert_eq!(status, 200);
    let w = data["workspaces"].as_array().unwrap();
    assert_eq!(w.len(), 1);
    assert_eq!(w[0]["id"], key);
    assert_eq!(w[0]["available"], false);
    assert!(w[0]["path"].is_null());
    let summary = format!("{BASE}/summary/{key}");
    assert_eq!(get(&app, "", &summary).await.0, 401);
    assert_eq!(get(&app, &unpaired, &summary).await.0, 404);
    assert_eq!(get(&app, &token, &summary).await.0, 404);
    for suffix in [
        key.clone(),
        digest(json!(["workspace", "h", "/private", null])),
        format!("{key}/invalid"),
    ] {
        assert_eq!(get(&app, &token, &format!("{BASE}/{suffix}")).await.0, 404);
    }
    // 仅此隔离子进程更改授权，不连接测试主机。
    let host = json!({"hostId":"h","source":"codex-managed","hostname":"user@fixture.invalid","sshPort":22,"identity":r"C:\fixture\key"});
    std::fs::write(
        &path,
        json!({"remote-projects":[{"hostId":"h","remotePath":"/project"}],
               "codex-managed-remote-connections":[host]})
        .to_string(),
    )
    .unwrap();
    let source = catalog::load(&home).unwrap().remove(0);
    std::env::set_var("JMUX_CODEX_REMOTE_WORKSPACES", &source.id);
    std::env::set_var(
        "JMUX_CODEX_REMOTE_ROOTS",
        json!([{"workspaceId":source.id,"path":"/"}]).to_string(),
    );
    let roots = catalog::load(&home).unwrap();
    assert_eq!(roots.len(), 2);
    assert_eq!(roots[1].cwd, "/");
    assert_ne!(roots[1].id, source.id);
    let view = get(&app, &token, BASE).await.1;
    assert_eq!(view["workspaces"].as_array().unwrap().len(), 1);
    assert!(view["workspaces"][0]["path"].is_null());
    std::env::set_var("JMUX_CODEX_REMOTE_WORKSPACES", &roots[1].id);
    let root = get(&app, &token, BASE).await.1;
    assert_eq!(root["workspaces"][0]["id"], roots[1].id);
    assert_eq!(root["workspaces"][0]["writable"], false);
    std::env::remove_var("JMUX_CODEX_REMOTE_ROOTS");
    assert_eq!(get(&app, &token, BASE).await.1["workspaces"], json!([]));
    // 只在同一主机、当前项目和目标根均获授权时，才允许解析已记录图片的目录。
    let mut other = host.clone();
    other["hostId"] = json!("other");
    other["hostname"] = json!("user@other.invalid");
    let projects = json!({
        "remote-projects":[{"hostId":"h","remotePath":"/project"},{"hostId":"other","remotePath":"/"}],
        "codex-managed-remote-connections":[host,other]
    });
    std::fs::write(&path, projects.to_string()).unwrap();
    let remote = catalog::load(&home).unwrap();
    let scope = Scope::for_folder(&state.codex, &source, &source.cwd).unwrap();
    let image = "/mnt/c/Temp/image.png";
    std::env::set_var("JMUX_TASK_WRITE", "1");
    std::env::set_var("JMUX_READ_ONLY", "0");
    let pair = format!("{},{}", source.id, remote[1].id);
    std::env::set_var("JMUX_CODEX_REMOTE_WORKSPACES", &pair);
    std::env::set_var("JMUX_CODEX_REMOTE_CONTROL", &pair);
    assert!(scope.image_root(image).is_none());
    std::env::set_var(
        "JMUX_CODEX_REMOTE_ROOTS",
        json!([{"workspaceId":source.id,"path":"/"}]).to_string(),
    );
    let all = format!("{pair},{}", roots[1].id);
    std::env::set_var("JMUX_CODEX_REMOTE_WORKSPACES", &all);
    assert!(scope.image_root(image).is_none());
    std::env::set_var("JMUX_CODEX_REMOTE_CONTROL", &all);
    assert_eq!(
        scope.image_root(image),
        Some((roots[1].id.clone(), "/".into()))
    );
    assert!(scope.image_root("/mnt/c/../other.png").is_none());
    assert!(scope.image_root("/home/user/.codex/other.png").is_none());
    std::env::set_var("JMUX_CODEX_REMOTE_WORKSPACES", &pair);
    assert!(scope.image_root(image).is_none());
    let link = home.join("link");
    std::fs::hard_link(&path, &link).unwrap();
    assert_eq!(get(&app, &token, BASE).await.0, 503);
    state.db.revoke_credential("pair").unwrap().unwrap();
    assert_eq!(get(&app, &token, BASE).await.0, 401);
    assert_eq!(get(&app, &token, &summary).await.0, 401);
    drop(app);
    drop(state);
    std::fs::remove_dir_all(dir).unwrap();
}
