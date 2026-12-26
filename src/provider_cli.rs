//! 同一入口用于版本、目录探测和终端。绝不经 cmd / PowerShell 转发参数。
use crate::config;
use std::{env, io, path::PathBuf, process::Command};

#[derive(Debug)]
pub struct Program {
    pub exe: PathBuf,
    pub script: Option<PathBuf>,
}

pub fn private(key: &std::ffi::OsStr) -> bool {
    let name = key.to_string_lossy().to_ascii_uppercase();
    name.starts_with("JMUX_")
        || matches!(
            name.as_str(),
            "DATABASE_PATH"
                | "JWT_SECRET"
                | "TOKIO_WORKER_THREADS"
                | "RP_ID"
                | "PUBLIC_ORIGIN"
                | "TRUSTED_PROXIES"
                | "TRUSTED_PROXY_HOPS"
                | "CLIENT_IP_HEADER"
                | "SERVER_PORT"
        )
}

impl Program {
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.exe);
        command.args(&self.script);
        for (key, _) in env::vars_os() {
            if private(&key) {
                command.env_remove(key);
            }
        }
        command
    }
}

fn native(dirs: &[PathBuf], cli: &str) -> Option<PathBuf> {
    dirs.iter()
        .filter(|p| p.is_absolute())
        .map(|d| d.join(format!("{cli}{}", env::consts::EXE_SUFFIX)))
        .find(|p| config::executable(p))
}

#[cfg(windows)]
fn npm(dir: &std::path::Path, cli: &str, node: Option<&std::path::Path>) -> Option<Program> {
    let (name, entry) = match cli {
        "codex" => ("@openai/codex", "bin/codex.js"),
        "claude" => ("@anthropic-ai/claude-code", "cli.js"),
        _ => return None,
    };
    let package = dir.join("node_modules").join(name);
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(package.join("package.json")).ok()?).ok()?;
    let bin = manifest["bin"][cli].as_str()?;
    if manifest["name"] == name
        && cli == "claude"
        && bin.strip_prefix("./").unwrap_or(bin) == "bin/claude.exe"
    {
        let exe = package.join("bin/claude.exe");
        return config::executable(&exe).then_some(Program { exe, script: None });
    }
    let script = package.join(entry);
    if manifest["name"] != name
        || bin.strip_prefix("./").unwrap_or(bin) != entry
        || !script.is_file()
    {
        return None;
    }
    Some(Program {
        exe: node?.into(),
        script: Some(script),
    })
}

fn search(cli: &str, groups: &[Vec<PathBuf>]) -> Option<Program> {
    if !matches!(cli, "codex" | "claude") {
        return None;
    }
    for dirs in groups {
        if let Some(exe) = native(dirs, cli) {
            return Some(Program { exe, script: None });
        }
        #[cfg(windows)]
        {
            let node = groups.iter().find_map(|dirs| native(dirs, "node"));
            if let Some(p) = dirs
                .iter()
                .filter(|d| d.is_absolute())
                .find_map(|d| npm(d, cli, node.as_deref()))
            {
                return Some(p);
            }
        }
    }
    None
}

pub fn resolve(cli: &str) -> Option<Program> {
    let paths = |key: &str| {
        env::split_paths(&env::var_os(key).unwrap_or_default())
            .filter(|p| p.is_absolute())
            .collect::<Vec<_>>()
    };
    let home = config::home_dir();
    let mut known = Vec::new();
    #[cfg(windows)]
    {
        if cli == "codex" {
            if let Some(dir) = env::var_os("LOCALAPPDATA") {
                known.push(PathBuf::from(&dir).join("Programs/OpenAI/Codex/bin"));
                known.push(PathBuf::from(dir).join("OpenAI/Codex/bin"))
            }
        }
        if let Some(dir) = env::var_os("APPDATA") {
            known.push(PathBuf::from(dir).join("npm"))
        }
        known.push(home.join(".local/bin"));
    }
    #[cfg(not(windows))]
    if cli == "codex" {
        let codex_home = env::var_os("CODEX_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".codex"));
        known.extend([
            home.join(".local/bin"),
            codex_home.join("packages/standalone/current/bin"),
        ]);
    }
    let found = search(cli, &[paths("JMUX_CLI_PATH"), paths("PATH"), known]);
    #[cfg(windows)]
    if cli == "codex" && found.is_none() {
        // 仅在未安装独立 CLI 时使用当前用户注册的官方桌面包。保留原有显式路径优先级。
        let exe = crate::codex::desktop::package_dir()
            .ok()?
            .join("resources/codex.exe");
        return exe.is_file().then_some(Program { exe, script: None });
    }
    found
}

#[cfg(windows)]
pub async fn version(cli: &str) -> Option<(&'static str, String)> {
    use std::process::Stdio;
    let p = resolve(cli)?;
    let source = if p.script.is_some() { "npm" } else { "exe" };
    let mut cmd = tokio::process::Command::from(p.command());
    cmd.arg("--version")
        .current_dir(env::temp_dir())
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    let out = tokio::time::timeout(std::time::Duration::from_secs(8), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    // 诊断不回显 CLI 的任意报错或路径。
    let v = String::from_utf8(out.stdout)
        .ok()?
        .split_whitespace()
        .find(|s| {
            let core = s.split(['-', '+']).next().unwrap_or_default();
            s.len() <= 48
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b".-+".contains(&c))
                && core.split('.').count() == 3
                && core
                    .split('.')
                    .all(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
        })?
        .to_owned();
    Some((source, v))
}

pub fn arguments(
    cli: &str,
    id: uuid::Uuid,
    permission: &str,
    model: &str,
    effort: &str,
    prompt: &str,
) -> io::Result<Vec<String>> {
    let codex = cli == "codex";
    if (!codex && cli != "claude")
        || (!model.is_empty() && !crate::tmux::is_claude_model_value(model))
        || !matches!(
            effort,
            "" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "ultra"
        )
        || (codex && effort == "max")
        || (!codex && effort == "minimal")
        || prompt.contains('\0')
        || prompt.chars().count() > 16000
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut args = Vec::<String>::new();
    if !codex {
        args.extend(["--session-id".into(), id.to_string()]);
    }
    match permission {
        "restricted" if codex => args.extend(["--sandbox".into(), "read-only".into()]),
        "restricted" => args.extend(["--permission-mode".into(), "plan".into()]),
        "full" => args.push(
            if codex {
                "--dangerously-bypass-approvals-and-sandbox"
            } else {
                "--dangerously-skip-permissions"
            }
            .into(),
        ),
        "default" => {}
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    }
    if !model.is_empty() {
        args.extend(["--model".into(), model.into()]);
    }
    if !effort.is_empty() {
        if codex {
            args.extend([
                "--config".into(),
                format!("model_reasoning_effort=\"{effort}\""),
            ]);
        } else {
            args.extend(["--effort".into(), effort.into()]);
        }
    }
    if !prompt.is_empty() {
        args.extend(["--".into(), prompt.into()]);
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;
    #[test]
    fn startup_options() {
        let id = Uuid::new_v4();
        for cli in ["claude", "codex"] {
            let codex = cli == "codex";
            let args = |p, e, s| arguments(cli, id, p, "", e, s);
            let defaults = args("default", "", "").unwrap();
            assert_eq!(defaults.len(), if codex { 0 } else { 2 });
            assert!(args("restricted", "", "").unwrap().ends_with(&if codex {
                ["--sandbox".into(), "read-only".into()]
            } else {
                ["--permission-mode".into(), "plan".into()]
            }));
            assert_eq!(
                args("full", "", "").unwrap().last().unwrap(),
                if codex {
                    "--dangerously-bypass-approvals-and-sandbox"
                } else {
                    "--dangerously-skip-permissions"
                }
            );
            assert!(args("bad", "", "").is_err());
            assert!(args("default", if codex { "max" } else { "minimal" }, "").is_err());
            assert!(args("default", "", "a\0b").is_err());
            assert!(args("default", "", &"中".repeat(16001)).is_err());
        }
        assert!(private("jmux_secret".as_ref()) && private("Jwt_Secret".as_ref()));
        assert!(!private("CODEX_HOME".as_ref()));
    }
    #[test]
    fn missing_and_priority() {
        let root = env::temp_dir().join(Uuid::new_v4().to_string());
        let dirs = [vec![root.join("一")], vec![root.join("二")]];
        for name in ["codex", "claude"] {
            assert!(search(name, &dirs).is_none());
        }
        for dir in dirs.iter().rev().flatten() {
            std::fs::create_dir_all(dir).unwrap();
            let exe = dir.join(format!("codex{}", env::consts::EXE_SUFFIX));
            std::fs::write(&exe, b"test").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
            }
            assert_eq!(search("codex", &dirs).unwrap().exe, exe);
            assert!(search("claude", &dirs).is_none());
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(windows)]
impl Program {
    // CreateProcessW 使用一个可变 UTF-16 缓冲区。按 Windows CRT 规则逐项引用。
    pub fn command_line(&self, args: &[String]) -> io::Result<Vec<u16>> {
        use std::os::windows::ffi::OsStrExt;
        let mut line = Vec::new();
        let parts = std::iter::once(self.exe.as_os_str())
            .chain(self.script.iter().map(|p| p.as_os_str()))
            .chain(args.iter().map(|s| s.as_ref()));
        for part in parts {
            if !line.is_empty() {
                line.push(32);
            }
            line.push(34);
            let mut slashes = 0;
            for c in part.encode_wide() {
                if c == 0 {
                    return Err(io::ErrorKind::InvalidInput.into());
                }
                if c == 92 {
                    slashes += 1;
                    continue;
                }
                line.extend(std::iter::repeat_n(
                    92,
                    if c == 34 { 2 * slashes + 1 } else { slashes },
                ));
                line.push(c);
                slashes = 0;
            }
            line.extend(std::iter::repeat_n(92, 2 * slashes));
            line.push(34);
        }
        line.push(0);
        if line.len() > 32767 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Windows 命令行过长，请缩短提示词",
            ));
        }
        Ok(line)
    }
}

#[cfg(all(windows, test))]
#[test]
fn npm_argv() {
    let root = env::temp_dir().join(format!("中文 路径 {}", uuid::Uuid::new_v4()));
    let path = env::split_paths(&env::var_os("PATH").unwrap()).collect::<Vec<_>>();
    let node = native(&path, "node").expect("需要 Node.js");
    for (cli, name, entry) in [
        ("codex", "@openai/codex", "bin/codex.js"),
        ("claude", "@anthropic-ai/claude-code", "cli.js"),
    ] {
        let pkg = root.join("node_modules").join(name);
        let script = pkg.join(entry);
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        let manifest = pkg.join("package.json");
        std::fs::write(
            &manifest,
            serde_json::json!({"name":name,"bin":{(cli):"other.js"}}).to_string(),
        )
        .unwrap();
        std::fs::write(&script,r#"console.log(JSON.stringify({args:process.argv.slice(2),cwd:process.cwd(),leaked:Object.keys(process.env).some(k=>/^(JMUX_|JWT_SECRET$|DATABASE_PATH$)/i.test(k))}))"#).unwrap();
        assert!(npm(&root, cli, Some(&node)).is_none());
        std::fs::write(
            &manifest,
            serde_json::json!({"name":name,"bin":{(cli):entry}}).to_string(),
        )
        .unwrap();
        let p = search(cli, &[vec![root.clone()], path.clone()]).unwrap();
        assert_eq!(p.script.as_ref(), Some(&script));
        let prompt = "中文😄 \"引号\" &|<>%!^\\\n".repeat(500);
        let args = arguments(
            cli,
            uuid::Uuid::new_v4(),
            "restricted",
            "model",
            "high",
            &prompt,
        )
        .unwrap();
        p.command_line(&args).unwrap();
        assert!(p.command_line(&["\"".repeat(16384)]).is_err());
        let out = p.command().current_dir(&root).args(&args).output().unwrap();
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["args"], serde_json::json!(args));
        assert_eq!(v["cwd"], serde_json::json!(root));
        assert_eq!(v["leaked"], false);
        let fake = root.join(format!("{cli}.exe"));
        std::fs::write(&fake, b"dummy").unwrap();
        assert_eq!(
            search(cli, &[vec![root.clone()], path.clone()])
                .unwrap()
                .exe,
            fake
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(all(windows, test))]
#[test]
fn claude_native_npm_entry() {
    let root = env::temp_dir().join(format!("jmux-npm-{}", uuid::Uuid::new_v4()));
    let package = root.join("node_modules/@anthropic-ai/claude-code");
    let exe = package.join("bin/claude.exe");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, []).unwrap();
    for (name, bin, ok) in [
        ("@anthropic-ai/claude-code", "bin/claude.exe", true),
        ("@anthropic-ai/claude-code", "./bin/claude.exe", true),
        ("@anthropic-ai/claude-code", "bin/../bin/claude.exe", false),
        ("other", "bin/claude.exe", false),
    ] {
        std::fs::write(
            package.join("package.json"),
            serde_json::json!({"name":name,"bin":{"claude":bin}}).to_string(),
        )
        .unwrap();
        let result = search("claude", &[vec![root.clone()]]);
        assert_eq!(result.is_some(), ok);
        if let Some(p) = result {
            assert_eq!(p.exe, exe);
            assert!(p.script.is_none());
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}
