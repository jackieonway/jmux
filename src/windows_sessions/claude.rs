//! 会话 UUID 在启动参数中指定，进程句柄由本次 ConPTY 创建时复制。
use super::*;
use crate::transcript::{apply_claude_state, dedicated_history, verified_claude_session};
use std::{os::windows::io::OwnedHandle, time::SystemTime};

struct Observation {
    identity: String,
    len: u64,
    finished: Arc<std::collections::HashSet<String>>,
}
pub(super) struct Binding {
    id: Uuid,
    process: OwnedHandle,
    started: SystemTime,
    root: PathBuf,
    cwd: String,
    directory_id: String,
    observed: Mutex<Option<Observation>>,
    goal_control: Mutex<Value>,
    remote: Option<agent::Remote>,
    restored: Option<(String, u64)>,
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
            goal_control: Mutex::new(Value::Null),
            remote: None,
            restored: None,
        })
    }

    pub(super) fn restore(&mut self, remote: agent::Remote, observed: Option<(String, u64)>) {
        self.remote = Some(remote);
        // 首次探测仍读取转录并重建 P15 的完成集合，不能把旧长度当作完整观察。
        self.restored = observed;
    }
    fn verified(
        &self,
        probe: bool,
    ) -> Option<
        Option<(
            Vec<crate::transcript::NormalizedMessage>,
            crate::transcript::ClaudeState,
        )>,
    > {
        if conpty::exited(&self.process, 0).ok()? {
            return None;
        }
        let _dir = windows::recheck(&self.root, &self.cwd, &self.directory_id)?;
        let mut observed = self.observed.lock().ok()?;
        let (file, identity) = windows::claude_transcript(&self.cwd, self.id)?;
        let info = file.metadata().ok()?;
        // 新进程不能接管已有记录；已观察过的文件换代或截短后也不自动重绑。
        if info.created().ok()? < self.started
            || self
                .restored
                .as_ref()
                .is_some_and(|(old, len)| old != &identity || info.len() < *len)
            || observed
                .as_ref()
                .is_some_and(|old| old.identity != identity || info.len() < old.len)
        {
            return None;
        }
        if probe && observed.as_ref().is_some_and(|old| old.len == info.len()) {
            return Some(None);
        }
        let id = self.id.to_string();
        let (messages, mut state) = verified_claude_session(file, &id, &self.cwd)?;
        if conpty::exited(&self.process, 0).ok()? {
            return None;
        }
        if observed.as_ref().is_none_or(|old| old.len != info.len())
            && self
                .remote
                .as_ref()
                .is_some_and(|r| !r.observed(&identity, info.len()))
        {
            return None;
        }
        *observed = Some(Observation {
            identity,
            len: info.len(),
            finished: Arc::new(std::mem::take(&mut state.finished)),
        });
        Some(Some((messages, state)))
    }
    fn read(&self, mut meta: Value, before: Option<&str>, probe: bool) -> Option<Value> {
        let Some((messages, state)) = self.verified(probe)? else {
            return Some(Value::Null);
        };
        let id = self.id.to_string();
        meta["goalControl"] = self.goal_control.lock().ok()?.clone();
        apply_claude_state(&mut meta, state);
        if probe {
            Some(Value::Null)
        } else {
            dedicated_history(&meta, &messages, &id, before).ok()
        }
    }
}
impl Sessions {
    pub fn claude_workspace(&self, user: i64, id: &str) -> Option<windows::Directory> {
        let term = self
            .0
            .lock()
            .ok()?
            .get(&(user, id.parse().ok()?))?
            .clone()?;
        let binding = term.claude.as_ref()?;
        let dir = windows::recheck(&binding.root, &binding.cwd, &binding.directory_id)?;
        self.chat_bound(user, id).then_some(dir)
    }
    pub fn message_image(
        &self,
        user: i64,
        id: &str,
        message: &str,
        index: usize,
        tool: bool,
    ) -> Option<(String, Vec<u8>)> {
        let term = self
            .0
            .lock()
            .ok()?
            .get(&(user, id.parse().ok()?))?
            .clone()?;
        let binding = term.claude.as_ref()?;
        if binding.id.to_string() != id || term.closed.load(Ordering::Acquire) {
            return None;
        }
        let (messages, _) = binding.verified(false)??;
        if term.closed.load(Ordering::Acquire) {
            return None;
        }
        if tool {
            let images = crate::transcript::tool_result_images(&messages, message);
            let image = images.get(index)?;
            let bytes = crate::transcript::decode_tool_image(&image.media_type, &image.data)?;
            Some((image.media_type.clone(), bytes))
        } else {
            let images = crate::transcript::message_attachments(&messages, message);
            crate::transcript::read_user_turn_image(images.get(index))
        }
    }
    // 仅返回已通过同一进程、目录、文件及转录身份检查的完成标识。
    pub(crate) fn finished_turns(
        &self,
        user: i64,
        id: &str,
    ) -> Option<Arc<std::collections::HashSet<String>>> {
        self.read_transcript(user, id, None, true)?;
        let uuid = id.parse().ok()?;
        let terminal = self.0.lock().ok()?.get(&(user, uuid))?.clone()?;
        let guard = terminal.claude.as_ref()?.observed.lock().ok()?;
        (!terminal.closed.load(Ordering::Acquire)).then_some(guard.as_ref()?.finished.clone())
    }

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
    pub fn chat_bound(&self, user: i64, id: &str) -> bool {
        self.read_transcript(user, id, None, true).is_some()
    }

    pub fn mark_goal(&self, user: i64, id: &str, body: &Value) -> Option<()> {
        let terminal = self
            .0
            .lock()
            .ok()?
            .get(&(user, id.parse().ok()?))?
            .clone()?;
        let binding = terminal.claude.as_ref()?;
        let previous = binding.goal_control.lock().ok()?.clone();
        let history = self.history(user, id, None)?;
        let goal = &history["goal"];
        let mut saved = binding.goal_control.lock().ok()?;
        if *saved != previous
            || terminal.closed.load(Ordering::Acquire)
            || !goal["event"].is_string()
            || goal["event"] != body["event"]
            || !matches!(
                (goal["status"].as_str(), body["status"].as_str()),
                (Some("cleared"), Some("paused"))
                    | (Some("paused" | "complete" | "cleared"), Some("deleted"))
            )
        {
            return None;
        }
        *saved = json!({"event":goal["event"],"status":body["status"]});
        Some(())
    }

    pub fn skills(&self, user: i64, id: &str) -> Option<Vec<Value>> {
        let terminal = self
            .0
            .lock()
            .ok()?
            .get(&(user, id.parse().ok()?))?
            .clone()?;
        let binding = terminal.claude.as_ref()?;
        let _dir = windows::recheck(&binding.root, &binding.cwd, &binding.directory_id)?;
        if !self.chat_bound(user, id) {
            return None;
        }
        let skills = crate::transcript::discover_session_skills(Some(&binding.cwd));
        (!terminal.closed.load(Ordering::Acquire)).then_some(skills)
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
            fs::create_dir_all(root.join(".claude/skills/demo")).unwrap();
            fs::write(
                root.join(".claude/skills/demo/SKILL.md"),
                "---\nname: demo\ndescription: 本地测试\n---\nfixture",
            )
            .unwrap();
            fs::create_dir_all(tmp.join(".claude/commands")).unwrap();
            fs::write(
                tmp.join(".claude/commands/global.md"),
                "---\nname: global\n---\nfixture",
            )
            .unwrap();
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
                  uuid:id+'-'+i,message:{content:i===100?[{type:'text',text:id+'-message-'+i},
                  {type:'image',source:{type:'base64',media_type:'image/png',data:'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII='}}]:id+'-message-'+i}}));
                fs.writeFileSync(path.join(folder,id+'.jsonl'),rows.join('\n')+'\n');
                process.stdin.setRawMode(true);
                let buf = '';
                process.stdin.setEncoding('utf8');
                process.stdin.on('data',data=>{
                  buf += data;
                  if (!buf.endsWith('\r'))return;
                  const value=buf.slice(0,-1).replace('\x1b[200~','').replace('\x1b[201~','');
                  fs.appendFileSync(path.join(folder,id+'.jsonl'),JSON.stringify({
                    type:'user',sessionId:id,cwd,uuid:require('crypto').randomUUID(),message:{content:value}
                  })+'\n');
                  buf='';
                });
                process.stdout.write('❯ \r\n? for shortcuts');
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
                .env("JMUX_DATA_DIR", tmp.join("private"))
                .env("JMUX_UPLOAD", "1")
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
        let (mut state, _dir) = crate::tests::test_state();
        Arc::get_mut(&mut state).unwrap().boot_config.public_origin =
            Some("https://jmux.example.org".into());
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
                .method(if body.is_null() {
                    "GET"
                } else if url.ends_with("/goal")
                    || url.ends_with("/initial/skills")
                    || url.ends_with("/files")
                    || url.ends_with("/attachments")
                {
                    "POST"
                } else {
                    "PUT"
                })
                .uri(url)
                .header("host", "127.0.0.1")
                .header("origin", "https://jmux.example.org")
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
        assert_eq!(caps["capabilities"]["claudeChat"], true);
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
        let image = |owner, id: &str| {
            state
                .terminals
                .message_image(owner, id, &format!("{a}-100"), 0, false)
        };
        assert_eq!(image(user.id, &a).unwrap().0, "image/png");
        assert!(image(user.id, &b).is_none());
        assert!(image(user.id + 1, &a).is_none());
        crate::windows_data::verify_private_path(&crate::config::data_dir(), true).unwrap();
        let upload = format!("/api/providers/dedicated/{a}/attachments");
        let body = crate::uploads::windows::fixture();
        let mut excessive = crate::uploads::windows::fixture();
        excessive["attachments"]
            .as_array_mut()
            .unwrap()
            .push(body["attachments"][0].clone());
        api(upload.clone(), excessive, 400).await;
        let ticket = api(upload.clone(), body.clone(), 200).await;
        assert_eq!(api(upload.clone(), body, 200).await, ticket);
        assert!(ticket["stageId"].is_string());
        let bucket = crate::uploads::bucket(&a);
        let count = || fs::read_dir(&bucket).unwrap().count();
        assert_eq!(count(), 4);
        let cancel = json!({"stageId":ticket["stageId"],"action":"cancel"});
        api(
            format!("/api/providers/dedicated/{b}/attachments"),
            cancel.clone(),
            409,
        )
        .await;
        api(upload.clone(), cancel, 200).await;
        assert_eq!(count(), 0);
        let ticket = api(upload.clone(), crate::uploads::windows::fixture(), 200).await;
        let dispatch = json!({"stageId":ticket["stageId"],"action":"dispatch"});
        let result = api(upload.clone(), dispatch.clone(), 200).await;
        assert_eq!(result["images"].as_array().unwrap().len(), 1);
        assert_eq!(result["attachments"][0]["name"], "中文 文件.txt");
        assert_eq!(
            fs::read(result["attachments"][0]["path"].as_str().unwrap()).unwrap(),
            b"abc"
        );
        api(upload, dispatch, 409).await;
        assert_eq!(count(), 4);
        let file_path = root.join("文 档.txt");
        fs::write(&file_path, "文件预览").unwrap();
        let files = format!("/api/providers/dedicated/{a}/files");
        let preview = json!({"kind":"file","expectedRoot":root,"path":file_path});
        assert_eq!(
            api(files.clone(), preview.clone(), 200).await["content"],
            "文件预览"
        );
        api(files.clone(),json!({"kind":"file","expectedRoot":root,"path":root.parent().unwrap().join("outside")}),404).await;
        api(
            files.clone(),
            json!({"kind":"file","expectedRoot":"stale","path":file_path}),
            409,
        )
        .await;
        assert_eq!(caps["capabilities"]["download"], true);
        let ticket = api(files.clone(), json!({"kind":"file","expectedRoot":root,"path":file_path,"download":true,"ticket":true}),200).await;
        assert_eq!(ticket["size"], "文件预览".len());
        assert!(ticket["url"]
            .as_str()
            .unwrap()
            .starts_with("/api/jmux/downloads/"));
        let found = api(
            files,
            json!({"expectedRoot":root,"path":root,"query":"文"}),
            200,
        )
        .await;
        assert_eq!(found["entries"][0]["name"], "文 档.txt");
        assert!(state.terminals.claude_workspace(user.id + 1, &a).is_none());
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
        let skills = api(
            format!("/api/providers/dedicated/{a}/skills"),
            Value::Null,
            200,
        )
        .await;
        assert_eq!(skills["skills"][0]["name"], "demo");
        assert_eq!(skills["skills"][1]["name"], "global");
        let initial = "/api/providers/initial/skills";
        let mut request =
            json!({"cli":"claude","expectedRoot":root,"directoryId":dir["directoryId"]});
        assert_eq!(api(initial.into(), request.clone(), 200).await, skills);
        request["directoryId"] = json!("stale");
        api(initial.into(), request, 409).await;
        let mut controller = state.terminals.connect(user.id, &a).unwrap();
        assert!(state.terminals.connect(user.id, &a).is_err());
        let mut screen = Vec::new();
        while !String::from_utf8_lossy(&screen).contains("shortcuts") {
            screen.extend(controller.read().await.unwrap());
        }
        for data in ["\x1b[200~中文测试\x1b[201~", "\r"] {
            assert!(controller.send(json!({"type":"input","data":data}), Arc::new(|| true)));
        }
        let history = || state.terminals.history(user.id, &a, None).unwrap();
        while history()["total"] == 101 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        drop(controller);
        assert!(state.terminals.connect(user.id, &a).is_ok());
        assert_eq!(history()["total"], 102);
        assert_eq!(history()["messages"][99]["content"], "中文测试");
        let append = |mut row: Value| {
            row["sessionId"] = json!(a);
            row["cwd"] = json!(root);
            row["timestamp"] = json!("2026-01-01T00:00:00Z");
            let mut out = fs::OpenOptions::new().append(true).open(file(&a)).unwrap();
            writeln!(out, "{row}").unwrap();
        };
        for (setting, value, success) in [
            ("model", "haiku", "Set model to \x1b[1mHaiku 4.5\x1b[22m"),
            ("effort", "high", "Set effort level to high: Comprehensive"),
        ] {
            append(
                json!({"type":"user","uuid":setting,"message":{"content":format!("<command-name>/{setting}</command-name><command-args>{value}</command-args>")}}),
            );
            assert_ne!(
                history()["settingReceipt"]["command"],
                format!("/{setting} {value}")
            );
            append(
                json!({"type":"user","uuid":format!("receipt-{setting}"),"parentUuid":setting,
                "message":{"content":format!("<local-command-stdout>{success}</local-command-stdout>")}}),
            );
            assert_eq!(
                history()["settingReceipt"]["command"],
                format!("/{setting} {value}")
            );
            assert_eq!(history()["session"][setting], value);
        }
        assert_eq!(history()["session"]["model"], "haiku");
        let goal = |event: &str, met: bool| {
            append(json!({"type":"attachment","uuid":event,
            "attachment":{"type":"goal_status","condition":"fixture","met":met}}))
        };
        goal("active", false);
        let mark = |event: &str, status| {
            api(
                format!("/api/providers/dedicated/{a}/goal"),
                json!({"event":event,"status":"paused"}),
                status,
            )
        };
        mark("active", 409).await;
        goal("complete", true);
        append(
            json!({"type":"system","uuid":"clear","commandRun":{"command":"goal","args":"clear"}}),
        );
        mark("wrong", 409).await;
        mark("complete", 200).await;
        assert_eq!(history()["goal"]["status"], "paused");
        goal("resume", false);
        assert_eq!(history()["goal"]["status"], "active");
        mark("complete", 409).await;
        crate::push::windows_test::claude_contract(state.clone(), &a, &append).await;
        let original = file(&a);
        let old = original.with_extension("old");
        fs::rename(&original, &old).unwrap();
        fs::copy(&old, &original).unwrap();
        assert!(state.terminals.history(user.id, &a, None).is_none());
        assert!(state.terminals.connect(user.id, &a).is_ok());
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
