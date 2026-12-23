//! Linux-only dedicated terminal. One independent broker owns a single PTY master for life.
//! The HTTP service may restart; the broker never retargets a file descriptor or launches a shell.
use crate::{config, errors::AppError, state::AppState};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::{
    fs, io,
    os::fd::{AsRawFd, FromRawFd},
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt},
        net::{UnixListener, UnixStream},
        process::CommandExt,
    },
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};
use uuid::Uuid;

fn root() -> io::Result<PathBuf> {
    let dir = config::data_dir().join("pty");
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&dir)?;
    let meta = fs::symlink_metadata(&dir)?;
    // SAFETY: geteuid takes no pointers and has no preconditions.
    if !meta.is_dir() || meta.mode() & 0o077 != 0 || meta.uid() != unsafe { libc::geteuid() } {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(dir)
}
fn socket(id: Uuid) -> io::Result<PathBuf> {
    Ok(root()?.join(format!("{id}.sock")))
}
fn entry(state: &AppState, user: i64, id: Uuid) -> Option<Value> {
    let meta: Value = serde_json::from_str(&state.db.get_config(&format!("pty:{id}"))?).ok()?;
    if meta["owner"] != user {
        return None;
    }
    Some(meta)
}
pub fn list(state: &AppState, user: i64) -> Vec<Value> {
    let Ok(dir) = root().and_then(fs::read_dir) else {
        return vec![];
    };
    dir.flatten()
        .filter_map(|item| {
            if !item.file_type().ok()?.is_socket() {
                return None;
            }
            let id = item
                .file_name()
                .to_str()?
                .strip_suffix(".sock")?
                .parse::<Uuid>()
                .ok()?;
            entry(state, user, id)
        })
        .collect()
}
fn failed() -> AppError {
    AppError::new(
        503,
        "PTY_UNAVAILABLE",
        "Dedicated session unavailable. Check the session list.",
    )
}
pub async fn launch(
    state: &AppState,
    user: i64,
    name: &str,
    cli: &str,
    cwd: &str,
    options: (Option<&str>, &str, &str, &str),
    thread: Option<&str>,
) -> Result<Value, AppError> {
    let (prompt, permission, model, effort) = options;
    static LAUNCH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = LAUNCH.lock().await;
    let sessions = list(state, user);
    if let Some(thread) = thread {
        if cli != "codex" || Uuid::parse_str(thread).is_err() {
            return Err(failed());
        }
        if let Some(existing) = sessions
            .iter()
            .find(|s| s["provider"] == "codex" && s["codexThreadId"] == thread)
        {
            return Ok(existing.clone());
        }
    }
    if sessions.len() >= 8 {
        return Err(failed());
    }
    let id = Uuid::new_v4();
    let path = socket(id).map_err(|_| failed())?;
    let mut command = tokio::process::Command::new(std::env::current_exe().map_err(|_| failed())?);
    command
        .current_dir(cwd)
        .args([
            "--pty-agent",
            &id.to_string(),
            cli,
            permission,
            model,
            effort,
        ])
        .env(
            "DATABASE_PATH",
            std::path::absolute(config::database_path()).map_err(|_| failed())?,
        )
        .env("TOKIO_WORKER_THREADS", "1")
        .env_remove("TMUX")
        .env_remove("TMUX_PANE")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(thread) = thread {
        let path = std::path::absolute(&state.codex.socket_path).map_err(|_| failed())?;
        command.arg(thread).arg(path);
    }
    // SAFETY: setsid is async-signal-safe; the broker does not inherit a service terminal.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    }
    let meta = json!({"id":id.to_string(),"title":name,"provider":cli,"owner":user,"dedicated":true,"codexThreadId":thread,"model":model,"effort":effort,"permission":permission,"cwd":cwd,"claudeSessionId":if cli == "claude" {Some(id.to_string())} else {None}});
    state.db.set_config(&format!("pty:{id}"), &meta.to_string());
    if entry(state, user, id).is_none() {
        return Err(failed());
    }
    let mut child = command.spawn().map_err(|_| {
        forget(id);
        failed()
    })?;
    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        stdin
            .write_all(prompt.unwrap_or_default().as_bytes())
            .await
            .map_err(|_| failed())?;
    }
    let mut ready = false;
    for _ in 0..80 {
        if child.try_wait().map_err(|_| failed())?.is_some() {
            return Err(failed());
        }
        if path.exists() {
            ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    tokio::spawn(async move {
        let _ = child.wait().await;
    });
    if !ready {
        return Err(failed());
    }
    Ok(meta)
}
pub fn transcript_path(meta: &Value) -> Result<PathBuf, AppError> {
    let uuid = meta["claudeSessionId"]
        .as_str()
        .and_then(|id| Uuid::parse_str(id).ok())
        .ok_or_else(failed)?;
    if meta["provider"] != "claude" || meta["id"] != uuid.to_string() {
        return Err(failed());
    }
    let cwd = meta["cwd"]
        .as_str()
        .filter(|s| std::path::Path::new(s).is_absolute())
        .ok_or_else(failed)?;
    let encoded: String = cwd
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let config = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| config::workspace_home().join(".claude"));
    let path = config
        .join("projects")
        .join(encoded)
        .join(format!("{uuid}.jsonl"));
    Ok(path)
}

pub fn claude_entry(state: &AppState, user: i64, id: &str) -> Result<Value, AppError> {
    let uuid = id.parse::<Uuid>().map_err(|_| failed())?;
    let meta = entry(state, user, uuid).ok_or_else(failed)?;
    if meta["provider"] != "claude"
        || meta["claudeSessionId"] != id
        || !socket(uuid)
            .ok()
            .and_then(|p| fs::symlink_metadata(p).ok())
            .is_some_and(|m| m.file_type().is_socket())
    {
        return Err(failed());
    }
    Ok(meta)
}

/// Return only the transcript belonging to this owner's live dedicated Claude process.
fn claude_messages(
    state: &AppState,
    user: i64,
    id: &str,
) -> Result<(Value, Vec<crate::transcript::NormalizedMessage>), AppError> {
    let meta = claude_entry(state, user, id)?;
    let path = transcript_path(&meta)?;
    let messages = match crate::workspace::pinned(&path, false, Some(".claude")) {
        Ok(file) => {
            let metadata = file.metadata().map_err(|_| failed())?;
            if !metadata.is_file() || metadata.nlink() != 1 {
                return Err(failed());
            }
            crate::transcript::read_claude_file(file)
        }
        Err(_) if !path.exists() => Vec::new(),
        Err(_) => return Err(failed()),
    };
    Ok((meta, messages))
}
pub fn claude_history(
    state: &AppState,
    user: i64,
    id: &str,
    before: Option<&str>,
) -> Result<Value, AppError> {
    let (meta, messages) = claude_messages(state, user, id)?;
    let cwd = meta["cwd"].as_str().ok_or_else(failed)?;
    let observed_model = messages
        .iter()
        .rev()
        .filter_map(|m| m.model.as_deref())
        .find(|m| !m.trim().is_empty() && !m.starts_with('<'));
    let model = observed_model.map(str::to_owned).or_else(|| {
        meta["model"]
            .as_str()
            .filter(|m| !m.is_empty())
            .map(str::to_owned)
    });
    let page = crate::transcript::slice_history_page(&messages, 100, before);
    let (messages, has_more, total, cursor_lost) = crate::transcript::history_page_json(&page);
    Ok(
        json!({"session":{"id":id,"title":meta["title"],"provider":"claude","model":model,"effort":meta["effort"],"cwd":cwd},"messages":messages,"hasMore":has_more,"total":total,"cursorLost":cursor_lost}),
    )
}

pub fn claude_image(
    state: &AppState,
    user: i64,
    id: &str,
    message: &str,
    index: usize,
    tool: bool,
) -> Result<(String, Vec<u8>), AppError> {
    let (_, messages) = claude_messages(state, user, id)?;
    if tool {
        let images = crate::transcript::tool_result_images(&messages, message);
        let image = images.get(index).ok_or_else(failed)?;
        let bytes = crate::transcript::decode_tool_image(&image.media_type, &image.data)
            .ok_or_else(failed)?;
        Ok((image.media_type.clone(), bytes))
    } else {
        let images = crate::transcript::message_attachments(&messages, message);
        crate::transcript::read_user_turn_image(images.get(index)).ok_or_else(failed)
    }
}

pub async fn connect(state: &AppState, user: i64, id: &str) -> Option<tokio::net::UnixStream> {
    use tokio::io::AsyncReadExt;
    let uuid = id.parse::<Uuid>().ok()?;
    entry(state, user, uuid)?;
    let mut pipe = tokio::net::UnixStream::connect(socket(uuid).ok()?)
        .await
        .ok()?;
    let mut hello = [0u8; 16];
    tokio::time::timeout(Duration::from_secs(2), pipe.read_exact(&mut hello))
        .await
        .ok()?
        .ok()?;
    (hello == *uuid.as_bytes()).then_some(pipe)
}
pub fn rename(state: &AppState, user: i64, id: &str, title: &str) -> bool {
    let Ok(uuid) = id.parse::<Uuid>() else {
        return false;
    };
    let Some(mut meta) = entry(state, user, uuid) else {
        return false;
    };
    let title = title.trim();
    if title.is_empty() || title.chars().count() > 64 || title.chars().any(char::is_control) {
        return false;
    }
    meta["title"] = json!(title);
    state.db.update_pty(uuid, &meta.to_string())
}
fn forget(id: Uuid) {
    if let Ok(conn) = rusqlite::Connection::open_with_flags(
        config::database_path(),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
    ) {
        let _ = conn.execute("DELETE FROM app_config WHERE key=?", [format!("pty:{id}")]);
    }
}
struct Registration(Uuid);
impl Drop for Registration {
    fn drop(&mut self) {
        forget(self.0)
    }
}
struct Cleanup(PathBuf);
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
fn pair() -> io::Result<(fs::File, fs::File)> {
    let (mut master, mut slave) = (-1, -1);
    let size = libc::winsize {
        ws_row: 24,
        ws_col: 80,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: both out parameters and winsize are valid; libc accepts null name and termios.
    if unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null(),
            &size,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openpty returned two distinct owned descriptors on success.
    let files = unsafe { (fs::File::from_raw_fd(master), fs::File::from_raw_fd(slave)) };
    for fd in [master, slave] {
        // SAFETY: the files remain live and fcntl takes integer arguments only.
        if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(files)
}
type Size = (u16, u16);
fn size(file: &fs::File) -> io::Result<Size> {
    let mut ws = libc::winsize {
        ws_col: 0,
        ws_row: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: live PTY descriptor, writable output of the exact ioctl type.
    if unsafe { libc::ioctl(file.as_raw_fd(), libc::TIOCGWINSZ, &mut ws) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((ws.ws_col, ws.ws_row))
}
fn apply(file: &fs::File, (cols, rows): Size) -> io::Result<()> {
    let ws = libc::winsize {
        ws_col: cols,
        ws_row: rows,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: live PTY descriptor and initialized size passed synchronously.
    if unsafe { libc::ioctl(file.as_raw_fd(), libc::TIOCSWINSZ, &ws) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
#[derive(Default)]
struct SizeLease {
    owned: Option<(Size, Size)>,
    expires: Option<std::time::Instant>,
}
impl SizeLease {
    fn resize(&mut self, file: &fs::File, new: Size) -> io::Result<()> {
        let current = size(file)?;
        let original = match self.owned {
            Some((first, last)) if last == current => first,
            Some(_) => return Err(io::ErrorKind::InvalidData.into()),
            _ => current,
        };
        apply(file, new)?;
        self.owned = Some((original, new));
        self.expires = None;
        Ok(())
    }
    fn tick(
        &mut self,
        file: &fs::File,
        connected: bool,
        now: std::time::Instant,
    ) -> io::Result<()> {
        if connected {
            self.expires = None;
            return Ok(());
        }
        if let Some((first, last)) = self.owned {
            if now >= *self.expires.get_or_insert(now + Duration::from_secs(5)) {
                if size(file)? == last {
                    apply(file, first)?;
                }
                self.owned = None;
                self.expires = None;
            }
        }
        Ok(())
    }
}
fn accept_input(master: &mut fs::File, lease: &mut SizeLease, line: &[u8]) -> io::Result<()> {
    let value: Value = serde_json::from_slice(line)?;
    if value["type"] == "resize" {
        let cols = value["cols"]
            .as_u64()
            .filter(|n| (10..=500).contains(n))
            .ok_or(io::ErrorKind::InvalidData)?;
        let rows = value["rows"]
            .as_u64()
            .filter(|n| (3..=200).contains(n))
            .ok_or(io::ErrorKind::InvalidData)?;
        return lease.resize(master, (cols as u16, rows as u16));
    }
    if value["type"] != "input" {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let data = value["data"].as_str().ok_or(io::ErrorKind::InvalidData)?;
    if data.len() > 16384 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    master.write_all(data.as_bytes())
}
pub fn broker(args: &[String]) -> io::Result<()> {
    let [_, id, cli, permission, model, effort, resume @ ..] = args else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let id = id
        .parse::<Uuid>()
        .map_err(|_| io::ErrorKind::InvalidInput)?;
    let _registration = Registration(id);
    if !matches!(cli.as_str(), "claude" | "codex") {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut prompt = String::new();
    io::stdin().take(65536).read_to_string(&mut prompt)?;
    let program = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .map(|p| p.join(cli))
        .find(|p| p.is_file())
        .ok_or(io::ErrorKind::NotFound)?;
    let (mut master, slave) = pair()?;
    // A stopped foreground program must not block the broker or buffer a stale command indefinitely.
    // SAFETY: `master` owns a live fd and F_SETFL takes an integer bitmask.
    if unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut command = Command::new(program);
    command
        .env("TERM", "xterm-256color")
        .env("HOME", crate::config::workspace_home())
        .env_remove("TOKIO_WORKER_THREADS")
        .env_remove("JWT_SECRET")
        .env_remove("JMUX_ENV_FILE")
        .stdin(slave.try_clone()?)
        .stdout(slave.try_clone()?)
        .stderr(slave);
    match resume {
        [] => {}
        [thread, path]
            if cli == "codex"
                && Uuid::parse_str(thread).is_ok()
                && std::path::Path::new(path).is_absolute() =>
        {
            command.args(["resume", "--remote", &format!("unix://{path}"), thread]);
        }
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    }
    if cli == "claude" {
        command.args(["--session-id", &id.to_string()]);
    }
    if permission == "restricted" {
        if cli == "codex" {
            command.args(["--sandbox", "read-only"]);
        } else {
            command.args(["--permission-mode", "plan"]);
        }
    }
    if permission == "full" {
        command.arg(if cli == "codex" {
            "--dangerously-bypass-approvals-and-sandbox"
        } else {
            "--dangerously-skip-permissions"
        });
    }
    if !model.is_empty() {
        command.arg("--model").arg(model);
    }
    if !effort.is_empty() {
        if cli == "codex" {
            command
                .arg("--config")
                .arg(format!("model_reasoning_effort=\"{effort}\""));
        } else {
            command.arg("--effort").arg(effort);
        }
    }
    if !prompt.is_empty() {
        command.arg("--").arg(prompt);
    }
    // SAFETY: after stdio mapping fd 0 is the slave; no allocation on the successful child path.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let path = socket(id)?;
    let mut child = command.spawn()?;
    drop(command);
    let listener = UnixListener::bind(&path)?;
    let _cleanup = Cleanup(path);
    let mut lease = SizeLease::default();
    let mut client: Option<UnixStream> = None;
    let mut buffer = [0u8; 8192];
    let mut replay = Vec::new();
    let mut input = Vec::new();
    let poll = |fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    while child.try_wait()?.is_none() {
        lease.tick(&master, client.is_some(), std::time::Instant::now())?;
        let mut fds = [
            poll(master.as_raw_fd()),
            poll(listener.as_raw_fd()),
            poll(client.as_ref().map_or(-1, AsRawFd::as_raw_fd)),
        ];
        // SAFETY: fds remains writable and all three entries remain alive across poll.
        if unsafe { libc::poll(fds.as_mut_ptr(), 3, 250) } < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        if fds[0].revents != 0 {
            let Ok(n) = master.read(&mut buffer) else {
                break;
            };
            if n == 0 {
                break;
            }
            replay.extend_from_slice(&buffer[..n]);
            if replay.len() > 256 * 1024 {
                replay.drain(..replay.len() - 192 * 1024);
            }
            if client
                .as_mut()
                .is_some_and(|c| c.write_all(&buffer[..n]).is_err())
            {
                client = None;
            }
        }
        if fds[2].revents != 0 {
            if let Some(ref mut c) = client {
                let n = c.read(&mut buffer).unwrap_or(0);
                input.extend_from_slice(&buffer[..n]);
                if n == 0 || input.len() > 128 * 1024 {
                    client = None;
                }
                while client.is_some() {
                    let Some(end) = input.iter().position(|b| *b == b'\n') else {
                        break;
                    };
                    if child.try_wait()?.is_some() {
                        return Ok(());
                    }
                    if serde_json::from_slice::<Value>(&input[..end])
                        .is_ok_and(|v| v["type"] == "close" && v["sessionId"] == id.to_string())
                    {
                        child.kill()?;
                        child.wait()?;
                        return Ok(());
                    }
                    if accept_input(&mut master, &mut lease, &input[..end]).is_err() {
                        client = None;
                    }
                    input.drain(..=end);
                }
            }
        }
        if fds[1].revents != 0 {
            let (mut stream, _) = listener.accept()?;
            if client.is_some() {
                continue;
            }
            stream.set_write_timeout(Some(Duration::from_secs(1)))?;
            if stream
                .write_all(id.as_bytes())
                .and_then(|_| stream.write_all(&replay))
                .is_ok()
            {
                client = Some(stream);
                input.clear();
            }
        }
    }
    drop(master);
    let _ = child.wait();
    Ok(())
}

#[test]
fn lease_grace_and_external_resize() {
    use std::time::Instant;
    let (master, slave) = pair().unwrap();
    let mut l = SizeLease::default();
    let start = Instant::now();
    l.resize(&master, (42, 19)).unwrap();
    l.tick(&master, false, start).unwrap();
    l.tick(&master, true, start + Duration::from_secs(4))
        .unwrap();
    assert_eq!(size(&slave).unwrap(), (42, 19));
    l.tick(&master, false, start + Duration::from_secs(5))
        .unwrap();
    l.tick(&master, false, start + Duration::from_secs(11))
        .unwrap();
    assert_eq!(size(&slave).unwrap(), (80, 24));
    l.resize(&master, (100, 30)).unwrap();
    apply(&slave, (130, 43)).unwrap();
    l.tick(&master, false, start).unwrap();
    l.tick(&master, false, start + Duration::from_secs(6))
        .unwrap();
    assert_eq!(size(&slave).unwrap(), (130, 43));
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn dedicated_transcript_is_bound_to_owner_and_session() {
    use base64::Engine;
    use std::os::unix::fs::symlink;
    if std::env::var_os("JMUX_DEDICATED_TEST_CHILD").is_none() {
        let home = std::env::temp_dir().join(format!("jmux-history-{}", Uuid::new_v4()));
        fs::create_dir_all(&home).unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "dedicated::dedicated_transcript_is_bound_to_owner_and_session",
                "--nocapture",
            ])
            .env("HOME", &home)
            .env("JMUX_WORKSPACE_HOME", &home)
            .env_remove("CLAUDE_CONFIG_DIR")
            .env("JMUX_DEDICATED_TEST_CHILD", "1")
            .status()
            .unwrap();
        fs::remove_dir_all(home).unwrap();
        assert!(status.success());
        return;
    }
    let (state, dir) = crate::tests::test_state();
    let user = state.db.ensure_owner_user().id;
    let id = Uuid::new_v4();
    let cwd = config::workspace_home().to_string_lossy().to_string();
    let meta = json!({"id":id.to_string(),"title":"test","provider":"claude","owner":user,"cwd":cwd,"claudeSessionId":id.to_string()});
    state.db.set_config(&format!("pty:{id}"), &meta.to_string());
    let _listener = UnixListener::bind(socket(id).unwrap()).unwrap();
    let encoded: String = cwd
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let project = config::workspace_home()
        .join(".claude/projects")
        .join(encoded);
    fs::create_dir_all(&project).unwrap();
    let file = project.join(format!("{id}.jsonl"));
    let mut output = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(2, 2)
        .write_to(&mut output, image::ImageFormat::Png)
        .unwrap();
    let image = base64::engine::general_purpose::STANDARD.encode(output.into_inner());
    let line = json!({"type":"user","uuid":"msg-one","message":{"content":[{"type":"text","text":"hello"},{"type":"image","source":{"type":"base64","media_type":"image/png","data":image}}]}});
    fs::write(&file, format!("{line}\n")).unwrap();
    let history = claude_history(&state, user, &id.to_string(), None).unwrap();
    assert_eq!(history["messages"][0]["content"], "hello");
    assert_eq!(history["messages"][0]["userImages"][0]["index"], 0);
    assert_eq!(
        claude_image(&state, user, &id.to_string(), "msg-one", 0, false)
            .unwrap()
            .0,
        "image/png"
    );
    assert!(claude_history(&state, user + 1, &id.to_string(), None).is_err());
    assert!(claude_history(&state, user, &Uuid::new_v4().to_string(), None).is_err());
    fs::remove_file(&file).unwrap();
    let outside = project.join("outside.jsonl");
    fs::write(&outside, format!("{line}\n")).unwrap();
    symlink(&outside, &file).unwrap();
    assert!(claude_history(&state, user, &id.to_string(), None).is_err());
    drop(_listener);
    drop(state);
    let _ = fs::remove_dir_all(dir);
}
