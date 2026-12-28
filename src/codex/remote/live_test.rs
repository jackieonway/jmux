//! 桌面 TUI 发起首轮，手机路径只访问远程工作区路由。
//! 另用隔离端点的只读 RPC 确认原线程和轮次，绝不代替手机写操作。
use super::*;
use crate::codex::CodexTasks;
use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::Request,
    Router,
};
use std::{env, fs, io::Write, net::SocketAddr, path::PathBuf};
use tokio::time::{sleep, timeout};
use tower::ServiceExt;
use uuid::Uuid;

const BASE: &str = "/api/jmux/codex-remote";

#[test]
#[ignore = "仅由 tests/windows_remote_control.py 通过 --exact 在独立进程执行"]
fn write_contract() {
    let home = env::temp_dir().join("h");
    let cwd = env::temp_dir().join("work");
    assert_eq!(env::current_dir().unwrap(), cwd);
    assert_eq!(crate::config::workspace_home(), cwd);
    assert_eq!(PathBuf::from(env::var_os("CODEX_HOME").unwrap()), home);
    let socket = home.join("app-server-control/app-server-control.sock");
    assert_eq!(
        PathBuf::from(env::var_os("JMUX_TEST_CODEX_SOCKET").unwrap()),
        socket
    );
    let proxy = PathBuf::from(env::var_os("JMUX_REMOTE_TEST_PROXY").unwrap());
    assert!(proxy.is_absolute() && proxy.is_file());
    assert_eq!(
        proxy.parent(),
        Some(PathBuf::from(env::var_os("JMUX_CLI_PATH").unwrap()).as_path())
    );
    assert!(proxy.file_name().unwrap().eq_ignore_ascii_case("codex.exe"));
    let mode = env::var("JMUX_TEST_LIVE_TUI").unwrap_or_else(|_| "stored".into());
    assert_eq!(mode == "stored", env::var_os("JMUX_TEST_STORED").is_some());
    assert!(matches!(
        mode.as_str(),
        "steer" | "approval" | "questions" | "stored" | "agent"
    ));
    let id = env::var("JMUX_TEST_CODEX_THREAD").unwrap();
    Uuid::parse_str(&id).unwrap();

    let hostname = "user@fixture.invalid";
    let identity = r"C:\fixture\key";
    let workspace = digest(json!(["workspace", "h", cwd, [hostname, 22, identity]]));
    let data = json!({
        "remote-projects":[{"hostId":"h","remotePath":"/fixture","label":"Fixture"}],
        "codex-managed-remote-connections":[{"hostId":"h","source":"codex-managed",
            "hostname":hostname,"sshPort":22,"identity":identity}]
    });
    fs::File::create_new(home.join(".codex-global-state.json"))
        .unwrap()
        .write_all(data.to_string().as_bytes())
        .unwrap();
    // 每次仅运行一个用例，动态工作区来自 Python 创建的隔离根。
    env::set_var("JMUX_CODEX_REMOTE_WORKSPACES", &workspace);
    env::set_var("JMUX_CODEX_REMOTE_CONTROL", &workspace);

    let (mut state, db) = crate::tests::test_state();
    Arc::get_mut(&mut state).unwrap().codex = CodexTasks::new();
    assert_eq!(state.codex.socket_path, socket);
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(exercise(state, &workspace, &id, &mode));
    fs::remove_dir_all(db).unwrap();
}

struct Phone {
    state: Arc<AppState>,
    app: Router,
    token: String,
    control: String,
}
impl Phone {
    async fn request(&self, path: &str, body: Value, expected: &[u16]) -> Value {
        self.api(path, body, expected, "").await
    }
    async fn api(&self, path: &str, body: Value, expected: &[u16], attachment: &str) -> Value {
        // 首次打开本地会话不发视图头。空字符串会被当成旧视图重连。
        let mut request = Request::builder();
        if !attachment.is_empty() {
            request = request.header("x-jmux-view", attachment);
        }
        let request = request
            .method(if body.is_null() { "GET" } else { "POST" })
            .uri(path)
            .header("host", "127.0.0.1")
            .header("origin", "http://127.0.0.1")
            .header("cookie", format!("jmux_auth={}", self.token))
            .header("x-jmux-boot", &self.state.boot_id)
            .header("x-jmux-assets", crate::asset_revision())
            .header("x-jmux-protocol", "2")
            .header("content-type", "application/json")
            .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 12345))))
            .body(if body.is_null() {
                Body::empty()
            } else {
                Body::from(body.to_string())
            })
            .unwrap();
        let res = self.app.clone().oneshot(request).await.unwrap();
        let status = res.status().as_u16();
        let bytes = to_bytes(res.into_body(), 5 * 1024 * 1024).await.unwrap();
        let value = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
        assert!(
            expected.contains(&status),
            "操作 {:?} 返回 {status}，错误码 {:?}，预期 {expected:?}",
            path.rsplit('/').next(),
            value["code"]
        );
        value
    }
    async fn post(&self, mut body: Value, expected: &[u16]) -> Value {
        body["operationId"] = json!(Uuid::new_v4().to_string());
        self.request(&self.control, body, expected).await
    }
    async fn refresh(&self, key: &Value) -> Value {
        let view = self
            .post(json!({"action":"refresh","attachment":key}), &[200])
            .await;
        assert_eq!(view["attachment"], *key);
        assert!(view["revision"].is_u64());
        view
    }
}

fn action(view: &Value, kind: &str) -> Value {
    json!({"action":kind,"attachment":view["attachment"],"revision":view["revision"],
        "expectedTurnId":view["activeTurnId"],"lastStoredTurnId":view["lastStoredTurnId"]})
}

async fn turn(client: &CodexTasks, id: &str, status: &str) -> Value {
    latest(client, id, status, None).await
}

async fn latest(client: &CodexTasks, id: &str, status: &str, previous: Option<&Value>) -> Value {
    let count = if previous.is_some() { 2 } else { 1 };
    timeout(Duration::from_secs(12), async {
        loop {
            let page = client
                .rpc(
                    "thread/turns/list",
                    json!({"threadId":id,"itemsView":"full",
                "limit":10,"sortDirection":"desc"}),
                )
                .await
                .unwrap();
            let rows = page["data"].as_array().unwrap();
            assert!(rows.len() <= count, "远程写入意外创建额外轮次");
            if rows.len() == count && rows[0]["status"] == status {
                if let Some(first) = previous {
                    assert_eq!(rows[1]["id"], *first);
                    assert_ne!(rows[0]["id"], *first);
                    assert!(rows[0]["items"]
                        .to_string()
                        .contains("fixture-mobile-start"));
                }
                return rows[0].clone();
            }
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("原始轮次未到达 {status}"))
}

fn cursor(page: &Value) -> String {
    page["nextCursor"]
        .as_str()
        .expect("长会话应有下一页")
        .bytes()
        .map(|b| format!("%{b:02X}"))
        .collect::<Vec<_>>()
        .join("")
}

async fn exercise(state: Arc<AppState>, workspace: &str, id: &str, mode: &str) {
    let owner = state.db.ensure_owner_user();
    let (code, _, _) = state.db.create_pairing_token(60_000);
    state
        .db
        .consume_pairing_token_and_create_credential(&code, "mobile", b"fixture", 0, "phone", &[])
        .unwrap();
    let token = crate::auth::generate_token(&state, &owner, Some("mobile".into()));
    let key = digest(json!(["thread", workspace, id]));
    let project = format!("{BASE}/{workspace}");
    let phone = Phone {
        state: state.clone(),
        app: crate::build_router(state.clone()),
        token,
        control: format!("{project}/{key}/control"),
    };
    let client = &state.codex;
    if mode == "agent" {
        exercise_agent(&phone, client, &project, id).await;
        return;
    }
    let stored = mode == "stored";
    if stored {
        let before = client
            .rpc("thread/read", json!({"threadId":id}))
            .await
            .unwrap();
        assert_eq!(before["thread"]["status"]["type"], "notLoaded");
    }
    let active = turn(client, id, if stored { "completed" } else { "inProgress" }).await;
    assert!(active["id"].is_string());
    // 电脑在手机加入之前已经在等待该问题，避免用手机自己创建请求。
    if matches!(mode, "questions" | "approval") {
        let flag = if mode == "approval" {
            "waitingOnApproval"
        } else {
            "waitingOnUserInput"
        };
        timeout(Duration::from_secs(8), async {
            loop {
                let before = client
                    .rpc("thread/read", json!({"threadId":id}))
                    .await
                    .unwrap();
                if before["thread"]["status"]["activeFlags"]
                    .as_array()
                    .is_some_and(|v| v.iter().any(|f| f == flag))
                {
                    break;
                }
                sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("电脑端未进入等待状态");
    }
    let workspaces = phone.request(BASE, Value::Null, &[200]).await;
    assert_eq!(workspaces["workspaces"][0]["id"], workspace);
    assert_eq!(workspaces["workspaces"][0]["available"], true);
    assert_eq!(workspaces["workspaces"][0]["writable"], true);
    assert_eq!(workspaces["workspaces"][0]["archiveRead"], true);
    let summary = phone
        .request(&format!("{BASE}/summary/{workspace}"), Value::Null, &[200])
        .await;
    assert_eq!(summary["projects"][0]["threads"][0]["id"], key);
    let page = phone.request(&project, Value::Null, &[200]).await;
    assert_eq!(page["threads"].as_array().unwrap().len(), 1);
    assert_eq!(page["threads"][0]["id"], key);
    env::remove_var("JMUX_CODEX_REMOTE_CONTROL");
    phone.post(json!({"action":"attach"}), &[404]).await;
    env::set_var("JMUX_CODEX_REMOTE_CONTROL", workspace);
    let mut view = phone.post(json!({"action":"attach"}), &[200]).await;
    let attachment = view["attachment"].clone();
    assert!(attachment.as_str().is_some_and(|s| !s.is_empty()));
    assert!(view["revision"].is_u64());
    if stored {
        assert!(view["activeTurnId"].is_null());
    } else {
        assert_eq!(view["activeTurnId"], active["id"]);
    }
    assert_eq!(view["lastStoredTurnId"], active["id"]);
    assert!(view["messages"].is_array());
    assert!(view["hasMore"].is_boolean());
    let base = format!("{project}/{key}");
    assert_eq!(view["view"]["id"], key);
    assert_eq!(view["view"]["attachment"], attachment);
    assert!(view["view"]["messages"].is_array());
    if stored {
        let paged = phone
            .post(
                json!({"action":"refresh","attachment":attachment,"paged":true}),
                &[200],
            )
            .await;
        assert_eq!(paged["view"]["messages"], view["view"]["messages"]);
        assert!(paged.get("messages").is_none());
        assert!(paged["historyVersion"].is_string());
        assert_eq!(paged["view"]["messages"].as_array().unwrap().len(), 20);
        let path = format!("{base}/history?cursor={}", cursor(&paged["view"]));
        phone.request(&path, Value::Null, &[400]).await;
        phone.api(&path, Value::Null, &[409], "expired").await;
        let earlier = phone
            .api(&path, Value::Null, &[200], attachment.as_str().unwrap())
            .await;
        assert!(!earlier["messages"].as_array().unwrap().is_empty());
        assert!(earlier["nextCursor"].is_null());
        let recent = phone.request(&base, Value::Null, &[200]).await;
        let previous = phone
            .request(
                &format!("{base}?cursor={}", cursor(&recent)),
                Value::Null,
                &[200],
            )
            .await;
        assert_eq!(previous["messages"][0]["role"], "user");
        let unchanged=phone.post(json!({"action":"refresh","attachment":attachment,"paged":true,"historyVersion":paged["historyVersion"]}),&[200]).await;
        assert_eq!(unchanged["unchanged"], true);
        assert_eq!(unchanged["attachment"], attachment);
        assert!(unchanged.get("view").is_none());
        let changed=phone.post(json!({"action":"refresh","attachment":attachment,"paged":true,"historyVersion":"stale"}),&[200]).await;
        assert_eq!(changed["view"]["id"], key);
    }
    let child_path = format!("{base}/agent?child={id}");
    phone
        .api(
            &child_path,
            Value::Null,
            &[404],
            attachment.as_str().unwrap(),
        )
        .await;
    let mut expected_id = active["id"].clone();
    let (code, _, _) = state.db.create_pairing_token(60_000);
    state
        .db
        .consume_pairing_token_and_create_credential(&code, "second", b"fixture-2", 0, "test", &[])
        .unwrap();
    let other = Phone {
        state: state.clone(),
        app: phone.app.clone(),
        token: crate::auth::generate_token(&state, &owner, Some("second".into())),
        control: phone.control.clone(),
    };
    other
        .post(json!({"action":"refresh","attachment":attachment}), &[409])
        .await;
    other
        .api(
            &child_path,
            Value::Null,
            &[409],
            attachment.as_str().unwrap(),
        )
        .await;
    // 空闲时设置目标会自动启动后续轮次。在由本地模型桩保持的运行轮次上验证目标，
    // 避免用过期轮次提交下一项操作。
    if mode == "steer" {
        let token = attachment.as_str().unwrap();
        for cmd in [
            "goal",
            "goal_edit",
            "goal_pause",
            "goal_resume",
            "goal_delete",
        ] {
            view = phone.refresh(&attachment).await;
            assert_eq!(view["activeTurnId"], active["id"]);
            let mut body = action(&view, "command");
            body["operationId"] = json!(Uuid::new_v4().to_string());
            body["command"] = json!(if cmd == "goal_edit" { "goal" } else { cmd });
            body["objective"] = json!(if cmd == "goal_edit" {
                "edited"
            } else {
                "fixture goal"
            });
            phone
                .request(&format!("{base}/commands"), body, &[200])
                .await;
            let goal = phone
                .api(&format!("{base}/goal"), Value::Null, &[200], token)
                .await;

            if cmd == "goal_delete" {
                assert!(goal["goal"].is_null());
            } else {
                assert_eq!(goal["goal"]["threadId"], key);
            }
        }
        view = phone.refresh(&attachment).await;
    }
    let end = if stored {
        assert_eq!(view["canSend"], true);
        let token = attachment.as_str().unwrap();
        let models = phone
            .api(&format!("{base}/models"), Value::Null, &[200], token)
            .await;
        assert!(models["models"].is_array());
        assert!(models["currentModel"].is_string());
        let mut invalid = action(&view, "send");
        invalid["operationId"] = json!(Uuid::new_v4().to_string());
        invalid["model"] = json!("not-a-model");
        invalid["text"] = json!("test");
        let rejected = phone
            .request(&format!("{base}/messages"), invalid, &[409])
            .await;
        assert_eq!(rejected["code"], "MODEL_UNAVAILABLE");
        assert!(phone
            .api(&format!("{base}/skills"), Value::Null, &[200], token)
            .await["skills"]
            .is_array());
        other
            .api(&format!("{base}/models"), Value::Null, &[409], token)
            .await;
        let root = crate::config::workspace_home();
        let sample = root.join("fixture.txt");
        fs::write(&sample, b"fixture preview").unwrap();
        let mut files = json!({"attachment":token,"expectedRoot":root,"directory":root,"path":sample,"page":0,"browse":true});
        let list = phone
            .request(&format!("{base}/files"), files.clone(), &[200])
            .await;
        assert_eq!(list["fileRoots"], json!([{"id":workspace,"path":root}]));
        files["browseRootId"] = json!("unknown");
        phone
            .request(&format!("{base}/file"), files.clone(), &[404])
            .await;
        files["browseRootId"] = json!(workspace);
        assert!(list["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["name"] == "fixture.txt"));
        let data = phone
            .request(&format!("{base}/file"), files.clone(), &[200])
            .await;
        assert_eq!(data["content"], "fixture preview");
        files["path"] = json!(root.join("..").join("outside"));
        phone.request(&format!("{base}/file"), files, &[404]).await;
        fs::remove_file(sample).unwrap();
        let mut send = action(&view, "send");
        env::set_var("JMUX_UPLOAD", "1");
        send["attachments"] = json!([{"name":"test.txt","data":"aGVsbG8="}]);
        send["text"] = json!("fixture-mobile-start");
        let mut stale = send.clone();
        stale["lastStoredTurnId"] = json!(Uuid::new_v4().to_string());
        phone.post(stale, &[409]).await;
        let mut once = send.clone();
        once["operationId"] = json!(Uuid::new_v4().to_string());
        for _ in 0..2 {
            phone
                .request(&format!("{base}/messages"), once.clone(), &[204])
                .await;
        }
        once["text"] = json!("changed");
        phone
            .request(&format!("{base}/messages"), once, &[409])
            .await;
        expected_id = latest(client, id, "completed", Some(&active["id"])).await["id"].clone();
        phone.post(send, &[409]).await;
        "completed"
    } else if mode == "steer" {
        assert_eq!(view["canSend"], true);
        let mut send = action(&view, "send");
        send["text"] = json!("fixture-mobile-steer");
        let mut wrong = send.clone();
        wrong["expectedTurnId"] = json!(Uuid::new_v4().to_string());
        phone.post(wrong, &[409]).await;
        send["operationId"] = json!(Uuid::new_v4().to_string());
        phone
            .request(&format!("{base}/messages"), send.clone(), &[204])
            .await;
        assert_eq!(turn(client, id, "inProgress").await["id"], active["id"]);
        view = phone.refresh(&attachment).await;
        assert_eq!(view["activeTurnId"], active["id"]);
        assert_eq!(view["canInterrupt"], true);
        let mut stop = action(&view, "interrupt");
        stop["operationId"] = json!(Uuid::new_v4().to_string());
        phone
            .request(&format!("{base}/interrupt"), stop, &[204])
            .await;
        assert_eq!(turn(client, id, "interrupted").await["id"], active["id"]);
        phone.post(send, &[409]).await;
        "interrupted"
    } else {
        // 订阅后允许官方代理异步补发原请求。只轮询快照，不重发写入。
        timeout(Duration::from_secs(10), async {
            while !view["prompts"][0]["token"].is_string() {
                sleep(Duration::from_millis(150)).await;
                view = phone.refresh(&attachment).await;
            }
        })
        .await
        .expect("未接收到电脑端原请求");
        let prompt = &view["prompts"][0];
        assert_eq!(prompt["kind"], mode);
        let mut response = action(&view, "answer");
        response["token"] = prompt["token"].clone();
        let expected = if mode == "questions" {
            response["answer"] = json!({"color":"Blue"});
            "completed"
        } else {
            assert!(prompt["choices"]
                .as_array()
                .unwrap()
                .contains(&json!("cancel")));
            response["answer"] = json!("cancel");
            "interrupted"
        };
        env::set_var("JMUX_APPROVAL", "0");
        phone.post(response.clone(), &[403]).await;
        env::set_var("JMUX_APPROVAL", "1");
        response["operationId"] = json!(Uuid::new_v4().to_string());
        phone
            .request(
                &format!("{base}/prompts/{}", prompt["token"].as_str().unwrap()),
                response.clone(),
                &[204],
            )
            .await;
        assert_eq!(turn(client, id, expected).await["id"], active["id"]);
        phone.post(response, &[409]).await;
        expected
    };
    let final_view = phone.refresh(&attachment).await;
    assert!(final_view["activeTurnId"].is_null());
    assert_eq!(final_view["lastStoredTurnId"], expected_id);
    assert_eq!(final_view["canInterrupt"], false);
    if stored {
        let mut clear = action(&final_view, "command");
        clear["operationId"] = json!(Uuid::new_v4().to_string());
        clear["command"] = json!("clear");
        let created = phone
            .request(&format!("{base}/commands"), clear, &[200])
            .await;
        println!("isolated blank thread created");
        let fresh = created["threadId"].as_str().unwrap();
        assert_ne!(fresh, key);
        let result = phone
            .request(
                &format!("{project}/{fresh}/control"),
                json!({"action":"attach","operationId":Uuid::new_v4().to_string()}),
                &[200],
            )
            .await;
        println!("isolated blank thread attached");
        assert_eq!(result["view"]["id"], fresh);
        assert!(result["view"]["lastStoredTurnId"].is_null());
    }
    assert_eq!(
        latest(client, id, end, stored.then_some(&active["id"])).await["id"],
        expected_id
    );
    assert_eq!(
        phone
            .post(json!({"action":"release","attachment":attachment}), &[200])
            .await["ok"],
        true
    );
    phone
        .post(
            json!({"action":"refresh","attachment":attachment}),
            &[404, 409],
        )
        .await;
    if stored {
        let cwd = crate::config::workspace_home();
        let nested = cwd.join("nested");
        fs::create_dir(&nested).unwrap();
        let dir = phone
            .request(
                &format!("{project}/directories?prefix=~"),
                Value::Null,
                &[200],
            )
            .await;
        assert_eq!(dir["data"]["platform"], "windows");
        assert!(dir["data"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["path"] == json!(nested)));
        let selected = phone
            .request(
                &format!(
                    "{project}/directories?prefix={}",
                    nested
                        .to_str()
                        .unwrap()
                        .as_bytes()
                        .iter()
                        .map(|b| format!("%{b:02X}"))
                        .collect::<String>()
                ),
                Value::Null,
                &[200],
            )
            .await;
        let target = format!("{project}/start");
        let mut create = json!({"cwd":nested,"directoryId":"stale","permission":"restricted","fullAccess":false,"name":"remote-new","model":"","effort":"","prompt":"fixture-new","operationId":Uuid::new_v4().to_string()});
        phone.request(&target, create.clone(), &[409]).await;
        create["operationId"] = json!(Uuid::new_v4().to_string());
        create["directoryId"] = selected["data"]["directoryId"].clone();
        let created = phone.request(&target, create.clone(), &[201]).await;
        assert_eq!(created, phone.request(&target, create, &[201]).await);
        assert_eq!(created["data"]["workspaceId"], workspace);
        let new = created["data"]["id"].as_str().unwrap();
        assert_ne!(new, key);
        let latest = phone
            .request(&format!("{BASE}/summary/{workspace}"), Value::Null, &[200])
            .await;
        assert!(latest["projects"][0]["threads"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == new));
        let detail = phone
            .request(
                &format!("{project}/{new}/control"),
                json!({"action":"attach","operationId":Uuid::new_v4().to_string()}),
                &[200],
            )
            .await;
        assert!(detail["attachment"].is_string());
        // 仅归档该隔离用例的首个临时线程，手机端始终使用只读接口。
        let list_path = format!("{BASE}/summary/{workspace}?archived=true");
        let empty = phone.request(&list_path, Value::Null, &[200]).await;
        assert_eq!(empty["archived"], true);
        assert_eq!(empty["projects"][0]["threads"], json!([]));
        client
            .rpc("thread/archive", json!({"threadId":id}))
            .await
            .unwrap();
        let archived = phone.request(&list_path, Value::Null, &[200]).await;
        let rows = archived["projects"][0]["threads"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        let archived_key = rows[0]["id"].as_str().unwrap();
        assert_ne!(archived_key, key);
        let url = format!("{project}/{archived_key}");
        phone.request(&url, Value::Null, &[404]).await;
        phone
            .request(
                &format!("{url}/control"),
                json!({"action":"attach","operationId":Uuid::new_v4().to_string()}),
                &[404],
            )
            .await;
        let archive_page = phone
            .request(&format!("{url}?archived=true"), Value::Null, &[200])
            .await;
        assert_eq!(archive_page["archived"], true);
        assert!(!archive_page["messages"].as_array().unwrap().is_empty());
        let earlier = phone
            .request(
                &format!("{url}?archived=true&cursor={}", cursor(&archive_page)),
                Value::Null,
                &[200],
            )
            .await;
        assert_eq!(earlier["archived"], true);
        assert!(!earlier["messages"].as_array().unwrap().is_empty());
        client
            .rpc("thread/unarchive", json!({"threadId":id}))
            .await
            .unwrap();
        phone
            .request(&format!("{url}?archived=true"), Value::Null, &[404])
            .await;
    }
    state.db.revoke_credential("mobile").unwrap().unwrap();
    phone.post(json!({"action":"attach"}), &[401]).await;
    assert_eq!(state.terminals.occupied(owner.id), 0);
    println!("远程路由 {mode} 通过，原线程末轮为 {end}，旧请求与撤销设备均被拒绝");
}

async fn exercise_agent(phone: &Phone, client: &CodexTasks, project: &str, id: &str) {
    let parent = turn(client, id, "completed").await;
    let child = parent["items"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|m| {
            m["receiverThreadIds"][0]
                .as_str()
                .or_else(|| m["agentThreadId"].as_str())
        })
        .expect("隔离服务没有创建子线程");
    assert_ne!(child, id);
    let original = turn(client, child, "completed").await;
    let local = format!("/api/jmux/codex-tasks/{id}");
    let main = phone.request(&local, Value::Null, &[200]).await;
    let link = phone
        .api(
            &format!("{local}/agent?child={child}"),
            Value::Null,
            &[200],
            main["attachment"].as_str().unwrap(),
        )
        .await;
    assert_eq!(link["id"], child);
    let local_child = format!("/api/jmux/codex-tasks/{child}");
    let local_view = phone.request(&local_child, Value::Null, &[200]).await;
    assert_eq!(local_view["lastStoredTurnId"], original["id"]);
    assert_eq!(local_view["actions"], json!(["send"]));
    assert_ne!(local_view["attachment"], main["attachment"]);
    println!("本地父视图解析子任务及独立接入通过");
    let view = phone.post(json!({"action":"attach"}), &[200]).await;
    let root = phone.control.strip_suffix("/control").unwrap();
    let linked = phone
        .api(
            &format!("{root}/agent?child={child}"),
            Value::Null,
            &[200],
            view["attachment"].as_str().unwrap(),
        )
        .await;
    let key = linked["id"].as_str().unwrap();
    assert!(valid_id(key));
    let base = format!("{project}/{key}");
    let attached = phone
        .request(
            &format!("{base}/control"),
            json!({"action":"attach","operationId":Uuid::new_v4().to_string()}),
            &[200],
        )
        .await;
    assert_eq!(attached["lastStoredTurnId"], original["id"]);
    assert_ne!(attached["attachment"], view["attachment"]);
    let token = attached["attachment"].as_str().unwrap();
    phone
        .api(&format!("{base}/models"), Value::Null, &[200], token)
        .await;
    let mut send = action(&attached, "send");
    send["operationId"] = json!(Uuid::new_v4().to_string());
    send["text"] = json!("fixture-mobile-start");
    let mut wrong = send.clone();
    wrong["attachment"] = view["attachment"].clone();
    phone
        .request(&format!("{base}/messages"), wrong, &[409])
        .await;
    phone
        .request(&format!("{base}/messages"), send, &[204])
        .await;
    // 等待隔离模型实际接到子线程请求，避免在轮次刚登记时就抢先中断。
    let ready = crate::config::workspace_home().join("child_ready");
    timeout(Duration::from_secs(10), async {
        while !ready.is_file() {
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("子线程尚未请求隔离模型");
    let active = latest(client, child, "inProgress", Some(&original["id"])).await;
    let current = phone
        .request(
            &format!("{base}/control"),
            json!({"action":"refresh","attachment":token}),
            &[200],
        )
        .await;
    assert_eq!(current["activeTurnId"], active["id"]);
    let mut extra = action(&current, "send");
    extra["operationId"] = json!(Uuid::new_v4().to_string());
    extra["text"] = json!("fixture-agent-steer");
    phone
        .request(&format!("{base}/messages"), extra, &[204])
        .await;
    let current = phone
        .request(
            &format!("{base}/control"),
            json!({"action":"refresh","attachment":token}),
            &[200],
        )
        .await;
    let mut stop = action(&current, "interrupt");
    stop["operationId"] = json!(Uuid::new_v4().to_string());
    phone
        .request(&format!("{base}/interrupt"), stop, &[204])
        .await;
    assert_eq!(
        latest(client, child, "interrupted", Some(&original["id"])).await["id"],
        active["id"]
    );
    assert_eq!(turn(client, id, "completed").await["id"], parent["id"]);
    println!("子线程独立接入、发送、追加和中断通过，父线程轮次未变");
}
