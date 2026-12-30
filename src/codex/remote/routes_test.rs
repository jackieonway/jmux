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
    request(app, token, path, None).await
}

async fn request(
    app: &Router,
    token: &str,
    path: &str,
    post: Option<(&str, Value)>,
) -> (u16, Value) {
    let mut req = Request::builder();
    let body = if let Some((boot, mut body)) = post {
        if body.get("operationId").is_none() {
            body["operationId"] = json!(uuid::Uuid::new_v4().to_string());
        }
        req = req
            .method("POST")
            .header("origin", "http://127.0.0.1")
            .header("x-jmux-boot", boot)
            .header("x-jmux-assets", crate::asset_revision())
            .header(
                "x-jmux-protocol",
                crate::config::PROTOCOL_VERSION.to_string(),
            )
            .header("content-type", "application/json");
        Body::from(body.to_string())
    } else {
        Body::empty()
    };
    let req = req
        .uri(path)
        .header("host", "127.0.0.1")
        .header("cookie", format!("jmux_auth={token}"))
        .extension(ConnectInfo(
            "127.0.0.1:10000".parse::<SocketAddr>().unwrap(),
        ))
        .body(body)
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
    assert_eq!(w[0]["archiveWrite"], false);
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
    let probe = format!("{BASE}/{}/claude", source.id);
    std::env::set_var("JMUX_TERMINAL_WRITE", "0");
    assert_eq!(get(&app, "", &probe).await.0, 401);
    assert_eq!(get(&app, &unpaired, &probe).await.0, 404);
    assert_eq!(get(&app, &token, &probe).await.0, 404);
    let models = format!("{BASE}/{}/models?cli=claude", source.id);
    assert_eq!(get(&app, &token, &models).await.0, 404);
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

// 仅允许 Python 驱动创建的临时官方端点。连接目标固定在 transport 的测试分支。
#[tokio::test]
#[ignore = "tests/windows_remote_control.py --mode automatic 在独立进程运行"]
async fn automatic_contract() {
    use std::{env, fs, io::Write, path::PathBuf};
    let base = env::temp_dir();
    let home = base.join("h");
    let work = base.join("work");
    let seed = work.join("temporary-worktree");
    let socket = home.join("app-server-control/app-server-control.sock");
    assert_eq!(env::current_dir().unwrap(), work);
    assert_eq!(PathBuf::from(env::var_os("CODEX_HOME").unwrap()), home);
    assert_eq!(
        PathBuf::from(env::var_os("JMUX_TEST_CODEX_SOCKET").unwrap()),
        socket
    );
    let cli = PathBuf::from(env::var_os("JMUX_REMOTE_TEST_PROXY").unwrap());
    assert!(cli.is_absolute() && cli.is_file());
    assert_eq!(
        cli.parent(),
        Some(PathBuf::from(env::var_os("JMUX_CLI_PATH").unwrap()).as_path())
    );
    assert!(cli.file_name().unwrap().eq_ignore_ascii_case("codex.exe"));
    let id = env::var("JMUX_TEST_CODEX_THREAD").unwrap();
    crate::codex::validate_thread_id(&id).unwrap();
    assert!(env::var_os("JMUX_TEST_STORED").is_some());
    assert!(env::var_os("JMUX_CODEX_REMOTE_WORKSPACES").is_none());
    assert!(env::var_os("JMUX_CODEX_REMOTE_CONTROL").is_none());
    assert!(!enabled());
    // 旧版本保存的主目录已不存在时，桌面仍应按当前账号发现项目。
    env::set_var("JMUX_WORKSPACE_HOME", base.join("removed"));
    env::set_var("JMUX_WORKSPACE_ROOTS", "invalid");
    crate::windows_tray::enable_automatic_projects_for_test();
    assert!(enabled());
    let (mut state, db) = crate::tests::test_state();
    Arc::get_mut(&mut state).unwrap().codex = crate::codex::CodexTasks::new();
    assert_eq!(state.codex.socket_path, socket);
    let token = paired(&state);
    let app = crate::build_router(state.clone());
    let local = "/api/jmux/codex-tasks/catalog";
    let (status, catalog) = get(&app, &token, local).await;
    assert_eq!(status, 200);
    assert!(catalog["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["id"] == id && row["cwd"] == json!(seed)));
    assert_eq!(get(&app, &token, BASE).await.1["workspaces"], json!([]));
    let fixture = json!({"codex-managed-remote-connections":[{
        "hostId":"fixture","source":"codex-managed","hostname":"user@fixture.invalid",
        "sshPort":22,"identity":r"C:\fixture\key"
    }]});
    let path = home.join(".codex-global-state.json");
    fs::File::create_new(&path)
        .unwrap()
        .write_all(fixture.to_string().as_bytes())
        .unwrap();
    let data = get(&app, &token, BASE).await.1;
    let row = &data["workspaces"][0];
    assert_eq!(row["account"], true);
    assert_eq!(row["archiveWrite"], true);
    assert_eq!(row["writable"], true);
    let ws = row["id"].as_str().unwrap();
    let summary = format!("{BASE}/summary/{ws}");
    let project = format!("{BASE}/{ws}");
    let data = get(&app, &token, &summary).await.1;
    let thread = &data["projects"][0]["threads"][0];
    assert_eq!(thread["cwd"], json!(seed));
    let key = thread["id"].as_str().unwrap();
    let read = format!("{project}/{key}");
    assert_eq!(get(&app, &token, &read).await.0, 200);
    let nested = work.join("nested");
    fs::create_dir(&nested).unwrap();
    fs::write(nested.join("fixture.rs"), "").unwrap();
    fs::write(nested.join(".env.private"), "").unwrap();
    let skill = home.join("skills/fixture-initial");
    fs::create_dir_all(&skill).unwrap();
    fs::write(
        skill.join("SKILL.md"),
        "---\nname: fixture-initial\ndescription: Offline fixture\n---\nFixture only.\n",
    )
    .unwrap();
    let prefix = nested
        .to_str()
        .unwrap()
        .bytes()
        .map(|b| format!("%{b:02X}"))
        .collect::<String>();
    let directory = format!("{project}/directories?prefix={prefix}");
    let selected = get(&app, &token, &directory).await.1;
    assert_eq!(selected["data"]["current"], json!(nested));
    let files = format!("{project}/initial/files");
    let initial = json!({"cli":"codex","rootId":ws,"expectedRoot":nested,
        "directoryId":selected["data"]["directoryId"],"directory":nested});
    let post = |url, body| request(&app, &token, url, Some((&state.boot_id, body)));
    let (status, list) = post(&files, initial.clone()).await;
    assert_eq!(status, 200, "{list}");
    assert_eq!(list["entries"].as_array().unwrap().len(), 1);
    assert_eq!(list["entries"][0]["name"], "fixture.rs");
    let mut outside = initial.clone();
    outside["directory"] = json!(work);
    assert_eq!(post(&files, outside).await.0, 404);
    let mut stale = initial.clone();
    stale["directoryId"] = json!("stale");
    assert_eq!(post(&files, stale).await.0, 409);
    let skills_url = format!("{project}/initial/skills");
    let (status, skills) = post(&skills_url, initial).await;
    assert_eq!(status, 200, "{skills}");
    let selected_skill = skills["skills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "fixture-initial")
        .unwrap();
    assert!(selected_skill.get("path").is_none());
    let start = format!("{project}/start");
    let create = json!({"cwd":nested,"directoryId":selected["data"]["directoryId"],
        "permission":"restricted","fullAccess":false,"name":"automatic","prompt":"$fixture-initial fixture-new",
        "skillIds":[selected_skill["id"]]});
    let mut forged = create.clone();
    forged["skillIds"] = json!(["missing"]);
    assert_eq!(post(&start, forged).await.1["code"], "SKILL_CHANGED");
    env::set_var("JMUX_READ_ONLY", "1");
    assert_eq!(
        get(&app, &token, BASE).await.1["workspaces"][0]["writable"],
        false
    );
    assert_eq!(
        request(&app, &token, &start, Some((&state.boot_id, create.clone())))
            .await
            .0,
        403
    );
    env::remove_var("JMUX_READ_ONLY");
    let (status, created) = request(&app, &token, &start, Some((&state.boot_id, create))).await;
    assert_eq!(status, 201);
    let new_key = &created["data"]["id"];
    assert_eq!(created["data"]["workspaceId"], ws);
    assert_ne!(new_key, key);
    let rows = get(&app, &token, &project).await.1;
    assert!(rows["threads"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["id"] == *new_key && r["cwd"] == json!(nested)));
    let change = |row: &Value, action: &str| {
        json!({
            "action":action, "expectedRoot":row["cwd"],
            "archiveRevision":row["archiveRevision"], "confirmed":action=="delete",
            "operationId":uuid::Uuid::new_v4().to_string()
        })
    };
    let manage = format!("{read}/archived");
    let archive_post = change(thread, "archive");
    assert!(archive_post["archiveRevision"].is_string());
    let mut missing_operation = archive_post.clone();
    missing_operation["operationId"] = Value::Null;
    assert_eq!(
        request(
            &app,
            &token,
            &manage,
            Some((&state.boot_id, missing_operation))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        request(&app, &token, &manage, Some(("stale", archive_post.clone())))
            .await
            .0,
        409
    );
    let mut wrong_root = change(thread, "archive");
    wrong_root["expectedRoot"] = json!(nested);
    assert_eq!(
        request(&app, &token, &manage, Some((&state.boot_id, wrong_root)))
            .await
            .0,
        409
    );
    let other = format!("{BASE}/{}/{key}/archived", "0".repeat(64));
    assert_eq!(
        request(
            &app,
            &token,
            &other,
            Some((&state.boot_id, archive_post.clone()))
        )
        .await
        .0,
        404
    );
    let unpaired = crate::auth::generate_token(&state, &state.db.ensure_owner_user(), None);
    assert_eq!(
        request(
            &app,
            &unpaired,
            &manage,
            Some((&state.boot_id, archive_post.clone()))
        )
        .await
        .0,
        404
    );
    env::set_var("JMUX_READ_ONLY", "1");
    assert_eq!(
        request(
            &app,
            &token,
            &manage,
            Some((&state.boot_id, archive_post.clone()))
        )
        .await
        .0,
        403
    );
    env::remove_var("JMUX_READ_ONLY");
    assert_eq!(
        request(
            &app,
            &token,
            &manage,
            Some((&state.boot_id, change(thread, "delete")))
        )
        .await
        .0,
        409
    );
    for _ in 0..2 {
        let result = request(
            &app,
            &token,
            &manage,
            Some((&state.boot_id, archive_post.clone())),
        )
        .await;
        assert_eq!(result, (200, json!({"ok":true})));
    }
    let mut conflict = archive_post.clone();
    conflict["action"] = json!("restore");
    let conflict = request(&app, &token, &manage, Some((&state.boot_id, conflict))).await;
    assert_eq!(conflict.1["code"], "OPERATION_CONFLICT");
    assert_eq!(get(&app, &token, &read).await.0, 404);
    let page = get(&app, &token, &format!("{summary}?archived=true"))
        .await
        .1;
    let local_archive = get(&app, &token, &format!("{local}?archived=true")).await.1;
    assert!(local_archive["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["id"] == id && row["archiveRevision"].is_string()));
    let archive_key = page["projects"][0]["threads"][0]["id"].as_str().unwrap();
    assert_ne!(archive_key, key);
    let archive = format!("{project}/{archive_key}");
    assert_eq!(
        get(&app, &token, &format!("{archive}?archived=true"))
            .await
            .0,
        200
    );
    let attach = json!({"action":"attach"});
    let control = format!("{archive}/control");
    assert_eq!(
        request(
            &app,
            &token,
            &control,
            Some((&state.boot_id, attach.clone()))
        )
        .await
        .0,
        404
    );
    let archived_row = &page["projects"][0]["threads"][0];
    let archived_manage = format!("{archive}/archived");
    let mut unconfirmed = change(archived_row, "delete");
    unconfirmed["confirmed"] = json!(false);
    assert_eq!(
        request(
            &app,
            &token,
            &archived_manage,
            Some((&state.boot_id, unconfirmed))
        )
        .await
        .0,
        400
    );
    let restore = request(
        &app,
        &token,
        &archived_manage,
        Some((&state.boot_id, change(archived_row, "restore"))),
    )
    .await;
    assert_eq!(restore, (200, json!({"ok":true})));
    assert_eq!(
        request(
            &app,
            &token,
            &archived_manage,
            Some((&state.boot_id, change(archived_row, "delete")))
        )
        .await
        .0,
        409
    );
    assert_eq!(
        request(&app, &token, &control, Some((&state.boot_id, attach)))
            .await
            .0,
        404
    );
    // 同秒恢复后再次归档也要重新确认，随后仅删除此临时端点上的首个测试线程。
    let active = get(&app, &token, &summary).await.1;
    let row = active["projects"][0]["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == key)
        .unwrap();
    // 桌面原工作树已移走。归档和确认删除仍按当前账号的索引绑定原 cwd。
    fs::rename(&seed, work.join("moved-worktree")).unwrap();
    let second = request(
        &app,
        &token,
        &manage,
        Some((&state.boot_id, change(row, "archive"))),
    )
    .await;
    assert_eq!(second, (200, json!({"ok":true})));
    let old = request(
        &app,
        &token,
        &archived_manage,
        Some((&state.boot_id, change(archived_row, "delete"))),
    )
    .await;
    assert_eq!(old.0, 409);
    let latest = get(&app, &token, &format!("{summary}?archived=true"))
        .await
        .1;
    let current = &latest["projects"][0]["threads"][0];
    assert_ne!(current["archiveRevision"], archived_row["archiveRevision"]);
    let delete = request(
        &app,
        &token,
        &archived_manage,
        Some((&state.boot_id, change(current, "delete"))),
    )
    .await;
    assert_eq!(delete, (200, json!({"ok":true})));
    let after = get(&app, &token, &format!("{local}?archived=true")).await.1;
    assert_eq!(after["tasks"], json!([]));
    let active = get(&app, &token, &project).await.1;
    let remaining = active["threads"].as_array().unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0]["id"], *new_key);
    let blank = json!({"cwd":nested,"directoryId":selected["data"]["directoryId"],
        "permission":"restricted","fullAccess":false,"name":"blank","prompt":""});
    let (status, created) = post(&start, blank).await;
    assert_eq!(status, 201, "{created}");
    let blank_url = format!(
        "{project}/{}/control",
        created["data"]["id"].as_str().unwrap()
    );
    assert_eq!(post(&blank_url, json!({"action":"attach"})).await.0, 200);
    fs::remove_file(path).unwrap();
    assert_eq!(get(&app, &token, &read).await.0, 404);
    drop(app);
    drop(state);
    fs::remove_dir_all(db).unwrap();
}
