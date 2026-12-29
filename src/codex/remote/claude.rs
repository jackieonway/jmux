//! 复用桌面保存的 SSH 或 WSL 身份。探测与启动共享查找逻辑，不向 Codex 线程发送命令。
use super::{catalog::Host, denied, transport};
use crate::{errors::AppError, provider_cli::Program};
use base64::{engine::general_purpose::STANDARD, Engine};

fn command(windows: bool, launch: Option<(&str, &[String])>) -> String {
    if windows {
        let mut script = String::new();
        if let Some((cwd, argv)) = launch {
            let data = STANDARD.encode(serde_json::json!({ "cwd":cwd,"argv":argv }).to_string());
            script = format!("$request = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{data}')) | ConvertFrom-Json\n");
        }
        script.push_str(include_str!("claude.ps1"));
        let data = STANDARD.encode(
            script
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        return format!("powershell.exe -NoLogo -NoProfile -EncodedCommand {data}");
    }
    // OpenSSH 通过登录 shell 解释远端命令。只将固定脚本和逐项单引号转义的参数交给 bash。
    let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let mut cmd = format!("bash -lc {} jmux", quote(include_str!("claude.sh")));
    if let Some((cwd, argv)) = launch {
        for arg in std::iter::once(cwd).chain(argv.iter().map(String::as_str)) {
            cmd.push(' ');
            cmd.push_str(&quote(arg));
        }
    }
    cmd
}

fn launcher(
    host: &Host,
    windows: bool,
    launch: Option<(&str, &[String])>,
    pty: bool,
) -> Result<tokio::process::Command, AppError> {
    match host {
        Host::Ssh {
            hostname,
            port,
            identity,
        } => transport::ssh_command(hostname, *port, identity, pty, &command(windows, launch)),
        Host::Wsl { guid, .. } => {
            let mut cmd = transport::wsl_command(guid, include_str!("claude.sh"))?;
            if let Some((cwd, argv)) = launch {
                cmd.arg(cwd).args(argv);
            }
            Ok(cmd)
        }
    }
}

pub(super) async fn installed(host: &Host, windows: bool) -> Result<bool, AppError> {
    let _pin = host.pin()?;
    let mut cmd = launcher(host, windows, None, false)?;
    let status = cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .status()
        .await;
    match status.map(|s| s.code()) {
        Ok(Some(0)) => Ok(true),
        Ok(Some(44)) => Ok(false),
        _ => Err(AppError::new(
            503,
            "CLAUDE_PROBE_FAILED",
            "无法检测远程 Claude。",
        )),
    }
}

pub(super) async fn models(host: &Host, windows: bool) -> Result<serde_json::Value, AppError> {
    let _pin = host.pin()?;
    let args: Vec<_> = crate::tmux::CLAUDE_MODEL_ARGS
        .iter()
        .map(|s| s.to_string())
        .collect();
    // 空目录仅用于非交互探测，由目标主机选择自己的临时目录。
    let cmd = launcher(host, windows, Some(("", &args)), false)?;
    crate::tmux::read_claude_models(cmd, false)
        .await
        .ok_or_else(|| AppError::new(503, "CLAUDE_MODELS_FAILED", "无法读取远程 Claude 模型。"))
}

pub(super) fn supports(catalog: &serde_json::Value, model: &str, effort: &str) -> bool {
    let selected = if model.is_empty() { "default" } else { model };
    catalog["models"].as_array().is_some_and(|list| {
        list.iter().any(|m| {
            m["value"] == selected
                && (effort.is_empty()
                    || match m["efforts"].as_array() {
                        Some(levels) => levels.iter().any(|e| e == effort),
                        None => matches!(effort, "low" | "medium" | "high" | "xhigh" | "max"),
                    })
        })
    })
}

pub(crate) fn terminal(
    host: &Host,
    cwd: &str,
    argv: &[String],
) -> Result<(Program, Vec<String>), AppError> {
    let cmd = launcher(host, !cwd.starts_with('/'), Some((cwd, argv)), true)?;
    let process = cmd.as_std();
    let program = Program {
        exe: process.get_program().into(),
        script: None,
    };
    let args = process
        .get_args()
        .map(|s| s.to_str().map(str::to_owned).ok_or_else(denied))
        .collect::<Result<Vec<_>, _>>()?;
    program
        .command_line(&args)
        .map_err(|_| AppError::bare(400, "启动参数过长，请缩短提示词"))?;
    Ok((program, args))
}
