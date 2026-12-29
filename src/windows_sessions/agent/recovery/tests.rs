use super::*;
use crate::{
    config::{ClientIpHeader, DeploymentConfig},
    db::Db,
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn open_state(home: &Path) -> Arc<AppState> {
    let db = Db::open(&home.join("fixture.db")).unwrap();
    let state = Arc::new(AppState::new(
        db,
        DeploymentConfig {
            public_origin: None,
            bind_host: "127.0.0.1".into(),
            port: 3001,
            trusted_proxies: vec![],
            client_ip_header: ClientIpHeader::None,
            proxy_hops: 1,
        },
    ));
    assert_eq!(
        state.codex.socket_path,
        PathBuf::from(env::var_os("JMUX_TEST_CODEX_SOCKET").unwrap())
    );
    assert!(state.codex.socket_path.starts_with(home));
    state
}

fn records(state: &AppState) -> Vec<Registration> {
    state
        .db
        .config_values_with_prefix(PREFIX)
        .unwrap()
        .iter()
        .map(|line| {
            assert!(!line.contains("test-prompt"));
            serde_json::from_str(line).unwrap()
        })
        .collect()
}

async fn wait_count(s: &Sessions, user: i64, n: usize) {
    timeout(Duration::from_secs(12), async {
        while s.occupied(user) != n {
            sleep(Duration::from_millis(50)).await
        }
    })
    .await
    .unwrap()
}

async fn read(c: &mut crate::windows_sessions::Connection, marker: &str) -> String {
    timeout(Duration::from_secs(18), async {
        let mut out = vec![];
        loop {
            out.extend(c.read().await.expect("CLI 意外退出"));
            let raw = crate::screen::strip_ansi_sequences(&String::from_utf8_lossy(&out));
            if raw.contains(marker) {
                return raw;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("没有目标回放 {marker}"))
}

fn launch(root: &Path, user: i64, cli: &str) -> Launch {
    let dir = windows::page(root, "", 0, false, "").unwrap();
    Launch {
        user,
        name: cli.into(),
        cli: cli.into(),
        root: root.to_owned(),
        cwd: root.to_str().unwrap().to_owned(),
        directory_id: dir["directoryId"].as_str().unwrap().into(),
        prompt: if cli == "claude" {
            "test-prompt".into()
        } else {
            String::new()
        },
        permission: "default".into(),
        model: String::new(),
        effort: String::new(),
    }
}

async fn route(
    state: &Arc<AppState>,
    verb: &str,
    path: &str,
    boot: &str,
    body: Value,
) -> (u16, Value) {
    use axum::{
        body::{to_bytes, Body},
        extract::ConnectInfo,
        http::Request,
    };
    use tower::ServiceExt;
    let token = crate::auth::generate_token(state, &state.db.ensure_owner_user(), None);
    let mut req = Request::builder()
        .method(verb)
        .uri(path)
        .header("host", "127.0.0.1")
        .header("origin", "http://127.0.0.1")
        .header("cookie", format!("jmux_auth={token}"))
        .header("x-jmux-boot", boot)
        .header("x-jmux-assets", crate::asset_revision())
        .header("x-jmux-protocol", "2")
        .body(if body.is_null() {
            Body::empty()
        } else {
            Body::from(body.to_string())
        })
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            1234,
        ))));
    let res = crate::build_router(state.clone())
        .oneshot(req)
        .await
        .unwrap();
    let status = res.status().as_u16();
    let raw = to_bytes(res.into_body(), 1024 * 1024).await.unwrap();
    (status, serde_json::from_slice(&raw).unwrap_or_default())
}

async fn phase(home: &Path, root: &Path, round: &str) {
    let state = open_state(home);
    let owner = state.db.ensure_owner_user();
    let user = owner.id;
    let s = &state.terminals;
    Sessions::restore(&state, true).expect("重新接入失败");
    let duplicate = open_state(home);
    assert!(Sessions::restore(&duplicate, true).is_err());
    assert!(duplicate.terminals.empty());
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let app = crate::build_router(state.clone());
    tokio::spawn(async move {
        axum::serve(
            socket,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let thread = env::var("JMUX_TEST_CODEX_THREAD").unwrap();
    let first = round == "start";
    if first {
        assert!(s.empty());
        s.launch(launch(root, user, "codex")).expect("独立 Codex");
        s.launch(launch(root, user, "claude")).expect("独立 Claude");
        s.resume_codex(
            &state.codex,
            user,
            &thread,
            windows::open_thread(root.to_str().unwrap()).unwrap(),
            || Ok(()),
        )
        .expect("绑定线程");
        let (code, _, _) = state.db.create_pairing_token(60000);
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
        assert!(state.db.logout_device(user, Some("fixture-device")));
        fs::write(home.join("revoked"), token).unwrap();
    } else {
        let old = fs::read_to_string(home.join("boot")).unwrap();
        assert_ne!(state.boot_id, old);
        assert_eq!(
            route(
                &state,
                "PUT",
                "/api/settings/locale",
                &old,
                json!({"locale":"en"})
            )
            .await
            .0,
            409
        );
        assert!(crate::auth::get_authenticated_session(
            &state,
            &fs::read_to_string(home.join("revoked")).unwrap()
        )
        .is_none());
    }
    fs::write(home.join("boot"), &state.boot_id).unwrap();
    let mut registrations = records(&state);
    assert_eq!(registrations.len(), 3);
    registrations.sort_by_key(|r| r.ticket.session.clone());
    let ids: Vec<_> = registrations
        .iter()
        .map(|r| (r.ticket.session.clone(), r.pid, r.child.unwrap()))
        .collect();
    let result = serde_json::to_string(&ids).unwrap();
    if first {
        fs::write(home.join("ids"), result).unwrap()
    } else {
        assert_eq!(fs::read_to_string(home.join("ids")).unwrap(), result)
    }
    for reg in &registrations {
        let mut altered = reg.clone();
        altered.spec.permission = "untrusted".into();
        assert!(!altered.authorized());
        let id = &reg.ticket.session;
        let mut pipe = s.connect(user, id).unwrap();
        use crate::errors::TerminalAttachError;
        assert!(matches!(
            s.connect(user, id),
            Err(TerminalAttachError::Busy)
        ));
        assert!(matches!(
            s.connect(user + 1, id),
            Err(TerminalAttachError::Gone)
        ));
        if reg.spec.cli == "claude" {
            let output = read(&mut pipe, if first { "READY" } else { "ECHO=1" }).await;
            assert!(!output.contains("ECHO=2"));
            assert!(s.chat_bound(user, id));
            if first {
                assert!(pipe.rename("原会话"));
                assert!(pipe.send(json!({"type":"input","data":"x"}), Arc::new(|| false)));
                assert!(pipe.send(json!({"type":"input","data":"a"}), Arc::new(|| true)));
                let text = read(&mut pipe, "ECHO=1").await;
                assert!(text.contains("ECHO=1:a"));
                state.db.set_config(
                    &format!("claude-library:{user}:dedicated:{id}"),
                    &json!({"id":id,"archived":true}).to_string(),
                );
            } else {
                assert_eq!(reg.spec.name, "原会话");
                assert!(reg.observed.is_some());
                assert!(state
                    .db
                    .get_config(&format!("claude-library:{user}:dedicated:{id}"))
                    .is_some());
            }
        } else if reg.binding.is_some() {
            read(&mut pipe, "fixture-seed").await;
            let meta = s
                .resume_codex(
                    &state.codex,
                    user,
                    &thread,
                    windows::open_thread(root.to_str().unwrap()).unwrap(),
                    || Ok(()),
                )
                .unwrap();
            assert_eq!(meta["id"], *id);
        } else {
            read(&mut pipe, "gpt-5").await;
        }
    }
    let (status, list) = route(
        &state,
        "GET",
        "/api/providers/dedicated",
        &state.boot_id,
        Value::Null,
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(list["active"], 3);
    let rows = list["sessions"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|row| row["provider"] == "claude"
        && row["archived"] == true
        && row["claudeSessionId"] == row["id"]));
    assert_eq!(s.occupied(user), 3);
    assert!(!s.confirm_exit(|list| {
        assert_eq!(list.len(), 3);
        false
    }));
    match round {
        "start" => {
            assert!(s.detach());
            wait_count(s, user, 0).await;
            assert_eq!(records(&state).len(), 3);
        }
        "crash" => std::process::exit(42),
        "stop" => {
            for _ in 3..16 {
                s.launch(launch(root, user, "claude")).unwrap();
            }
            assert_eq!(s.occupied(user), 16);
            let spec = launch(root, user, "claude");
            let (code,limit)=route(&state,"POST","/api/providers/dedicated",&state.boot_id,json!({
                "kind":"terminal","cli":"claude","permission":"restricted","name":"limited",
                "operationId":Uuid::new_v4().to_string(),"cwd":spec.cwd,"directoryId":spec.directory_id
            })).await;
            assert_eq!(code, 409);
            assert_eq!(limit["code"], "PTY_LIMIT_REACHED");
            assert_eq!(
                s.launch(launch(root, user, "claude")).unwrap_err().status,
                409
            );
            let agents = records(&state);
            assert_eq!(agents.len(), 16);
            let handles = agents
                .iter()
                .map(|r| process_handle(r.child.unwrap().0).unwrap())
                .collect::<Vec<_>>();
            let reg = agents.last().unwrap();
            // SAFETY: 只终止本轮私有测试数据库已确认代次的代理，验证 Job 回收。
            unsafe {
                let raw = OpenProcess(
                    PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                    0,
                    reg.pid,
                );
                assert!(!raw.is_null());
                let handle = OwnedHandle::from_raw_handle(raw);
                assert_eq!(created(&handle), Some(reg.created));
                assert_ne!(TerminateProcess(handle.as_raw_handle(), 1), 0);
            }
            wait_count(s, user, 15).await;
            assert!(s.confirm_exit(|list| list.len() == 15));
            wait_count(s, user, 0).await;
            for h in handles {
                assert!(conpty::exited(&h, 5000).unwrap());
            }
            assert!(records(&state).is_empty());
            // 原代理已结束，伪造 PID 指向仍存活的测试宿主。创建时间不匹配时只清理登记。
            let mut stale = agents[0].clone();
            stale.pid = std::process::id();
            stale.created = 0;
            let key = stale.key();
            let raw = serde_json::to_string(&stale).unwrap();
            assert!(state.db.windows_registration(&key, None, Some(&raw)));
            assert!(!state.db.windows_registration(&key, Some("obsolete"), None));
            let old = open_state(home);
            Sessions::restore(&old, false).unwrap();
            assert!(old.terminals.empty() && records(&state).is_empty());
            assert_eq!(owner.id, old.db.ensure_owner_user().id);
        }
        _ => panic!("错误阶段"),
    }
}

#[tokio::test]
#[ignore = "由 tests/windows_recovery.py 在隔离环境执行"]
async fn recovery_contract() {
    let home = env::temp_dir().join("h");
    let root = env::temp_dir().join("work");
    assert_eq!(root, crate::config::workspace_home());
    assert_eq!(root, env::current_dir().unwrap());
    assert_eq!(home, PathBuf::from(env::var_os("CODEX_HOME").unwrap()));
    assert!(env::var_os("JMUX_TEST_STORED").is_some());
    if let Ok(round) = env::var("JMUX_TEST_ROUND") {
        phase(&home, &root, &round).await;
        return;
    }
    let pkg = home.join("node_modules/@anthropic-ai/claude-code");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(
        pkg.join("package.json"),
        r#"{"name":"@anthropic-ai/claude-code","bin":{"claude":"cli.js"}}"#,
    )
    .unwrap();
    fs::write(pkg.join("cli.js"),r#"
const fs=require('fs'),path=require('path'),cwd=process.cwd();
const id=process.argv[process.argv.indexOf('--session-id')+1];
const dir=path.join(process.env.CLAUDE_CONFIG_DIR,'projects',cwd.replace(/[^a-zA-Z0-9]/g,'-'));
fs.mkdirSync(dir,{recursive:true});
fs.writeFileSync(path.join(dir,id+'.jsonl'),JSON.stringify({type:'user',sessionId:id,cwd,uuid:id+'-1',message:{content:'fixture'}})+'\n');
process.stdin.setRawMode(true);
let n=0;
process.stdin.on('data',raw=>process.stdout.write('ECHO='+(++n)+':'+raw.toString()+';'));
process.stdout.write('READY');
setTimeout(()=>process.exit(),130000);
"#).unwrap();
    assert!(crate::provider_cli::resolve("claude")
        .unwrap()
        .script
        .unwrap()
        .starts_with(&pkg));
    let fixture = open_state(&home);
    let old_cli = |expected: bool| {
        if let Some(previous) = env::var_os("JMUX_TEST_PREVIOUS") {
            let output = Command::new(previous)
                .args(["devices", "list"])
                .env("JMUX_DATA_DIR", &home)
                .env("DATABASE_PATH", home.join("fixture.db"))
                .env("JMUX_ENV_FILE", home.join("fixture.env"))
                .output()
                .unwrap();
            assert!(output.status.success(), "旧版无法读取隔离数据库");
            assert_eq!(
                String::from_utf8_lossy(&output.stdout).contains("fixture-device"),
                expected
            );
        }
    };
    old_cli(false);
    for (round, code) in [("start", 0), ("crash", 42), ("stop", 0)] {
        let status = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "windows_sessions::agent::recovery::tests::recovery_contract",
                "--ignored",
                "--nocapture",
            ])
            .env("JMUX_TEST_ROUND", round)
            .status()
            .unwrap();
        if status.code() != Some(code) {
            for r in records(&fixture) {
                if let Some(handle) =
                    process_handle(r.pid).filter(|h| created(h) == Some(r.created))
                {
                    let agent = Agent {
                        ticket: r.ticket,
                        process: Arc::new(handle),
                    };
                    if let Ok(mut link) = agent.attach().await {
                        let _ = link
                            .command(&json!({"type":"close","sessionId":agent.id()}))
                            .await;
                        let _ = conpty::exited(&agent.process, 3000);
                    }
                }
            }
            panic!("失败阶段 {round}");
        }
    }
    old_cli(true);
    assert_eq!(open_state(&home).db.list_credentials().len(), 1);
    assert!(records(&fixture).is_empty());
}

#[test]
fn ambiguous_lookup_preserves_registration() {
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER};
    assert!(registered_process(
        Err(io::Error::from_raw_os_error(ERROR_INVALID_PARAMETER as i32)),
        1
    )
    .unwrap()
    .is_none());
    assert!(registered_process(
        Err(io::Error::from_raw_os_error(ERROR_ACCESS_DENIED as i32)),
        1
    )
    .is_err());
    let pid = std::process::id();
    // SAFETY: 当前测试进程的只等待句柄不可查询创建时间。
    let limited = unsafe {
        let raw = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        assert!(!raw.is_null());
        OwnedHandle::from_raw_handle(raw)
    };
    assert!(registered_process(Ok(limited), 1).is_err());
    let stamp = created(&process_handle(pid).unwrap()).unwrap();
    assert!(registered_process(query_process(pid), stamp)
        .unwrap()
        .is_some());
    assert!(registered_process(query_process(pid), stamp + 1)
        .unwrap()
        .is_none());
}
