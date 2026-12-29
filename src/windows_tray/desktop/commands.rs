//! 仅提供本机管理所需的类型化操作，不接受任意命令、配置键或读取文件请求。
use super::*;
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
    PickCliFolder,
    Firewall,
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
    Env {
        #[serde(deserialize_with = "environment_changes")]
        values: settings::Updates,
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

fn environment_changes<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<settings::Updates, D::Error> {
    let fields = HashMap::<String, String>::deserialize(deserializer)?;
    if fields.is_empty()
        || fields
            .keys()
            .any(|key| !settings::EDITABLE.contains(&key.as_str()))
    {
        return Err(serde::de::Error::custom("请检查环境变量名称。"));
    }
    Ok(fields
        .into_iter()
        .map(|(key, value)| {
            let text = value.trim();
            (key, (!text.is_empty()).then(|| text.to_owned()))
        })
        .collect())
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
    let overrides = settings::overrides();
    let flags = settings::FLAGS.map(|(key, _)| settings::flag_enabled(key));
    let mut fields: HashMap<_, _> = settings::EDITABLE
        .iter()
        .map(|&key| (key, env(key)))
        .collect();
    fields.insert("HOST", cfg.bind_host.clone());
    fields.insert("SERVER_PORT", cfg.port.to_string());
    fields.insert(
        "JMUX_ENV_FILE",
        config::env_file_path().display().to_string(),
    );
    fields.insert("JMUX_DATA_DIR", config::data_dir().display().to_string());
    fields.insert(
        "DATABASE_PATH",
        config::database_path().display().to_string(),
    );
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
        "desktopShared":app.as_ref().is_some_and(|s| crate::codex::desktop::connected(&s.codex)),
        "computer":std::env::var("COMPUTERNAME").unwrap_or_else(|_|"本机".into()),"version":config::RUNNING_VERSION,
        "origin":env("PUBLIC_ORIGIN"),"rp":env("RP_ID"),"port":cfg.port,"bind":cfg.bind_host,
        "paused":app.is_some_and(|s|s.paused()),"devices":devices,"sessions":sessions,"flags":flags,
        "startup":autostart::active(),
        "tools":tools,"codexExe":crate::provider_cli::control_exe(),"overrides":overrides,"dataDir":config::data_dir(),
        "env":fields,
        "tunnel":{"enabled":env("JMUX_FRPC_ENABLED")=="1","path":path,"server":server,"port":port,"subdomain":subdomain,"status":tunnel::status()}
    })
}

fn pick_cli_folder(window: &WebviewWindow) -> Result<Value, String> {
    use windows::{
        core::{w, HRESULT},
        Win32::{
            Foundation::{ERROR_CANCELLED, HWND},
            System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER},
            UI::Shell::{
                FileOpenDialog, IFileOpenDialog, FOS_DONTADDTORECENT, FOS_FORCEFILESYSTEM,
                FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
            },
        },
    };
    let owner = window.hwnd().map_err(|_| "无法获取管理窗口。")?;
    // SAFETY: 在 WebView2 的 STA 线程上运行模态对话框，复制路径后释放 Shell 分配的内存。
    let choose = || unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(
            dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT,
        )?;
        dialog.SetTitle(w!("选择 CLI 所在文件夹"))?;
        dialog.Show(Some(HWND(owner.0)))?;
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        Ok::<_, windows::core::Error>(text)
    };
    match choose() {
        Ok(Ok(path)) if !path.contains(';') => Ok(Value::String(path)),
        Ok(_) => Err("请选择不含分号的有效文件夹。".into()),
        Err(e) if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => Ok(Value::Null),
        Err(_) => Err("无法选择文件夹，请手动输入 CLI 搜索路径。".into()),
    }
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
        Firewall => {
            settings::sync_firewall(&service()?.boot_config)?;
            return Ok(json!("网络访问规则已更新。"));
        }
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
            return submit(changes);
        }
        Permission { index, value } => {
            service()?;
            let key = settings::FLAGS.get(index).ok_or("未知权限。")?.0;
            changes.insert(key.into(), Some(if value { "1" } else { "0" }.into()));
            settings::save_flags(&changes)?;
            return Ok(json!("设置已生效。"));
        }
        Tunnel {
            enabled,
            values,
            token,
        } => {
            tunnel::save_config(enabled, values, token)?;
        }
        Env { values } => return submit(values),
        _ => return Err("无效管理操作。".into()),
    }
    Ok(Value::Null)
}

fn dispatch(request: Request, reviewed: Option<Vec<String>>) -> Result<Value, String> {
    use Request::*;
    let restart = matches!(request, Origin { .. } | Env { .. } | Tunnel { .. });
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
        PickCliFolder => {
            let (send, receive) = tokio::sync::oneshot::channel();
            let owner = window.clone();
            window
                .run_on_main_thread(move || {
                    let _ = send.send(pick_cli_folder(&owner));
                })
                .map_err(|_| "无法打开文件夹选择窗口。")?;
            return receive.await.map_err(|_| "文件夹选择已中断。")?;
        }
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
            let app = service()?;
            if app.paused() {
                return Err("请先恢复手机访问。".into());
            }
            windows_data::check_proxy(&app.boot_config, Some(&app.boot_id)).await?;
            return Ok(json!("入口检查通过。"));
        }
        Pair => return tickets::issue(service()?).await,
        Ticket => return Ok(tickets::status(service()?.as_ref())),
        Cancel => {
            tickets::cancel();
            return Ok(Value::Null);
        }
        OpenDesktop => {
            crate::codex::desktop::launch_shared().await?;
            return Ok(json!("桌面已接入本机共享服务。"));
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
            json!({"op":"projects"}),
            json!({"op":"env","values":{"JMUX_WORKSPACE_HOME":"C:\\work"}}),
            json!({"op":"env","values":{"JMUX_CODEX_REMOTE_CONTROL":"*"}}),
            json!({"op":"browse","params":{}}),
            json!({"op":"env","values":{"JMUX_ENV_FILE":"other"}}),
            json!({"op":"env","values":{"HOST":"127.0.0.1","JMUX_DATA_DIR":"other"}}),
            json!({"op":"env","values":{}}),
            json!({"op":"window","action":"fetch"}),
            json!({"op":"permission","index":1,"value":true,"key":"PATH"}),
            json!({"op":"env","values":{"PATH":"C:\\Windows"}}),
        ] {
            assert!(serde_json::from_value::<Request>(bad).is_err())
        }
    }
}
