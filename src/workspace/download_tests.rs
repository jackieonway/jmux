use super::*;
use crate::auth;
use axum::{body::to_bytes, extract::ConnectInfo, http::Request};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, net::SocketAddr};
use tower::ServiceExt;

async fn bytes(r: Response) -> axum::body::Bytes {
    to_bytes(r.into_body(), 6 << 20).await.unwrap()
}

#[tokio::test]
async fn download_contract() {
    #[cfg(windows)]
    if std::env::var_os("JMUX_TEST_DOWNLOAD_CHILD").is_none() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&root).unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "workspace::download_tests::download_contract"])
            .env("JMUX_TEST_DOWNLOAD_CHILD", "1")
            .env("JMUX_WORKSPACE_HOME", &root)
            .env_remove("JMUX_WORKSPACE_ROOTS")
            .env_remove("JMUX_APK_ROOTS")
            .env("TEMP", &root)
            .env("TMP", &root)
            .status()
            .unwrap();
        fs::remove_dir_all(root).unwrap();
        assert!(result.success());
        return;
    }
    let (state, dir) = crate::tests::test_state();
    let owner = state.db.ensure_owner_user();
    let other = state.db.create_user("other", "fixture").unwrap();
    for device in ["device-a", "device-b"] {
        let (code, _, _) = state.db.create_pairing_token(60_000);
        state
            .db
            .consume_pairing_token_and_create_credential(&code, device, b"fixture", 0, device, &[])
            .unwrap();
    }
    let token = auth::generate_token(&state, &owner, Some("device-a".into()));
    let wrong_device = auth::generate_token(&state, &owner, Some("device-b".into()));
    let wrong_user = auth::generate_token(&state, &other, Some("device-a".into()));
    let session = auth::get_authenticated_session(&state, &token).unwrap();
    let app = crate::build_router(state.clone());
    let name = "产物 甲 +#.apk";
    let path = dir.join(name);
    let data: Vec<u8> = (0..PREVIEW_LIMIT + 37213)
        .map(|x| ((x ^ (x >> 9)) % 251) as u8)
        .collect();
    fs::write(&path, &data).unwrap();
    let get = |file: &Path, download: bool| {
        #[cfg(windows)]
        let input = file.to_str().unwrap();
        #[cfg(target_os = "linux")]
        let input = file.to_str().unwrap().strip_prefix('/').unwrap();
        file_response(dir.to_str().unwrap(), input, download)
    };
    let preview = get(&path, false).unwrap();
    assert_eq!(
        preview.headers()["x-jmux-download-size"],
        data.len().to_string()
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes(preview).await).unwrap()["previewUnavailable"],
        true
    );
    assert!(get(&dir.join("../outside"), true).is_err());
    let ticket =
        state
            .downloads
            .prepare(&session, &json!({"ticket":true}), get(&path, true).unwrap());
    let issued: Value = serde_json::from_slice(&bytes(ticket).await).unwrap();
    assert_eq!(issued["size"], data.len());
    let url = issued["url"].as_str().unwrap();
    assert!(url.ends_with(&encoded(name)));
    assert!(!url.contains("device"));
    let call = |method: &str, url: &str, token: &str, ranges: &[&str]| {
        let mut request = Request::builder()
            .method(method)
            .uri(url)
            .header("host", "127.0.0.1")
            .header("cookie", format!("jmux_auth={token}"));
        for range in ranges {
            request = request.header("range", *range);
        }
        let mut request = request.body(Body::empty()).unwrap();
        request
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 12345))));
        let app = app.clone();
        async move { app.oneshot(request).await.unwrap() }
    };
    let head = call("HEAD", url, &token, &[]).await;
    assert_eq!(head.status(), 200);
    assert_eq!(head.headers()["content-length"], data.len().to_string());
    assert_eq!(head.headers()["accept-ranges"], "bytes");
    assert_eq!(head.headers()["cache-control"], "no-store");
    assert_eq!(head.headers()["x-accel-buffering"], "no");
    assert!(head.headers()["content-disposition"]
        .to_str()
        .unwrap()
        .ends_with(&format!("filename*=UTF-8''{}", encoded(name))));
    assert!(bytes(head).await.is_empty());
    #[cfg(windows)]
    {
        // 持有只读共享句柄期间，Windows 直接拒绝替换或截断。
        assert!(fs::rename(&path, dir.join("old")).is_err());
        assert!(fs::write(&path, "replacement").is_err());
    }
    for invalid in [
        &["bytes=0-1,3-4"][..],
        &["bytes=+1-"],
        &["bytes=3-2"],
        &["bytes=-0"],
        &["bytes=99999999-"],
        &["bytes=0-2", "bytes=5-"],
    ] {
        let r = call("GET", url, &token, invalid).await;
        assert_eq!(r.status(), 416);
        assert_eq!(
            r.headers()["content-range"],
            format!("bytes */{}", data.len())
        );
        assert!(bytes(r).await.is_empty());
    }
    let start = call("GET", url, &token, &["bytes=0-1024000"]).await;
    let rest = call("GET", url, &token, &["bytes=1024001-"]).await;
    assert_eq!(start.status(), 206);
    assert_eq!(rest.status(), 206);
    assert_eq!(
        rest.headers()["content-range"],
        format!("bytes 1024001-{}/{}", data.len() - 1, data.len())
    );
    let (first, last, whole) = tokio::join!(
        bytes(start),
        bytes(rest),
        bytes(call("GET", url, &token, &[]).await)
    );
    assert_eq!([&first[..], &last[..]].concat(), data);
    assert_eq!(Sha256::digest(&whole), Sha256::digest(&data));
    assert_eq!(
        bytes(call("GET", url, &token, &["bytes=-17"]).await)
            .await
            .as_ref(),
        &data[data.len() - 17..]
    );
    for wrong in [&wrong_user, &wrong_device] {
        assert_eq!(call("GET", url, wrong, &[]).await.status(), 404);
    }
    assert_eq!(
        call("GET", &format!("{url}x"), &token, &[]).await.status(),
        404
    );
    assert_eq!(call("GET", url, "", &[]).await.status(), 401);
    assert!(state.db.logout_device(owner.id, Some("device-a")));
    let fresh = auth::generate_token(&state, &owner, Some("device-a".into()));
    assert_eq!(call("GET", url, &token, &[]).await.status(), 401);
    assert_eq!(call("GET", url, &fresh, &[]).await.status(), 404);
    let fresh_session = auth::get_authenticated_session(&state, &fresh).unwrap();
    let ticket = state.downloads.prepare(
        &fresh_session,
        &json!({"ticket":true}),
        get(&path, true).unwrap(),
    );
    let issued: Value = serde_json::from_slice(&bytes(ticket).await).unwrap();
    let url = issued["url"].as_str().unwrap();
    assert_eq!(call("HEAD", url, &fresh, &[]).await.status(), 200);
    assert!(state.db.revoke_credential("device-a").unwrap().is_some());
    assert_eq!(call("GET", url, &fresh, &[]).await.status(), 401);
    let device = auth::get_authenticated_session(&state, &wrong_device).unwrap();
    let ticket =
        state
            .downloads
            .prepare(&device, &json!({"ticket":true}), get(&path, true).unwrap());
    let issued: Value = serde_json::from_slice(&bytes(ticket).await).unwrap();
    let url = issued["url"].as_str().unwrap();
    assert_eq!(call("HEAD", url, &wrong_device, &[]).await.status(), 200);
    for ticket in state.downloads.0.lock().unwrap().values_mut() {
        let remain = ticket.expires.saturating_duration_since(Instant::now());
        assert!((250..=300).contains(&remain.as_secs()));
        ticket.expires = Instant::now();
    }
    assert_eq!(call("GET", url, &wrong_device, &[]).await.status(), 404);
    drop((state, app));
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(windows)]
#[test]
fn apk_directory_contract() {
    let key = "JMUX_TEST_APK_CHILD";
    if let Ok(id) = std::env::var(key) {
        let root = std::env::temp_dir().join(uuid::Uuid::parse_str(&id).unwrap().to_string());
        let dir = root.join("工作");
        let allowed = root.join("产物 甲");
        let other = root.join("产物 乙");
        let read = |path: &Path, download| {
            file_response(dir.to_str().unwrap(), path.to_str().unwrap(), download)
        };
        // 与生产启动相同，先绑定工作区和 APK 根，再处理文件请求。
        assert!(windows::workspaces().is_some());
        assert!(read(&allowed.join("demo.apk"), true).is_ok());
        assert!(read(&allowed.join("demo.apk"), false).is_ok());
        assert!(read(&allowed.join("demo.pdf"), true).is_err());
        assert!(read(&allowed.join("..").join("产物 乙/demo.apk"), true).is_err());
        assert!(read(&other.join("demo.apk"), true).is_err());
        assert!(windows::within(dir.to_str().unwrap(), allowed.to_str().unwrap()).is_err());
        fs::rename(&allowed, root.join("old")).unwrap();
        fs::create_dir(&allowed).unwrap();
        fs::write(allowed.join("demo.apk"), "replacement").unwrap();
        assert!(read(&allowed.join("demo.apk"), true).is_err());
        return;
    }
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let dir = root.join("工作");
    let allowed = root.join("产物 甲");
    fs::create_dir_all(&dir).unwrap();
    for path in [&allowed, &root.join("产物 乙")] {
        fs::create_dir(path).unwrap();
        fs::write(path.join("demo.apk"), "fixture").unwrap();
        fs::write(path.join("demo.pdf"), "fixture").unwrap();
    }
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "workspace::download_tests::apk_directory_contract",
        ])
        .env(key, root.file_name().unwrap())
        .env("JMUX_WORKSPACE_HOME", &dir)
        .env_remove("JMUX_WORKSPACE_ROOTS")
        .env(
            "JMUX_APK_ROOTS",
            std::env::join_paths([&allowed, root.ancestors().last().unwrap()]).unwrap(),
        )
        .status()
        .unwrap();
    fs::remove_dir_all(root).unwrap();
    assert!(result.success());
}
