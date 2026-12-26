//! 会话 UUID 在启动参数中指定，进程句柄由本次 ConPTY 创建时复制。
use super::*;
use crate::transcript::{apply_claude_state, dedicated_history, verified_claude_session};
use std::{os::windows::io::OwnedHandle, time::SystemTime};

pub(super) struct Binding {
    id: Uuid,
    process: OwnedHandle,
    started: SystemTime,
    root: PathBuf,
    cwd: String,
    directory_id: String,
    observed: Mutex<Option<(String, u64)>>,
}
impl Binding {
    pub(super) fn new(
        spec: &Launch,
        id: Uuid,
        process: &OwnedHandle,
        started: SystemTime,
    ) -> Option<Self> {
        if spec.cli != "claude" {
            return None;
        }
        Some(Self {
            id,
            process: process.try_clone().ok()?,
            started,
            root: spec.root.clone(),
            cwd: spec.cwd.clone(),
            directory_id: spec.directory_id.clone(),
            observed: Mutex::new(None),
        })
    }

    fn read(&self, mut meta: Value, before: Option<&str>, probe: bool) -> Option<Value> {
        if conpty::exited(&self.process, 0).ok()? {
            return None;
        }
        let _dir = windows::recheck(&self.root, &self.cwd, &self.directory_id)?;
        let mut observed = self.observed.lock().ok()?;
        let (file, identity) = windows::claude_transcript(&self.cwd, self.id)?;
        let info = file.metadata().ok()?;
        // 新进程不能接管已有记录；已观察过的文件换代或截短后也不自动重绑。
        if info.created().ok()? < self.started
            || observed
                .as_ref()
                .is_some_and(|(old, len)| old != &identity || info.len() < *len)
        {
            return None;
        }
        if probe && observed.as_ref().is_some_and(|(_, n)| *n == info.len()) {
            return Some(Value::Null);
        }
        let id = self.id.to_string();
        let (messages, state) = verified_claude_session(file, &id, &self.cwd)?;
        if conpty::exited(&self.process, 0).ok()? {
            return None;
        }
        *observed = Some((identity, info.len()));
        apply_claude_state(&mut meta, state);
        if probe {
            Some(Value::Null)
        } else {
            dedicated_history(&meta, &messages, &id, before).ok()
        }
    }
}
impl Sessions {
    pub fn transcript_rows(&self, user: i64) -> Vec<Value> {
        let mut rows = self.list(user);
        for row in &mut rows {
            if row["provider"] == "claude" {
                if let Some(id) = row["id"].as_str() {
                    if self.read_transcript(user, id, None, true).is_some() {
                        row["claudeSessionId"] = json!(id);
                    }
                }
            }
        }
        rows
    }
    pub fn history(&self, user: i64, id: &str, before: Option<&str>) -> Option<Value> {
        self.read_transcript(user, id, before, false)
    }
    fn read_transcript(
        &self,
        user: i64,
        id: &str,
        before: Option<&str>,
        probe: bool,
    ) -> Option<Value> {
        let uuid: Uuid = id.parse().ok()?;
        let terminal = self.0.lock().ok()?.get(&(user, uuid))?.clone()?;
        let meta = terminal.info.lock().ok()?.clone();
        if meta["id"] != id
            || meta["owner"] != user
            || meta["provider"] != "claude"
            || terminal.closed.load(Ordering::Acquire)
        {
            return None;
        }
        let history = terminal.claude.as_ref()?.read(meta, before, probe)?;
        (!terminal.closed.load(Ordering::Acquire)).then_some(history)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{to_bytes, Body},
        extract::ConnectInfo,
        http::Request,
    };
    use std::{fs, net::SocketAddr, time::Duration};
    use tower::ServiceExt;

    #[tokio::test]
    async fn claude_binding_contract() {
        if std::env::var_os("JMUX_TEST_TRANSCRIPT_CHILD").is_none() {
            let tmp = std::env::temp_dir().join(format!("jmux-{}", Uuid::new_v4()));
            let pkg = tmp.join("node_modules/@anthropic-ai/claude-code");
            fs::create_dir_all(&pkg).unwrap();
            let root = tmp.join("工作区 甲");
            fs::create_dir(&root).unwrap();
            fs::write(
                pkg.join("package.json"),
                r#"{"name":"@anthropic-ai/claude-code","bin":{"claude":"cli.js"}}"#,
            )
            .unwrap();
            fs::write(pkg.join("cli.js"),r#"
                const fs = require('fs'), path = require('path');
                const id = process.argv[process.argv.indexOf('--session-id')+1], cwd = process.cwd();
                const folder = path.join(process.env.CLAUDE_CONFIG_DIR,'projects',cwd.replace(/[^a-zA-Z0-9]/g,'-'));
                fs.mkdirSync(folder,{recursive:true});
                const rows = Array.from({length:101}, (_,i)=>JSON.stringify({type:'user',sessionId:id,cwd,
                  uuid:id+'-'+i,message:{content:id+'-message-'+i}}));
                fs.writeFileSync(path.join(folder,id+'.jsonl'),rows.join('\n')+'\n');
                setInterval(()=>{},1000);
            "#).unwrap();
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "windows_sessions::claude::tests::claude_binding_contract",
                ])
                .env("JMUX_TEST_TRANSCRIPT_CHILD", "1")
                .env("JMUX_CLI_PATH", &tmp)
                .env("HOME", &tmp)
                .env("TEMP", &tmp)
                .env("TMP", &tmp)
                .env("CLAUDE_CONFIG_DIR", tmp.join(".claude"))
                .env("JMUX_WORKSPACE_HOME", &root)
                .env_remove("JMUX_WORKSPACE_ROOTS")
                .env("JMUX_TERMINAL_WRITE", "1")
                .env("JMUX_READ_ONLY", "0")
                .env("JMUX_PREFERENCES", "1")
                .status()
                .unwrap();
            fs::remove_dir_all(tmp).unwrap();
            assert!(result.success());
            return;
        }
        tokio::time::timeout(Duration::from_secs(25), exercise())
            .await
            .unwrap();
    }

    async fn exercise() {
        let (state, _dir) = crate::tests::test_state();
        let user = state.db.ensure_owner_user();
        let root = crate::config::workspace_home();
        let dir = windows::page(&root, "", 0, false, "").unwrap();
        let launch = || {
            let row = state
                .terminals
                .launch(Launch {
                    user: user.id,
                    name: "fixture".into(),
                    cli: "claude".into(),
                    root: root.clone(),
                    cwd: root.to_str().unwrap().to_owned(),
                    directory_id: dir["directoryId"].as_str().unwrap().into(),
                    prompt: String::new(),
                    permission: "default".into(),
                    model: String::new(),
                    effort: String::new(),
                })
                .unwrap();
            row["id"].as_str().unwrap().to_owned()
        };
        let (a, b) = (launch(), launch());
        let token = crate::auth::generate_token(&state, &user, None);
        let router = crate::build_router(state.clone());
        let api = |url: String, body: Value, expected: u16| {
            let app = router.clone();
            let mut request = Request::builder()
                .method(if body.is_null() { "GET" } else { "PUT" })
                .uri(url)
                .header("host", "127.0.0.1")
                .header("origin", "http://127.0.0.1")
                .header("cookie", format!("jmux_auth={token}"))
                .header("x-jmux-boot", &state.boot_id)
                .header("x-jmux-assets", crate::asset_revision())
                .header("x-jmux-protocol", "2")
                .body(if body.is_null() {
                    Body::empty()
                } else {
                    Body::from(body.to_string())
                })
                .unwrap();
            request
                .extensions_mut()
                .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 12345))));
            async move {
                let response = app.oneshot(request).await.unwrap();
                assert_eq!(response.status(), expected);
                serde_json::from_slice::<Value>(
                    &to_bytes(response.into_body(), 1024 * 1024).await.unwrap(),
                )
                .unwrap()
            }
        };
        let list = || api("/api/providers/dedicated".into(), Value::Null, 200);
        let archive = |id: &str, archived: bool, delete: bool, status| {
            api(
                "/api/jmux/claude/archive".into(),
                json!({"kind":"dedicated","id":id,"archived":archived,"delete":delete}),
                status,
            )
        };
        let caps = api("/api/jmux/capabilities".into(), Value::Null, 200).await;
        assert_eq!(caps["capabilities"]["claudeHistory"], true);
        assert_eq!(caps["capabilities"]["claudeChat"], false);
        for id in [&a, &b] {
            while state.terminals.history(user.id, id, None).is_none() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            let path = format!("/api/providers/dedicated/{id}/history");
            let first = api(path.clone(), Value::Null, 200).await;
            assert_eq!(first["total"], 101);
            assert_eq!(first["hasMore"], true);
            assert_eq!(first["messages"].as_array().unwrap().len(), 100);
            let cursor = first["messages"][0]["id"].as_str().unwrap();
            let last = api(format!("{path}?before={cursor}"), Value::Null, 200).await;
            assert_eq!(last["messages"][0]["content"], format!("{id}-message-0"));
            assert_eq!(last["hasMore"], false);
            assert!(state.terminals.history(user.id + 1, id, None).is_none());
        }
        let rows = list().await;
        assert!(rows["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["claudeSessionId"] == r["id"]));
        api(
            format!("/api/providers/dedicated/{}/history", Uuid::new_v4()),
            Value::Null,
            404,
        )
        .await;
        let file = |id: &str| {
            crate::config::home_dir()
                .join(".claude/projects")
                .join(
                    root.to_str()
                        .unwrap()
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                        .collect::<String>(),
                )
                .join(format!("{id}.jsonl"))
        };
        let original = file(&a);
        let old = original.with_extension("old");
        fs::rename(&original, &old).unwrap();
        fs::copy(&old, &original).unwrap();
        assert!(state.terminals.history(user.id, &a, None).is_none());
        assert!(state.terminals.connect(user.id, &a).is_some());
        assert_eq!(
            state.terminals.history(user.id, &b, None).unwrap()["total"],
            101
        );
        let other = file(&b);
        let mut out = fs::OpenOptions::new().append(true).open(&other).unwrap();
        writeln!(out,"{}",json!({"type":"user","uuid":"wrong","sessionId":a,"cwd":root,"message":{"content":"wrong"}})).unwrap();
        drop(out);
        api(
            format!("/api/providers/dedicated/{b}/history"),
            Value::Null,
            404,
        )
        .await;
        archive(&b, false, true, 404).await;
        archive(&b, true, false, 200).await;
        assert_eq!(list().await["active"], 2);
        archive(&b, false, false, 200).await;
        assert_eq!(state.terminals.occupied(user.id), 2);
        for id in [&a, &b] {
            archive(id, true, false, 200).await;
        }
        assert!(state.terminals.confirm_exit(|_| true));
        while !state.terminals.empty() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let rows = list().await;
        assert_eq!(rows["active"], 0);
        let snapshots = rows["sessions"].as_array().unwrap();
        assert_eq!(snapshots.len(), 2);
        assert!(snapshots
            .iter()
            .all(|r| r["archiveOnly"] == true && r["archived"] == true));
        assert!(!rows.to_string().contains("-message-"));
        archive(&a, false, false, 200).await;
        assert_eq!(list().await["active"], 0);
        archive(&b, false, true, 200).await;
        assert!(list().await["sessions"].as_array().unwrap().is_empty());
        assert!(other.is_file());
    }
}
