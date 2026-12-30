use super::*;
use crate::{auth, tests::test_state, windows_data::verify_private_path};
use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::Request,
};
use std::{env, fs, net::SocketAddr, path::PathBuf, process::Command, sync::Arc};
use tower::ServiceExt;
use uuid::Uuid;

#[test]
fn codex_windows_filter_private_fields() {
    let now = now_ms() / 1000;
    let raw = json!({"accountId":"private", "rateLimits":{
        "primary":{"usedPercent":90,"windowDurationMins":300,"resetsAt":now+60},
        "secondary":{"usedPercent":101,"windowDurationMins":10080,"resetsAt":now-1},
        "limitName":"private"}});
    let result = codex_snapshot(Ok(raw));
    assert_eq!(result["state"], "ok");
    assert!(!result.to_string().contains("private"));
    assert_eq!(result["windows"][0]["usedPercent"], 90.0);
    assert_eq!(result["windows"][0]["resetsAt"], (now + 60) * 1000);
    assert_eq!(result["windows"][1]["expired"], true);
    assert_eq!(result["windows"][1]["exhausted"], true);
    assert_eq!(
        codex_snapshot(Ok(json!({"rateLimits":{}})))["state"],
        "unsupported"
    );
    assert_eq!(
        codex_snapshot(Ok(json!({"rateLimits":{"primary":{"usedPercent":-1}}})))["state"],
        "unreadable"
    );
    for (code, message, expected) in [
        ("CODEX_OFFLINE", "", "disabled"),
        ("CODEX_UNAUTHORIZED", "401 private", "unauthorized"),
        ("CODEX_UNTRUSTED_ENDPOINT", "", "untrusted"),
        ("CODEX_FORBIDDEN", "", "unauthorized"),
        ("CODEX_TIMEOUT", "", "unreadable"),
        ("CODEX_FAILED", "internal private", "unreadable"),
    ] {
        let result = codex_snapshot(Err(AppError::new(503, code, message)));
        assert_eq!(result["state"], expected);
        assert!(!result.to_string().contains("private"));
    }
}

#[test]
fn live_quota_reads_the_same_windows_as_parity() {
    let seconds = now_ms() / 1000 + 7200;
    let raw = json!({"accountId":"private","rateLimitsByLimitId":{"codex":{}},
    "rateLimits":{"primary":{"usedPercent":24,"windowDurationMins":300,"resetsAt":seconds},
        "secondary":{"usedPercent":11,"windowDurationMins":10080,"resetsAt":seconds*1000}
    }});
    let pools = json!({"rateLimitsByLimitId":{"codex":raw["rateLimits"],"review":{"primary":{"usedPercent":99}}}});
    assert_eq!(codex_snapshot(Ok(pools))["windows"][0]["usedPercent"], 24.0);
    let q = codex_snapshot(Ok(raw));
    assert_eq!(q["source"], "appServer");
    assert_eq!(q["windows"][0]["usedPercent"], 24.0);
    assert_eq!(q["windows"][0]["windowMinutes"], 300);
    assert_eq!(q["windows"][1]["windowMinutes"], 10080);
    for w in q["windows"].as_array().unwrap() {
        assert_eq!(w["resetsAt"], seconds * 1000);
    }
    assert!(!q.to_string().contains("private"));
}

#[test]
fn account_diagnosis_is_redacted() {
    for (account, required, state, reason) in [
        (Value::Null, false, "unsupported", "provider_no_account"),
        (Value::Null, true, "unauthorized", "login_required"),
        (
            json!({"type":"chatgpt","email":"private"}),
            true,
            "unauthorized",
            "authentication_failed",
        ),
        (
            json!({"type":"apiKey"}),
            true,
            "unsupported",
            "provider_account",
        ),
        (
            json!({"type":"other"}),
            false,
            "unauthorized",
            "authentication_failed",
        ),
    ] {
        let result = account_reason(
            &json!({"account":account,"requiresOpenaiAuth":required,"userId":"private"}),
        );
        assert_eq!(result["state"], state);
        assert_eq!(result["reason"], reason);
        assert_eq!(result["windows"], json!([]));
        assert!(result["capturedAt"].is_null());
        assert!(!result.to_string().contains("private"));
    }
    assert_eq!(
        account_reason(&json!({"requiresOpenaiAuth":false}))["reason"],
        "authentication_failed"
    );
    for (code, reason) in [
        ("CODEX_UNTRUSTED_ENDPOINT", "untrusted_endpoint"),
        ("CODEX_FORBIDDEN", "access_denied"),
        ("CODEX_TIMEOUT", "timeout"),
        ("CODEX_OFFLINE", "offline"),
    ] {
        let result = codex_snapshot(Err(AppError::new(502, code, "private")));
        assert_eq!(result["reason"], reason);
        assert!(!result.to_string().contains("private"));
    }
}

#[tokio::test]
async fn quota_settings_contract() {
    if env::var_os("JMUX_TEST_QUOTA_ROOT").is_none() {
        let temp = env::temp_dir().join(format!("配额 测试-{}", Uuid::new_v4()));
        fs::create_dir(&temp).unwrap();
        let mut ok = true;
        for variant in ["write", "readonly", "no-preferences"] {
            let root = temp.join(variant);
            fs::create_dir(&root).unwrap();
            let mut cmd = Command::new(env::current_exe().unwrap());
            cmd.env_clear();
            for name in [
                "SystemRoot",
                "WINDIR",
                "PATH",
                "PATHEXT",
                "ComSpec",
                "JMUX_TEST_QUOTA_EXE",
            ] {
                if let Some(v) = env::var_os(name) {
                    cmd.env(name, v);
                }
            }
            for name in [
                "JMUX_TEST_QUOTA_ROOT",
                "HOME",
                "USERPROFILE",
                "LOCALAPPDATA",
                "APPDATA",
                "TEMP",
                "TMP",
            ] {
                cmd.env(name, &root);
            }
            let result = cmd
                .args(["--exact", "windows_quota::tests::quota_settings_contract"])
                .env("JMUX_TEST_QUOTA_VARIANT", variant)
                .env("JMUX_DATA_DIR", root.join("data"))
                .env("CLAUDE_CONFIG_DIR", root.join("用户 配置"))
                .env("CODEX_HOME", root.join("codex"))
                .env(
                    "JMUX_READ_ONLY",
                    if variant == "readonly" { "1" } else { "0" },
                )
                .env(
                    "JMUX_PREFERENCES",
                    if variant == "no-preferences" {
                        "0"
                    } else {
                        "1"
                    },
                )
                .status()
                .unwrap();
            ok &= result.success();
        }
        fs::remove_dir_all(temp).unwrap();
        assert!(ok);
        return;
    }
    let root = PathBuf::from(env::var_os("JMUX_TEST_QUOTA_ROOT").unwrap());
    assert_eq!(crate::config::data_dir(), root.join("data"));
    assert_eq!(
        PathBuf::from(env::var_os("CLAUDE_CONFIG_DIR").unwrap()),
        root.join("用户 配置")
    );
    let data = root.join("data");
    verify_private_path(&data, true).unwrap();
    let settings = root.join("用户 配置/settings.json");
    let (mut state, dir) = test_state();
    let origin = "https://fixture.invalid";
    Arc::get_mut(&mut state).unwrap().boot_config.public_origin = Some(origin.to_owned());
    let token = auth::generate_token(&state, &state.db.ensure_owner_user(), None);
    let app = crate::build_router(state.clone());
    let other = state
        .db
        .create_user("other", "disabled:passkey-only")
        .unwrap();
    let foreign = auth::generate_token(&state, &other, None);
    for path in [
        "/api/jmux/status/claude-quota",
        "/api/jmux/status",
        "/api/jmux/capabilities",
    ] {
        let mut req = Request::builder()
            .uri(path)
            .header("host", "127.0.0.1")
            .header("cookie", format!("jmux_auth={foreign}"))
            .body(Body::empty())
            .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo("127.0.0.1:3456".parse::<SocketAddr>().unwrap()));
        let response = app.clone().oneshot(req).await.unwrap();
        if path.ends_with("claude-quota") {
            assert_eq!(response.status(), 403);
            continue;
        }
        assert_eq!(response.status(), 200);
        let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        if path.ends_with("/status") {
            assert!(body.get("quotas").is_none());
        } else {
            assert_eq!(body["capabilities"]["quota"], false);
        }
    }
    let put = |enabled: bool, id: Uuid, signed: bool, stale: bool| {
        let mut req = Request::builder()
            .method("PUT")
            .uri("/api/jmux/status/claude-quota")
            .header("origin", origin)
            .header("host", "127.0.0.1")
            .header("x-jmux-boot", if stale { "old" } else { &state.boot_id })
            .header("x-jmux-protocol", "2")
            .header("x-jmux-assets", crate::asset_revision());
        if signed {
            req = req.header("cookie", format!("jmux_auth={token}"));
        }
        let mut req = req
            .body(Body::from(
                json!({"enabled":enabled,"operationId":id.to_string()}).to_string(),
            ))
            .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo("127.0.0.1:3456".parse::<SocketAddr>().unwrap()));
        let app = app.clone();
        async move {
            let response = app.oneshot(req).await.unwrap();
            let code = response.status().as_u16();
            let body = to_bytes(response.into_body(), 65536).await.unwrap();
            (code, serde_json::from_slice::<Value>(&body).unwrap())
        }
    };
    let id = Uuid::new_v4();
    assert_eq!(claude()["state"], "disabled");
    assert_eq!(put(true, id, false, false).await.0, 401);
    if env::var("JMUX_TEST_QUOTA_VARIANT").unwrap() != "write" {
        assert_eq!(put(true, id, true, false).await.0, 403);
        assert!(!settings.exists());
        return;
    }
    assert_eq!(put(true, id, true, true).await.0, 409);
    assert!(!settings.exists());
    let result = put(true, id, true, false).await;
    assert_eq!(result.0, 200, "{result:?}");
    assert_eq!(result.1["claude"]["capture"], "on");
    assert_eq!(result.1["claude"]["state"], "waiting");
    let original = fs::read(&settings).unwrap();
    assert_eq!(put(true, id, true, false).await, result);
    assert_eq!(put(false, id, true, false).await.0, 409);
    assert_eq!(put(true, Uuid::new_v4(), true, false).await.0, 200);
    assert_eq!(fs::read(&settings).unwrap(), original);
    exercise_snapshots(&settings, &data);
    assert_eq!(put(false, Uuid::new_v4(), true, false).await.0, 200);
    assert!(!settings.exists());
    change(false).unwrap();
    assert_eq!(claude()["capture"], "off");
    let bytes = b"\xef\xbb\xbf{\n  \"theme\" : \"dark\"\n}\n";
    fs::write(&settings, bytes).unwrap();
    change(true).unwrap();
    change(false).unwrap();
    assert_eq!(fs::read(&settings).unwrap(), bytes);
    fs::write(&settings, "{").unwrap();
    assert!(change(true).is_err());
    assert_eq!(fs::read_to_string(&settings).unwrap(), "{");
    let custom =
        json!({"statusLine":{"type":"command","command":"custom-jmux-helper"},"theme":"light"});
    fs::write(&settings, custom.to_string()).unwrap();
    assert_eq!(put(true, Uuid::new_v4(), true, false).await.0, 409);
    assert_eq!(fs::read_to_string(&settings).unwrap(), custom.to_string());
    fs::write(&settings, r#"{"theme":"dark","custom":"private"}"#).unwrap();
    change(true).unwrap();
    let record = data.join("claude-quota-owner.json");
    assert!(!fs::read_to_string(&record).unwrap().contains("private"));
    let mut config: Value = serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
    config["theme"] = json!("light");
    fs::write(&settings, config.to_string()).unwrap();
    change(false).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&settings).unwrap()).unwrap(),
        json!({"theme":"light","custom":"private"})
    );
    change(true).unwrap();
    fs::write(&settings, custom.to_string()).unwrap();
    assert_eq!(claude()["capture"], "custom");
    assert!(change(false).is_err());
    assert!(change(true).is_err());
    assert_eq!(fs::read_to_string(&settings).unwrap(), custom.to_string());
    fs::hard_link(&settings, root.join("alias")).unwrap();
    assert_eq!(claude()["state"], "unreadable");
    assert!(change(true).is_err());
    drop((state, app));
    fs::remove_dir_all(dir).unwrap();
}

fn exercise_snapshots(settings: &std::path::Path, data: &std::path::Path) {
    use std::{io::Write, process::Stdio};
    let owner = data.join("claude-quota-owner.json");
    let mut marker: Value = serde_json::from_slice(&fs::read(&owner).unwrap()).unwrap();
    let mut config: Value = serde_json::from_slice(&fs::read(settings).unwrap()).unwrap();
    let command = marker["command"].as_str().unwrap();
    let (_, tail) = command.split_once(" --claude-quota ").unwrap();
    let id = tail.split_whitespace().last().unwrap().to_owned();
    let file = data.join(format!("claude-quota-{id}.json"));
    fs::write(&file, "not-json").unwrap();
    assert_eq!(claude()["state"], "unreadable");
    assert_eq!(claude()["capture"], "on");
    let now = now_ms();
    fs::write(&file,json!({"capturedAt":now,"five_hour":{"utilization":91.5,"resets_at":now+70000},"seven_day":{"utilization":101,"resets_at":now-1},"name":"private"}).to_string()).unwrap();
    let result = claude();
    assert_eq!(result["state"], "ok");
    assert_eq!(result["windows"][0]["windowMinutes"], 300);
    assert_eq!(result["windows"][1]["windowMinutes"], 10080);
    assert_eq!(result["windows"][1]["expired"], true);
    assert_eq!(result["windows"][1]["exhausted"], true);
    assert!(!result.to_string().contains("private"));
    // 旧路径的状态栏必须由用户重新确认，启动、读取或刷新都不主动修复。
    let candidate = env::var_os("JMUX_TEST_QUOTA_EXE").map(PathBuf::from);
    let moved = candidate
        .clone()
        .unwrap_or_else(|| data.join("moved-jmux.exe"));
    let moved_cmd = format!(
        "\"{}\" --claude-quota {tail}",
        moved.to_str().unwrap().replace('\\', "/")
    );
    config["statusLine"]["command"] = json!(moved_cmd);
    marker["command"] = json!(moved_cmd);
    fs::write(settings, config.to_string()).unwrap();
    fs::write(&owner, marker.to_string()).unwrap();
    assert_eq!(claude()["capture"], "moved");
    assert_eq!(fs::read_to_string(settings).unwrap(), config.to_string());
    if let Some(bin) = candidate.as_ref() {
        let mut child = Command::new(bin)
            .args(["--claude-quota", data.to_str().unwrap(), &id])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let payload = json!({"cwd":"private","transcript_path":"private","rate_limits":{"five_hour":{"used_percent":97,"resets_at":now/1000+20},"seven_day":{"utilization":11,"resets_at":now+20000},"token":"private"}});
        child
            .stdin
            .take()
            .unwrap()
            .write_all(payload.to_string().as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        assert!(out.stdout.is_empty() && out.stderr.is_empty());
        let sample = fs::read_to_string(&file).unwrap();
        assert!(!sample.contains("private"));
        let value: Value = serde_json::from_str(&sample).unwrap();
        assert_eq!(value["five_hour"]["utilization"], 97.0);
        assert_eq!(value["five_hour"]["resets_at"], (now / 1000 + 20) * 1000);
        assert_eq!(value["seven_day"]["resets_at"], now + 20000);
    }
    change(true).unwrap();
    assert!(!file.exists());
    assert_eq!(claude()["capture"], "on");
    assert_eq!(claude()["state"], "waiting");
    if let Some(bin) = candidate.as_ref() {
        let stale = Command::new(bin)
            .args(["--claude-quota", data.to_str().unwrap(), &id])
            .stdin(Stdio::null())
            .status()
            .unwrap();
        assert!(!stale.success());
        assert!(!file.exists());
    }
}

#[tokio::test]
#[ignore = "仅在 tests/windows_quota.py 指定的临时未登录控制端点执行"]
async fn isolated_account_quota() {
    let client = CodexTasks::new();
    assert_eq!(
        env::var_os("JMUX_TEST_CODEX_SOCKET").unwrap(),
        client.socket_path
    );
    assert_eq!(client.control_status().await, "ready");
    let value = codex(&client, false).await;
    if env::var_os("JMUX_TEST_ROLLOUT").is_some() {
        assert_eq!(value["state"], "ok");
        assert_eq!(value["source"], "rollout");
        assert_eq!(value["windows"][0]["usedPercent"], 23.5);
        assert_eq!(value["windows"][0]["windowMinutes"], 300.0);
        assert_eq!(value["windows"][1]["usedPercent"], 57.0);
        assert_eq!(value["windows"][1]["windowMinutes"], 10080.0);
        assert_eq!(value["windows"][1]["expired"], false);
        if env::var("JMUX_TEST_ROLLOUT").as_deref() == Ok("stale") {
            let reason = if env::var_os("JMUX_TEST_PROVIDER").is_some() {
                "provider_no_account"
            } else {
                "login_required"
            };
            assert_eq!(value["reason"], reason);
            assert!(value["capturedAt"].as_i64().unwrap() < now_ms() - 900_000);
        } else {
            assert!(value.get("reason").is_none());
            let refreshed = codex(&client, true).await;
            assert_eq!(refreshed["source"], "rollout");
            assert_eq!(refreshed["capturedAt"], value["capturedAt"]);
            assert_eq!(
                refreshed["reason"],
                if env::var_os("JMUX_TEST_PROVIDER").is_some() {
                    "provider_no_account"
                } else {
                    "login_required"
                }
            );
        }
        return;
    }
    let provider = env::var_os("JMUX_TEST_PROVIDER").is_some();
    let (state, reason) = if provider {
        ("unsupported", "provider_no_account")
    } else {
        ("unauthorized", "login_required")
    };
    assert_eq!(value["state"], state);
    assert_eq!(value["reason"], reason);
    println!("额度诊断已核对 {reason}");
    assert_eq!(value["windows"], json!([]));
}
