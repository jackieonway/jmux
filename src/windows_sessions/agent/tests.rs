use super::*;
use crate::workspace::windows;
use serde_json::json;
use std::{
    env, fs,
    os::windows::io::FromRawHandle,
    path::{Path, PathBuf},
    process::Command,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{Security::*, System::Threading::*};

#[test]
fn agent_entry() {
    if env::var_os("JMUX_AGENT").is_some() {
        run().unwrap();
    }
}

fn launch(root: &Path) -> Launch {
    let dir = windows::page(root, "", 0, false, "").unwrap();
    Launch {
        user: 7,
        name: "代理".into(),
        cli: "codex".into(),
        root: root.to_owned(),
        cwd: root.to_str().unwrap().into(),
        directory_id: dir["directoryId"].as_str().unwrap().into(),
        prompt: String::new(),
        permission: "default".into(),
        model: String::new(),
        effort: String::new(),
    }
}

const CLI: &str = r#"
if (!process.stdin.isTTY || !process.stdout.isTTY || Object.keys(process.env).some(k=>/^JMUX_|^JWT_SECRET$|^DATABASE_PATH$/i.test(k))) process.exit(2);
const sub=require('child_process').spawn(process.execPath,['-e','setInterval(()=>{},1000)'],{stdio:'ignore'});
process.stdin.setRawMode(true);
process.stdin.on('data',b=>{ if(b.includes(113)) process.exit(); process.stdout.write('ECHO='+b.toString('hex')+';'); });
process.stdout.on('resize',()=>process.stdout.write('SIZE='+process.stdout.columns+';'));
process.stdout.write('中文\x1b[0m\r\n'.repeat(35000));
process.stdout.write('PID='+process.pid+','+sub.pid+';READY');
"#;

fn open_pid(pid: u32, access: u32) -> OwnedHandle {
    // SAFETY: PID 均来自当前隔离夹具，句柄只移交一次。
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE | access, 0, pid);
        assert!(!h.is_null());
        OwnedHandle::from_raw_handle(h)
    }
}

async fn read_to(p: &mut Link, needle: &str) -> String {
    timeout(Duration::from_secs(15), async {
        let mut bytes = Vec::new();
        let mut buf = [0; 16384];
        loop {
            let n = p.read(&mut buf).await.unwrap();
            assert_ne!(n, 0);
            bytes.extend_from_slice(&buf[..n]);
            if bytes.windows(needle.len()).any(|w| w == needle.as_bytes()) {
                return String::from_utf8_lossy(&bytes).into_owned();
            }
        }
    })
    .await
    .unwrap()
}

fn ids(text: &str) -> Vec<u32> {
    text.split("PID=")
        .nth(1)
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .split(',')
        .map(|v| v.parse().unwrap())
        .collect()
}

// 通过限制令牌让额外的一次 ACL 检查仅限 Guests SID，验证内核层拒绝。
fn restricted(name: &str) {
    // SAFETY: 仅在当前测试线程短暂切换到受限令牌，没有跨越 await。
    unsafe {
        let mut token = null_mut();
        assert_ne!(
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_DUPLICATE | TOKEN_QUERY,
                &mut token
            ),
            0
        );
        let token = OwnedHandle::from_raw_handle(token);
        let mut len = SECURITY_MAX_SID_SIZE;
        let mut sid = [0u32; 17];
        assert_ne!(
            CreateWellKnownSid(
                WinBuiltinGuestsSid,
                null_mut(),
                sid.as_mut_ptr().cast(),
                &mut len
            ),
            0
        );
        let group = SID_AND_ATTRIBUTES {
            Sid: sid.as_mut_ptr().cast(),
            Attributes: 0,
        };
        let mut limited = null_mut();
        assert_ne!(
            CreateRestrictedToken(
                token.as_raw_handle(),
                0,
                0,
                null(),
                0,
                null(),
                1,
                &group,
                &mut limited
            ),
            0
        );
        let limited = OwnedHandle::from_raw_handle(limited);
        assert_ne!(ImpersonateLoggedOnUser(limited.as_raw_handle()), 0);
        let result = ClientOptions::new().open(name);
        assert_ne!(RevertToSelf(), 0);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    }
}

async fn trees(root: &Path) {
    let sessions = Sessions::default();
    let instance = Uuid::new_v4();
    let mut bad = launch(root);
    bad.directory_id = "stale".into();
    assert!(sessions.launch_isolated(instance, bad).await.is_err());
    assert!(sessions.empty());
    let mut trees = Vec::new();
    for _ in 0..2 {
        let (agent, mut pipe) = sessions
            .launch_isolated(instance, launch(root))
            .await
            .unwrap();
        let guard = Starting(Some(agent.process.clone()));
        assert_eq!(
            agent.attach().await.unwrap_err().raw_os_error(),
            Some(windows_sys::Win32::Foundation::ERROR_PIPE_BUSY as i32)
        );
        let first = read_to(&mut pipe, ";READY").await;
        let pids = ids(&first);
        let handles = pids.iter().map(|pid| open_pid(*pid, 0)).collect::<Vec<_>>();
        assert_eq!(handles.len(), 2);
        drop(pipe);
        sleep(Duration::from_millis(120)).await;
        restricted(&agent.ticket.name().unwrap());
        let fake = Agent {
            ticket: agent.ticket.clone(),
            process: Arc::new(open_pid(
                std::process::id(),
                PROCESS_QUERY_LIMITED_INFORMATION,
            )),
        };
        assert_eq!(
            fake.attach().await.unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        sleep(Duration::from_millis(100)).await;
        for i in 0..4 {
            let mut ticket = agent.ticket.clone();
            match i {
                0 => ticket.owner += 1,
                1 => ticket.instance = Uuid::new_v4().to_string(),
                2 => ticket.target = rand::random(),
                _ => ticket.key = rand::random(),
            }
            let wrong = Agent {
                ticket,
                process: agent.process.clone(),
            };
            let err = wrong.attach().await.unwrap_err();
            assert_ne!(
                err.raw_os_error(),
                Some(windows_sys::Win32::Foundation::ERROR_PIPE_BUSY as i32)
            );
            assert_ne!(err.kind(), io::ErrorKind::TimedOut);
            sleep(Duration::from_millis(100)).await;
        }
        let mut pipe = agent.attach().await.unwrap();
        let replay = read_to(&mut pipe, ";READY").await;
        assert_eq!(ids(&replay), pids);
        let capacity = super::super::REPLAY;
        assert!(replay.contains("中文") && (capacity - 3..=capacity + 3).contains(&replay.len()));
        pipe.command(&json!({"type":"resize","cols":119,"rows":35}))
            .await
            .unwrap();
        read_to(&mut pipe, "SIZE=119;").await;
        pipe.command(&json!({"type":"input","data":"中"}))
            .await
            .unwrap();
        read_to(&mut pipe, "ECHO=e4b8ad;").await;
        trees.push((agent, pipe, handles, guard));
    }
    let (a, mut p, first, _guard) = trees.remove(0);
    let (b, mut q, second, _other) = trees.remove(0);
    assert!(p
        .command(&json!({"type":"close","sessionId":b.id()}))
        .await
        .is_err());
    p.command(&json!({"type":"close","sessionId":a.id()}))
        .await
        .unwrap();
    assert!(conpty::exited(&a.process, 5000).unwrap());
    assert!(a.attach().await.is_err());
    assert!(first.iter().all(|h| conpty::exited(h, 5000).unwrap()));
    assert!(second.iter().all(|h| !conpty::exited(h, 0).unwrap()));
    q.command(&json!({"type":"input","data":"文"}))
        .await
        .unwrap();
    read_to(&mut q, "ECHO=e69687;").await;
    q.command(&json!({"type":"input","data":"q"}))
        .await
        .unwrap();
    assert!(conpty::exited(&b.process, 5000).unwrap());
    assert!(second.iter().all(|h| conpty::exited(h, 5000).unwrap()));
    timeout(Duration::from_secs(3), async {
        while !sessions.empty() {
            sleep(Duration::from_millis(20)).await
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn http_host() {
    let Some(path) = env::var_os("JMUX_TEST_HTTP") else {
        return;
    };
    let path = PathBuf::from(path);
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let app = axum::Router::new().route("/health", axum::routing::get(|| async { "ok" }));
    tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
    let sessions = Sessions::default();
    let (agent, mut pipe) = sessions
        .launch_isolated(Uuid::new_v4(), launch(path.parent().unwrap()))
        .await
        .unwrap();
    let _guard = Starting(Some(agent.process.clone()));
    let tree = ids(&read_to(&mut pipe, ";READY").await);
    let pid = unsafe { GetProcessId(agent.process.as_raw_handle()) };
    fs::write(&path, format!("{} {} {}", pid, tree[0], tree[1])).unwrap();
    timeout(Duration::from_secs(15), async {
        while path.exists() {
            sleep(Duration::from_millis(20)).await
        }
    })
    .await
    .unwrap();
    std::process::exit(42)
}

fn fixture(root: &Path, name: &str) -> Command {
    let mut cmd = Command::new(env::current_exe().unwrap());
    cmd.args([
        "--exact",
        &format!("windows_sessions::agent::tests::{name}"),
        "--nocapture",
    ])
    .env("HOME", root)
    .env("USERPROFILE", root)
    .env("CODEX_HOME", root)
    .env("CLAUDE_CONFIG_DIR", root)
    .env_remove("JMUX_WORKSPACE_ROOTS")
    .env("JMUX_CLI_PATH", root)
    .env("JMUX_WORKSPACE_HOME", root)
    .env("JMUX_TEST_AGENT_FIXTURE", root)
    .env("JWT_SECRET", "fixture")
    .env("DATABASE_PATH", "fixture");
    cmd
}

#[tokio::test]
async fn boundaries() {
    if let Some(root) = env::var_os("JMUX_TEST_AGENT_FIXTURE") {
        trees(Path::new(&root)).await;
        return;
    }
    let root = env::temp_dir().join(Uuid::new_v4().to_string());
    let package = root.join("node_modules/@openai/codex");
    fs::create_dir_all(package.join("bin")).unwrap();
    fs::write(
        package.join("package.json"),
        r#"{"name":"@openai/codex","bin":{"codex":"bin/codex.js"}}"#,
    )
    .unwrap();
    fs::write(package.join("bin/codex.js"), CLI).unwrap();
    let outcome = fixture(&root, "boundaries").status().unwrap();
    if !outcome.success() {
        fs::remove_dir_all(root).unwrap();
        panic!("双树测试失败");
    }
    let path = root.join("pids");
    let mut host = fixture(&root, "http_host")
        .env("JMUX_TEST_HTTP", &path)
        .spawn()
        .unwrap();
    let pids = timeout(Duration::from_secs(25), async {
        loop {
            if let Ok(s) = fs::read_to_string(&path) {
                let ids = s
                    .split_whitespace()
                    .map(|v| v.parse::<u32>().unwrap())
                    .collect::<Vec<_>>();
                if ids.len() == 3 {
                    break ids;
                }
            }
            assert!(host.try_wait().unwrap().is_none());
            sleep(Duration::from_millis(25)).await
        }
    })
    .await
    .unwrap();
    let agent = Starting(Some(Arc::new(open_pid(pids[0], PROCESS_TERMINATE))));
    let cli = open_pid(pids[1], 0);
    let sub = open_pid(pids[2], 0);
    fs::remove_file(path).unwrap();
    assert_eq!(host.wait().unwrap().code(), Some(42));
    assert!(!conpty::exited(&cli, 500).unwrap() && !conpty::exited(&sub, 0).unwrap());
    drop(agent);
    assert!(conpty::exited(&cli, 5000).unwrap() && conpty::exited(&sub, 5000).unwrap());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn frame_contract() {
    for bad in [
        json!({"type":"input","data":"x".repeat(16385)}),
        json!({"type":"resize","cols":501,"rows":20}),
        json!({"type":"close","sessionId":"unexpected"}),
        json!({"type":"attach"}),
    ] {
        assert!(!allowed(&bad, "expected"))
    }
}
