use super::*;
use std::process::Command;
struct Sandbox(PathBuf);
impl Drop for Sandbox {
    fn drop(&mut self) {
        for name in ["a", "b"] {
            let _ = Command::new("tmux")
                .arg("-S")
                .arg(self.0.join(name))
                .arg("kill-server")
                .output();
        }
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}
#[tokio::test]
async fn independent_sockets() {
    if std::env::var_os("JMUX_PANE_FIXTURE").is_none() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&dir).unwrap();
        let _sandbox = Sandbox(dir.clone());
        std::fs::copy("/bin/bash", dir.join("claude")).unwrap();
        for name in ["a", "b"] {
            assert!(Command::new("tmux")
                .env_remove("TMUX")
                .env("HOME", &dir)
                .arg("-S")
                .arg(dir.join(name))
                .args(["-f", "/dev/null", "new-session", "-d", "-s", "fixture"])
                .arg(dir.join("claude"))
                .args(["-c", "read -t 90 line"])
                .status()
                .unwrap()
                .success());
        }
        let inventory = json!([{"path":dir.join("a")},{"path":dir.join("b")}]);
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tmux::isolated::independent_sockets",
                "--nocapture",
            ])
            .env("JMUX_PANE_FIXTURE", "1")
            .env("HOME", dir)
            .env("JMUX_TMUX_SOCKETS", inventory.to_string())
            .status()
            .unwrap();
        assert!(child.success());
        return;
    }
    let d = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let d = discover_sessions().await;
            if d.ok && d.sessions.len() == 2 && d.sessions.iter().all(|s| s.agent_pid.is_some()) {
                break d;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("isolated pane processes did not become ready");
    assert!(d.ok);
    assert_eq!(d.sessions.len(), 2);
    let a = &d.sessions[0];
    let b = &d.sessions[1];
    let root = PathBuf::from(std::env::var_os("HOME").unwrap());
    assert_eq!(root.parent(), Some(std::env::temp_dir().as_path()));
    assert!(uuid::Uuid::parse_str(root.file_name().unwrap().to_str().unwrap()).is_ok());
    for (target, name) in [(a, "a"), (b, "b")] {
        assert_eq!(target.tmux.socket_path, root.join(name).to_str().unwrap());
        assert_eq!(
            std::fs::read_link(format!("/proc/{}/exe", target.agent_pid.unwrap())).unwrap(),
            root.join("claude")
        );
    }
    assert_eq!(a.tmux.pane_id, b.tmux.pane_id);
    assert_ne!(jmux_session_id(&a.tmux), jmux_session_id(&b.tmux));
    assert!(!a.binding_verified && a.transcript_path.is_none());
    let generation = json!({"pid":a.agent_pid,"startedAtMs":a.started_at_ms});
    let target = assert_fresh_external_tmux_target(Some(&json!(a.tmux)), Some(&generation))
        .await
        .unwrap();
    assert!(
        assert_fresh_external_tmux_target(Some(&json!(b.tmux)), Some(&generation))
            .await
            .is_err()
    );
    let hub = crate::realtime::Hub::default();
    let mut discovery = crate::realtime::Feed::default();
    assert!(discovery
        .subscribe(&hub, false, &json!({"protocolVersion":1}))
        .await
        .is_none());
    let first = discovery.next().await.unwrap();
    assert_eq!(first["rows"].as_array().unwrap().len(), 2);
    let mut feed = crate::realtime::Feed::default();
    let request = json!({"protocolVersion":1,"lane":"external","tmux":a.tmux,"process":generation});
    assert!(feed.subscribe(&hub, true, &request).await.is_none());
    assert_eq!(feed.next().await.unwrap()["kind"], "pane.attached");
    require_tmux_success(
        &a.tmux,
        &[
            "send-keys".into(),
            "-t".into(),
            a.tmux.pane_id.clone(),
            "fixture".into(),
        ],
    )
    .await
    .unwrap();
    let output = tokio::time::timeout(Duration::from_secs(5), feed.next())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(output["kind"], "pane.output");
    assert!(output["output"].as_str().unwrap().contains("fixture"));
    let fields = ["#{pane_pid}", "#{window_width}", "#{window_height}"];
    let before = read_tmux_pane_in_session(&b.tmux, &fields).await.unwrap();
    require_tmux_success(
        &a.tmux,
        &[
            "respawn-pane".into(),
            "-k".into(),
            "-t".into(),
            a.tmux.pane_id.clone(),
            "sleep 90".into(),
        ],
    )
    .await
    .unwrap();
    assert!(revalidate(&target).await.is_err());
    let event = tokio::time::timeout(Duration::from_secs(5), feed.next())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(event["kind"], "pane.invalidated");
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let event = discovery.next().await.unwrap();
            if event["kind"] == "discovery.delta" {
                assert_eq!(event["prevRevision"], first["revision"]);
                break;
            }
        }
    })
    .await
    .unwrap();
    assert!(kill_tmux_pane(&target).await.is_err());
    assert!(read_tmux_pane_in_session(&a.tmux, &fields).await.is_some());
    assert_eq!(
        read_tmux_pane_in_session(&b.tmux, &fields).await.unwrap(),
        before
    );
}
