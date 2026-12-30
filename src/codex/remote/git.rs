//! Run the shared read-only Git commands on the bound host.
use super::{catalog::Host, transport};
use crate::{codex::git, errors::AppError, provider_cli::Program};
use base64::{engine::general_purpose::STANDARD, Engine};
use tokio::process::Command;

const POSIX: &str = r#"for key in $(compgen -e); do
    case "$key" in GIT_*) unset "$key";; esac
done
export GIT_TERMINAL_PROMPT=0 GIT_NO_LAZY_FETCH=1 LC_ALL=C
exec git "$@"
"#;

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn powershell(args: &[String]) -> Result<String, AppError> {
    let program = Program {
        exe: "git.exe".into(),
        script: None,
    };
    let line = program.command_line(args).map_err(|_| super::denied())?;
    let prefix = "\"git.exe\" ".encode_utf16().count();
    let line = String::from_utf16(line.get(prefix..).ok_or_else(super::denied)?)
        .map_err(|_| super::denied())?;
    let arguments = STANDARD.encode(line.trim_end_matches('\0'));
    let script = format!(
        r#"
$ErrorActionPreference = 'Stop'
Get-ChildItem Env: | Where-Object Name -Like 'GIT_*' | ForEach-Object {{ Remove-Item -LiteralPath ('Env:' + $_.Name) }}
$env:GIT_TERMINAL_PROMPT = '0'
$env:GIT_NO_LAZY_FETCH = '1'
$env:LC_ALL = 'C'
$start = New-Object Diagnostics.ProcessStartInfo
$start.FileName = (Get-Command git.exe -CommandType Application | Select-Object -First 1).Source
$start.Arguments = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{arguments}'))
$start.UseShellExecute = $false
$start.RedirectStandardOutput = $true
$process = [Diagnostics.Process]::Start($start)
try {{
    $process.StandardOutput.BaseStream.CopyTo([Console]::OpenStandardOutput())
    $process.WaitForExit()
    exit $process.ExitCode
}} finally {{ $process.Dispose() }}
"#
    );
    let encoded = STANDARD.encode(
        script
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    Ok(format!(
        "powershell.exe -NoLogo -NoProfile -NonInteractive -EncodedCommand {encoded}"
    ))
}

fn command(host: &Host, windows: bool, args: &[String]) -> Result<Command, AppError> {
    match host {
        Host::Wsl { guid, uid } => {
            // The saved distribution identity also binds the default Linux user.
            let script = format!("[ \"$(id -u)\" = '{uid}' ] || exit 125\n{POSIX}");
            let mut cmd = transport::wsl_command(guid, &script)?;
            cmd.args(args);
            Ok(cmd)
        }
        Host::Ssh {
            hostname,
            port,
            identity,
        } => {
            let remote = if windows {
                powershell(args)?
            } else {
                let script = shell_quote(POSIX);
                let args = args
                    .iter()
                    .map(|arg| shell_quote(arg))
                    .collect::<Vec<_>>()
                    .join(" ");
                format!("bash -c {script} jmux {args}")
            };
            transport::ssh_command(hostname, *port, identity, false, &remote)
        }
    }
}

pub(super) async fn inspect(
    target: &super::catalog::Workspace,
    cwd: &str,
    body: &serde_json::Value,
) -> Result<serde_json::Value, AppError> {
    if target.is_unc() {
        return git::inspect(cwd, body, git::local).await;
    }
    let host = target.host.as_ref().ok_or_else(super::denied)?;
    let _identity = host.pin()?;
    git::inspect(cwd, body, |args| command(host, !cwd.starts_with('/'), args)).await
}
