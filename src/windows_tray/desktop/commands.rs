//! 仅提供本机管理所需的类型化操作，不接受任意命令、配置键或读取文件请求。
use super::*;
use crate::workspace::windows;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Deserialize)]
#[serde(
    tag = "op",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(super) enum Request {
    Status,
    Projects,
    Check,
    Pair,
    Ticket,
    Cancel,
    Startup,
    Export,
    OpenDesktop,
    WatchExit {
        channel: tauri::ipc::JavaScriptChannelId,
    },
    ExitList,
    Exit,
    Window {
        action: WindowAction,
    },
    Pause {
        paused: bool,
    },
    Revoke {
        id: String,
    },
    Browse {
        params: HashMap<String, String>,
    },
    Remote {
        id: String,
        level: usize,
        previous: usize,
    },
    Roots {
        roots: Vec<String>,
        root_id: Option<String>,
        directory_id: Option<String>,
    },
    Origin {
        origin: String,
        rp: String,
        port: u16,
    },
    Permission {
        index: usize,
        value: bool,
    },
    Tunnel {
        enabled: bool,
        values: [String; 4],
        token: String,
    },
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum WindowAction {
    Minimize,
    Maximize,
    Close,
    Drag,
}

fn env(k: &str) -> String {
    std::env::var(k).unwrap_or_default()
}

fn status() -> Value {
    let app = state();
    let cfg = config::read_deployment_config(&config::env_map()).config;
    let mut devices = Vec::new();
    let mut sessions = Vec::new();
    if let Some(s) = &app {
        for d in s.db.list_credentials() {
            let added = chrono::DateTime::from_timestamp_millis(d.created_at)
                .map(|date| {
                    date.with_timezone(&chrono::Local)
                        .format("%Y-%m-%d %H:%M")
                        .to_string()
                })
                .unwrap_or_default();
            devices.push(json!({"id":d.id,"name":d.device_name,"added":added}));
        }
        if let Some(user) = s.db.get_first_user() {
            for entry in s.terminals.list(user.id) {
                sessions.push(
                    json!({"title":entry["title"],"provider":entry["provider"],"cwd":entry["cwd"]}),
                );
            }
        }
    }
    let mut overrides = Vec::new();
    let inherited = |key: &str| {
        settings::INHERITED
            .get()
            .is_some_and(|set| set.contains(key))
    };
    let flags: Vec<_> = settings::FLAGS
        .iter()
        .map(|(k, _)| {
            if inherited(k) {
                overrides.push(*k)
            }
            match *k {
                "JMUX_WORKSPACE_MODE" => {
                    windows::account_mode()
                        || (app.is_none()
                            && env(k).is_empty()
                            && env("JMUX_WORKSPACE_HOME").is_empty())
                }
                "JMUX_READ_ONLY" => std::env::var_os(k).is_some_and(|v| v != "0"),
                _ => env(k) == "1",
            }
        })
        .collect();
    for k in [
        "PUBLIC_ORIGIN",
        "RP_ID",
        "SERVER_PORT",
        "DATABASE_PATH",
        "JMUX_ENV_FILE",
    ] {
        if inherited(k) {
            overrides.push(k)
        }
    }
    static TOOLS: OnceLock<String> = OnceLock::new();
    let tools = TOOLS.get_or_init(|| {
        let cli = |name| {
            if crate::provider_cli::resolve(name).is_some() {
                "可用"
            } else {
                "未找到"
            }
        };
        let desktop = if crate::codex::desktop::package_dir().is_ok() {
            "已安装"
        } else {
            "未安装"
        };
        format!(
            "Codex 桌面包{desktop} · Codex {} · Claude {}",
            cli("codex"),
            cli("claude")
        )
    });
    let [path, server, port, subdomain] = tunnel::KEYS.map(env);
    json!({
        "ready":app.is_some(),"problem":host().status.lock().unwrap().clone(),
        "computer":std::env::var("COMPUTERNAME").unwrap_or_else(|_|"本机".into()),"version":config::RUNNING_VERSION,
        "origin":env("PUBLIC_ORIGIN"),"rp":env("RP_ID"),"port":cfg.port,"bind":cfg.bind_host,
        "paused":app.is_some_and(|s|s.paused()),"devices":devices,"sessions":sessions,"flags":flags,
        "startup":autostart::active(),"desktopAuto":env("JMUX_CODEX_DESKTOP")=="1",
        "tools":tools,"overrides":overrides,"dataDir":config::data_dir(),
        "tunnel":{"enabled":env("JMUX_FRPC_ENABLED")=="1","path":path,"server":server,"port":port,"subdomain":subdomain,"status":tunnel::status()}
    })
}

fn projects_view() -> Value {
    let remote=crate::codex::remote::choices().map(|rows|rows.into_iter().map(|row|json!({"id":row.id,"host":row.host,"path":row.path,"level":row.level,"available":row.available})).collect::<Vec<_>>());
    json!({"roots":projects::local_roots(),"remote":remote,"wholeDrives":!env("JMUX_WORKSPACE_DRIVES").is_empty()})
}
fn service() -> Result<Arc<AppState>, String> {
    state().ok_or_else(|| "请先完成本机配置。".into())
}
fn submit(changes: settings::Updates) -> Result<Value, String> {
    settings::validate_save(&changes)?;
    Ok(Value::Null)
}
fn sync_command(request: Request) -> Result<Value, String> {
    use Request::*;
    let mut changes = settings::Updates::new();
    match request {
        Status => return Ok(status()),
        Projects => return Ok(projects_view()),
        Startup => autostart::toggle().map_err(|e| e.to_string())?,
        Pause { paused } => {
            service()?.set_paused(paused)?;
            if paused {
                tickets::cancel();
            }
        }
        Revoke { id } => {
            if !service()?.revoke_phone(&id) {
                return Err("设备已变化，请重新选择。".into());
            }
        }
        Export => {
            return access::report(service()?.as_ref())
                .map(Value::String)
                .map_err(|_| "无法保存诊断报告。".into())
        }
        ExitList => {
            return Ok(json!(match state() {
                Some(s) => s.terminals.exit_list()?,
                None => Vec::new(),
            }))
        }
        Exit => {}
        Origin { origin, rp, port } => {
            let url = reqwest::Url::parse(&origin).map_err(|_| "手机入口必须为 HTTPS 地址。")?;
            if url.scheme() != "https"
                || url.path() != "/"
                || !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
                || rp.is_empty()
                || port == 0
            {
                return Err("请核对 HTTPS 地址、通行密钥域名与本机端口。".into());
            }
            changes.insert(
                "PUBLIC_ORIGIN".into(),
                Some(url.origin().ascii_serialization()),
            );
            changes.insert("RP_ID".into(), Some(rp));
            changes.insert("SERVER_PORT".into(), Some(port.to_string()));
            if env("JMUX_WORKSPACE_MODE").is_empty() && env("JMUX_WORKSPACE_HOME").is_empty() {
                changes.insert("JMUX_WORKSPACE_MODE".into(), Some("account".into()));
            }
            return submit(changes);
        }
        Permission { index, value } => {
            let _ = service()?;
            let key = if index == 6 {
                "JMUX_CODEX_DESKTOP"
            } else {
                settings::FLAGS.get(index).ok_or("未知权限。")?.0
            };
            let setting = if index == 0 {
                if value {
                    "account"
                } else {
                    "configured"
                }
            } else if value {
                "1"
            } else {
                "0"
            };
            changes.insert(key.into(), Some(setting.into()));
            return submit(changes);
        }
        Remote {
            id,
            level,
            previous,
        } => {
            let mut rows = crate::codex::remote::choices().ok_or("无法读取已保存的远程项目。")?;
            let row = rows
                .iter_mut()
                .find(|r| r.id == id && r.available && r.level == previous)
                .ok_or("远程项目已改变，请重新选择。")?;
            if level > 2 {
                return Err("无效权限。".into());
            }
            row.level = level;
            if !projects::remote_updates(&rows, &mut changes) {
                return Err("远程项目数量超限。".into());
            }
            return submit(changes);
        }
        Roots { roots, .. } => {
            let paths: Vec<_> = roots.iter().map(String::as_str).collect();
            projects::update_roots(&mut changes, &paths);
            return submit(changes);
        }
        Tunnel {
            enabled,
            values,
            token,
        } => {
            tunnel::save_config(enabled, values, token)?;
        }
        _ => return Err("无效管理操作。".into()),
    }
    Ok(Value::Null)
}

async fn browse(params: HashMap<String, String>) -> Result<Value, String> {
    windows::workspaces()
        .ok_or("工作区配置不可用。")?
        .account_page(params)
        .await
        .map_err(|e| e.message)
}

fn dispatch(request: Request, reviewed: Option<Vec<String>>) -> Result<Value, String> {
    use Request::*;
    let restart = matches!(
        request,
        Origin { .. } | Permission { .. } | Remote { .. } | Roots { .. } | Tunnel { .. }
    );
    if !restart && !matches!(request, Exit) {
        return sync_command(request);
    }
    if let Some(service) = state() {
        let expected = reviewed.ok_or("请先核对退出清单。")?;
        service
            .terminals
            .finish_reviewed(&expected, || sync_command(request).map(|_| ()))?;
    } else {
        // 首次设置尚未启动服务，不存在终端。
        if !matches!(request, Origin { .. } | Exit) {
            return Err("本机服务尚未启动。".into());
        }
        sync_command(request)?;
    }
    if restart {
        post(settings::restart_reviewed)
    } else {
        post(finish)
    }
    Ok(Value::Null)
}

pub(super) async fn run(
    window: WebviewWindow,
    request: Request,
    reviewed: Option<Vec<String>>,
) -> Result<Value, String> {
    use Request::*;
    match request {
        WatchExit { channel } => {
            let listener = channel.channel_on(window.as_ref().clone());
            let old = std::mem::replace(
                &mut *EXIT_SIGNAL.lock().unwrap(),
                ExitSignal::Ready(listener.clone()),
            );
            if matches!(old, ExitSignal::Pending) {
                listener.send(()).map_err(|_| "无法显示退出确认。")?;
            }
            return Ok(Value::Null);
        }
        Window { action } => {
            use WindowAction::*;
            match action {
                Drag => window.start_dragging(),
                Minimize => window.minimize(),
                Maximize => window.is_maximized().and_then(|max| {
                    if max {
                        window.unmaximize()
                    } else {
                        window.maximize()
                    }
                }),
                Close => {
                    tickets::cancel();
                    window.destroy()
                }
            }
            .map_err(|_| "无法切换窗口。")?;
            return Ok(Value::Null);
        }
        Check => {
            return if windows_data::check_proxy(&service()?.boot_config).await {
                Ok(json!("入口检查通过。"))
            } else {
                Err("入口检查失败，请核对回环端口、证书和 WebSocket 转发。".into())
            }
        }
        Pair => return tickets::issue(service()?).await,
        Ticket => return Ok(tickets::status(service()?.as_ref())),
        Cancel => {
            tickets::cancel();
            return Ok(Value::Null);
        }
        OpenDesktop => {
            return crate::codex::desktop::launch()
                .await
                .map(|_| json!("已请求打开共享桌面。"))
                .map_err(|_| "无法打开 Codex，请检查官方桌面包。".into())
        }
        Browse { params } => return browse(params).await,
        Roots {
            ref roots,
            ref root_id,
            ref directory_id,
        } => {
            let before = projects::local_roots();
            if roots.len() == before.len() + 1 && roots.starts_with(&before) {
                let path = roots.last().unwrap();
                let drive = path.get(..2).ok_or("无效路径。")?;
                let params = HashMap::from([
                    ("prefix".into(), path.clone()),
                    ("drive".into(), drive.to_string()),
                    ("rootId".into(), root_id.clone().ok_or("请重新选择盘符。")?),
                    (
                        "directoryId".into(),
                        directory_id.clone().ok_or("请重新选择目录。")?,
                    ),
                ]);
                browse(params).await?;
            } else if roots.len() + 1 != before.len()
                || !(0..before.len()).any(|skip| {
                    before
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i != skip)
                        .map(|(_, p)| p)
                        .eq(roots)
                })
            {
                return Err("授权目录已变化，请重新选择。".into());
            }
        }
        _ => {}
    }
    tokio::task::spawn_blocking(move || dispatch(request, reviewed))
        .await
        .map_err(|_| "管理操作失败。")?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_request_is_closed() {
        for bad in [
            json!({"op":"run"}),
            json!({"op":"window","action":"fetch"}),
            json!({"op":"permission","index":1,"value":true,"key":"PATH"}),
        ] {
            assert!(serde_json::from_value::<Request>(bad).is_err())
        }
    }
}
