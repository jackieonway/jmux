// SPDX-License-Identifier: MIT
//! Command-line entry points. Mirrors the original command surface:
//! `start`, `setup`, `doctor`, `pair`, `diagnostics`, `devices`, `service`,
//! `status`/`info`, `update`, `uninstall`, `help` and `version`.

use std::collections::HashMap;
use std::process::Command;

use crate::config;
use crate::db::Db;
use crate::util::{iso_from_ms, now_ms};

/// The parsed CLI command line.
#[derive(Debug, Default)]
pub struct ParsedArgs {
    pub command: String,
    pub subcommand: Option<String>,
    pub target: Option<String>,
    pub options: HashMap<String, String>,
}

const VALUE_OPTIONS: &[&str] = &[
    #[cfg(windows)]
    "workspace",
    #[cfg(windows)]
    "workspace-roots",
    #[cfg(windows)]
    "terminal-write",
    "origin",
    "rp-id",
    "port",
    "server-port",
    "host",
    "database-path",
    "trusted-proxies",
    "client-ip-header",
    "proxy-hops",
    "since",
    "to",
];
const FLAG_OPTIONS: &[&str] = &[
    #[cfg(windows)]
    "check-proxy",
    "yes",
    "service",
    "no-service",
    "purge",
    "check",
    "force",
    "follow",
];

/// Parses CLI arguments into a command, optional subcommand/target and options.
pub fn parse_args(args: &[String]) -> ParsedArgs {
    let mut result = ParsedArgs::default();
    let mut positional = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let arg = match args[index].as_str() {
            "-h" | "--help" => {
                return ParsedArgs {
                    command: "help".into(),
                    ..Default::default()
                }
            }
            "-v" | "--version" => {
                return ParsedArgs {
                    command: "version".into(),
                    ..Default::default()
                }
            }
            "-p" => "--port",
            "-y" => "--yes",
            "-f" => "--follow",
            arg => arg,
        };
        if let Some(rest) = arg.strip_prefix("--") {
            let (name, inline) = match rest.split_once('=') {
                Some((name, value)) => (name, Some(value.to_string())),
                None => (rest, None),
            };
            if VALUE_OPTIONS.contains(&name) {
                let value = inline.unwrap_or_else(|| {
                    index += 1;
                    args.get(index).cloned().unwrap_or_default()
                });
                result.options.insert(name.to_string(), value);
            } else if FLAG_OPTIONS.contains(&name) {
                result.options.insert(name.to_string(), "true".to_string());
            }
        } else {
            positional.push(arg.to_string());
        }
        index += 1;
    }
    if !positional.is_empty() {
        result.command = positional.remove(0);
    }
    if !positional.is_empty() {
        result.subcommand = Some(positional.remove(0));
    }
    if !positional.is_empty() {
        result.target = Some(positional.remove(0));
    }
    result
}

fn env_value(options: &HashMap<String, String>, key: &str) -> Option<String> {
    options
        .get(key)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn open_db() -> Result<Db, String> {
    config::load_env_file();
    #[cfg(windows)]
    crate::windows_data::prepare(false).map_err(|e| e.to_string())?;
    let path = config::database_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    Db::open(&path)
}

fn show_help() {
    println!("JMux {}", config::RUNNING_VERSION);
    println!();
    println!("Usage: jmux <command> [options]");
    println!();
    println!("Commands:");
    println!(
        "  start                      Start the JMux server (default when no command is given)"
    );
    #[cfg(windows)]
    println!("  tray [--autostart]         打开托盘管理窗口或登录后静默启动");
    #[cfg(windows)]
    println!("  setup --no-service --origin https://域名 --rp-id 域名 --workspace 本地目录 [--workspace-roots JSON数组] [--terminal-write 1]\n  doctor --check-proxy       探测已启动的服务及 HTTPS 代理");
    #[cfg(not(windows))]
    println!("  setup [--origin URL]       Configure origin, port and the systemd user service");
    #[cfg(windows)]
    println!(
        "  codex-remote list          列出可单独授权的桌面远程工作区及标识\n  codex-desktop              打开 Windows 桌面版，优先连接已就绪的本机 Codex 共享服务\n  codex-desktop serve        使用桌面包内置 Codex 在前台提供本地共享端点"
    );
    #[cfg(windows)]
    println!("  mirror start codex|claude  新建本机终端并明确接入只读镜像\n  mirror list                查看接入标识\n  mirror remove <UUID>       撤销只读镜像并保留本机终端");
    println!("  doctor                     Check the local installation");
    println!("  pair                       Create a Passkey pairing code");
    println!("  devices list|revoke <id>   Manage paired devices");
    println!("  diagnostics                summary | list | inspect <id> | clear --yes");
    println!(
        "  service <action>           install | uninstall | start | stop | restart | status | logs"
    );
    println!("  status | info              Show installation status");
    println!("  update [--check]           Show installed version (manual updates only)");
    println!("  uninstall [--purge]        Remove the installed service");
    println!("  help | version             Show help or print the version");
    println!();
    println!("Setup options:");
    println!("  --origin <https-url>       Public HTTPS origin");
    println!("  --port <port>              Local listen port (default 3001)");
    println!("  --host <ip>                Bind address (default 127.0.0.1)");
    println!("  --trusted-proxies <list>   Proxy IPs/CIDRs for non-loopback deployments");
    println!("  --client-ip-header <h>     none | x-real-ip | x-forwarded-for | cf-connecting-ip");
    println!("  --proxy-hops <n>           Proxies appending X-Forwarded-For (default 1)");
    println!("  --service | --no-service   Install or skip the systemd user service");
    println!();
    println!(
        "Configuration lives in {} (override with JMUX_ENV_FILE).",
        config::env_file_path().display()
    );
}

fn run_setup(options: &HashMap<String, String>) -> i32 {
    let mut updates: HashMap<String, Option<String>> = HashMap::new();
    if let Some(origin) = env_value(options, "origin") {
        updates.insert("PUBLIC_ORIGIN".into(), Some(origin));
    }
    if let Some(rp_id) = env_value(options, "rp-id") {
        updates.insert("RP_ID".into(), Some(rp_id));
    }
    if let Some(port) = env_value(options, "port").or_else(|| env_value(options, "server-port")) {
        updates.insert("SERVER_PORT".into(), Some(port));
    }
    if let Some(host) = env_value(options, "host") {
        updates.insert("HOST".into(), Some(host));
    }
    if let Some(proxies) = env_value(options, "trusted-proxies") {
        updates.insert("TRUSTED_PROXIES".into(), Some(proxies));
    }
    if let Some(header) = env_value(options, "client-ip-header") {
        updates.insert("CLIENT_IP_HEADER".into(), Some(header));
    }
    if let Some(hops) = env_value(options, "proxy-hops") {
        updates.insert("TRUSTED_PROXY_HOPS".into(), Some(hops));
    }
    #[cfg(windows)]
    {
        if let Some(dir) = env_value(options, "workspace") {
            updates.insert("JMUX_WORKSPACE_HOME".into(), Some(dir));
        }
        if let Some(roots) = options.get("workspace-roots") {
            updates.insert("JMUX_WORKSPACE_ROOTS".into(), Some(roots.clone()));
        }
        if let Some(flag) = env_value(options, "terminal-write") {
            if !matches!(flag.as_str(), "0" | "1") {
                eprintln!("--terminal-write 仅接受 0 或 1");
                return 1;
            }
            updates.insert("JMUX_TERMINAL_WRITE".into(), Some(flag));
        }
    }
    let mut candidate = config::env_map();
    for (key, value) in &updates {
        if let Some(v) = value {
            candidate.insert(key.clone(), v.clone());
        }
    }
    let validation = config::read_deployment_config(&candidate);
    if !validation.errors.is_empty() {
        config::print_config_problems(&validation.errors);
        return 1;
    }
    #[cfg(windows)]
    {
        if crate::workspace::windows::Roots::parse(
            candidate.get("JMUX_WORKSPACE_HOME").map(String::as_str),
            candidate.get("JMUX_WORKSPACE_ROOTS").map(String::as_str),
        )
        .is_none()
        {
            eprintln!("请用 --workspace 指定本地工作区，--workspace-roots 使用不重复的本地目录 JSON 数组。");
            return 1;
        }
        if let Err(e) = crate::windows_data::prepare(true) {
            eprintln!("无法初始化私有数据目录，{e}");
            return 1;
        }
    }
    if let Err(error) = std::fs::create_dir_all(config::data_dir()) {
        eprintln!("Cannot create data directory: {error}");
        return 1;
    }
    let env_path = config::env_file_path();
    if let Err(error) = config::write_env_file(&env_path, &updates) {
        eprintln!("Cannot write {}: {error}", env_path.display());
        return 1;
    }
    match open_db() {
        Ok(_) => println!("Setup complete. Configuration: {}", env_path.display()),
        Err(error) => {
            eprintln!("Setup wrote configuration but could not open the database: {error}");
            return 1;
        }
    }
    if options.contains_key("service") && !options.contains_key("no-service") {
        return run_service(&ParsedArgs {
            subcommand: Some("install".into()),
            ..Default::default()
        });
    }
    #[cfg(windows)]
    println!(
        "请运行 jmux start，再在另一窗口执行 jmux doctor --check-proxy，确认后执行 jmux pair。"
    );
    0
}

async fn run_doctor(_options: &HashMap<String, String>) -> i32 {
    #[cfg(windows)]
    if let Err(e) = crate::windows_data::prepare(false) {
        eprintln!("数据目录或 ACL 检查失败，{e}。首次使用请运行 jmux setup --no-service。");
        return 1;
    }
    let mut problems = 0;
    let data = config::data_dir();
    if data.is_dir() {
        println!("ok    data directory: {}", data.display());
    } else {
        println!("warn  data directory is missing: {}", data.display());
        problems += 1;
    }
    let path = config::database_path();
    println!(
        "ok    local JMux {} protocol {} assets {}",
        config::RUNNING_VERSION,
        config::PROTOCOL_VERSION,
        crate::asset_revision()
    );
    let check = || -> rusqlite::Result<bool> {
        let db = rusqlite::Connection::open_with_flags(
            &path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        let integrity: String = db.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        db.prepare("SELECT key,value FROM app_config LIMIT 0")?;
        db.prepare("SELECT id,public_key,counter,device_name,transports,created_at,last_used_at FROM passkey_credentials LIMIT 0")?;
        Ok(integrity == "ok")
    };
    if matches!(check(), Ok(true)) {
        println!("ok    database: read-only quick_check and authentication columns");
    } else {
        println!("error database: missing, incompatible or unreadable");
        problems += 1;
    }
    #[cfg(not(windows))]
    for item in [
        "service manager",
        "public HTTPS",
        "proxy headers",
        "WebSocket Upgrade",
        "CLI sessions",
    ] {
        println!("skip  {item}: not probed");
    }
    #[cfg(target_os = "linux")]
    {
        let tmux_available = std::process::Command::new("tmux")
            .arg("-V")
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false);
        if tmux_available {
            println!("ok    tmux: available");
        } else {
            println!("warn  tmux: not found (session discovery disabled)");
        }
    }
    #[cfg(windows)]
    for cli in ["codex", "claude"] {
        match crate::provider_cli::version(cli).await {
            Some((source, version)) => println!("ok    {cli} ({source}) {version}"),
            None => {
                println!("warn  {cli} 未找到或版本探测失败");
                problems += 1;
            }
        }
    }
    let config_result = config::read_deployment_config_env();
    #[cfg(windows)]
    {
        let cfg = &config_result.config;
        if let Some(roots) = crate::workspace::windows::workspaces() {
            println!("ok    工作区与数据目录权限，工作区数量 {}", roots.len());
        } else if [
            "JMUX_WORKSPACE_HOME",
            "JMUX_WORKSPACE_ROOTS",
            "JMUX_WORKSPACE_DRIVES",
        ]
        .iter()
        .all(|key| std::env::var_os(key).is_none())
        {
            println!("skip  未设置 CLI 工作区，桌面版自动发现项目，不影响配对");
        } else {
            eprintln!("error 工作区不可访问或配置无效，请检查 JMUX_WORKSPACE_HOME 和 JMUX_WORKSPACE_ROOTS");
            problems += 1
        }
        println!(
            "终端写入开关 {}",
            crate::capabilities::Capability::Terminal.enabled()
        );
        if _options.contains_key("check-proxy") && config_result.errors.is_empty() {
            match crate::windows_data::check_proxy(cfg, None).await {
                Ok(()) => println!("ok    HTTPS 指向本机服务，两个 Upgrade 请求均被要求登录。已登录 WSS 仍需配对后验证。"),
                Err(reason) => {
                    eprintln!("error {reason}");
                    problems += 1;
                }
            }
        } else {
            println!("skip  HTTPS、WebSocket 与设备配对未探测");
            match std::net::TcpListener::bind((cfg.bind_host.as_str(), cfg.port)) {
                Ok(_) => println!("ok    本地端口可绑定"),
                Err(_) => {
                    eprintln!("warn  本地端口已占用或不能绑定，若已启动请使用 --check-proxy");
                    problems += 1
                }
            }
        }
    }
    if config_result.errors.is_empty() {
        println!("ok    local deployment configuration");
    }
    problems += config_result.errors.len();
    for error in &config_result.errors {
        println!("warn  {error}");
    }
    if problems == 0 {
        0
    } else {
        1
    }
}

async fn run_pair() -> i32 {
    let config = match config::require_production_config() {
        Ok(config) => config,
        Err(errors) => {
            config::print_config_problems(&errors);
            return 1;
        }
    };
    #[cfg(windows)]
    if let Err(reason) = crate::windows_data::check_proxy(&config, None).await {
        eprintln!("error {reason}");
        return 1;
    }
    let Some(origin) = config.public_origin else {
        return 1;
    };
    match open_db() {
        Ok(db) => {
            // Pairing codes live 5 minutes, single-use (original DEFAULT_PAIRING_TTL_MS).
            let (code, _hash, expires_at) = db.create_pairing_token(5 * 60 * 1000);
            // Fragments stay in the browser, outside reverse-proxy request logs.
            let url = format!("{origin}/#/pair?code={code}");
            if let Ok(qr) = qrcode::QrCode::new(url.as_bytes()) {
                println!(
                    "{}",
                    qr.render::<qrcode::render::unicode::Dense1x2>().build()
                );
            }
            println!("Valid for 300 seconds. Use only on a trusted device.");
            println!("Pairing code: {code}");
            println!("Pairing URL:  {url}");
            println!("Expires:      {}", iso_from_ms(expires_at));
            0
        }
        Err(error) => {
            eprintln!("Cannot create pairing code: {error}");
            1
        }
    }
}

fn run_devices(parsed: &ParsedArgs) -> i32 {
    let db = match open_db() {
        Ok(db) => db,
        Err(error) => {
            eprintln!("Cannot open database: {error}");
            return 1;
        }
    };
    match parsed.subcommand.as_deref().unwrap_or("list") {
        "list" => {
            let credentials = db.list_credentials();
            if credentials.is_empty() {
                println!("No paired devices.");
            } else {
                for credential in credentials {
                    println!(
                        "{}\t{}\tcreated {}\tlast used {}",
                        credential.id,
                        credential.device_name,
                        iso_from_ms(credential.created_at),
                        iso_from_ms(credential.last_used_at)
                    );
                }
            }
            0
        }
        "revoke" => {
            let Some(id) = parsed.target.as_deref() else {
                eprintln!("Usage: jmux devices revoke <credential-id>");
                return 1;
            };
            match db.revoke_credential(id) {
                Err(message) => {
                    eprintln!("{message}");
                    1
                }
                Ok(Some(_)) => {
                    println!("Revoked device {id}.");
                    0
                }
                Ok(None) => {
                    eprintln!("Device {id} was not found.");
                    1
                }
            }
        }
        other => {
            eprintln!("Unknown devices action: {other}");
            1
        }
    }
}

// Keep only the first executable directory per tool, not the whole login shell PATH.
fn cli_dirs(path: &std::ffi::OsStr) -> String {
    let mut tools = vec!["claude", "codex", "node", "tmux"];
    let mut dirs = Vec::new();
    for dir in std::env::split_paths(path) {
        let Some(name) = dir.to_str() else { continue };
        if !dir.is_absolute()
            || name
                .chars()
                .any(|c| c.is_control() || matches!(c, '"' | '\\' | '%'))
        {
            continue;
        }
        let before = tools.len();
        tools.retain(|tool| !crate::config::executable(&dir.join(tool)));
        if before != tools.len() {
            dirs.push(name.to_owned());
        }
        if tools.is_empty() {
            break;
        }
    }
    dirs.join(":")
}

#[cfg(unix)]
#[test]
fn install_only_records_executable_tool_dirs() {
    use std::os::unix::fs::PermissionsExt;
    let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let bin = base.join("tools with spaces");
    std::fs::create_dir_all(&bin).unwrap();
    for file in [base.join("claude"), bin.join("claude")] {
        std::fs::write(file, "test").unwrap();
    }
    std::fs::set_permissions(bin.join("claude"), std::fs::Permissions::from_mode(0o700)).unwrap();
    let path = std::env::join_paths([std::path::Path::new("."), &base, &bin, &bin]).unwrap();
    assert_eq!(cli_dirs(&path), bin.to_str().unwrap());
    std::fs::remove_dir_all(base).unwrap();
}

fn unit_contents(exec_path: &str) -> String {
    let dirs = cli_dirs(&std::env::var_os("PATH").unwrap_or_default());
    format!(
        "[Unit]\nDescription=JMux server\nAfter=network.target\n\n\
[Service]\nType=simple\nEnvironment=\"JMUX_DISCOVERED_CLI_PATH={dirs}\"\nExecStart={exec_path} start\nRestart=on-failure\nRestartSec=3\n\n\
[Install]\nWantedBy=default.target\n"
    )
}

fn systemctl(args: &[&str]) -> i32 {
    command_status(Command::new("systemctl").arg("--user").args(args))
}

fn command_status(cmd: &mut Command) -> i32 {
    match cmd.status() {
        Ok(exit) => exit.code().unwrap_or(1),
        Err(e) => {
            eprintln!("Service command failed: {e}");
            1
        }
    }
}

fn run_service(parsed: &ParsedArgs) -> i32 {
    let action = parsed.subcommand.as_deref().unwrap_or("status");
    let unit = config::service_unit_path();
    match action {
        "install" => {
            let exec = std::env::current_exe()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| "jmux".into());
            if let Some(parent) = unit.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match std::fs::write(&unit, unit_contents(&exec)) {
                Ok(_) => println!("Wrote {}", unit.display()),
                Err(error) => {
                    eprintln!("Cannot write {}: {error}", unit.display());
                    return 1;
                }
            }
            if systemctl(&["daemon-reload"]) != 0 {
                return 1;
            }
            systemctl(&["enable", "--now", config::SYSTEMD_SERVICE_NAME])
        }
        "uninstall" => {
            if !unit.exists() {
                return 0;
            }
            if systemctl(&["disable", "--now", config::SYSTEMD_SERVICE_NAME]) != 0 {
                return 1;
            }
            if let Err(e) = std::fs::remove_file(unit) {
                eprintln!("Cannot remove unit: {e}");
                return 1;
            }
            systemctl(&["daemon-reload"])
        }
        "status" | "logs" | "start" | "stop" | "restart" => {
            if !unit.is_file() {
                eprintln!("Service is not installed.");
                return 1;
            }
            if action == "logs" {
                let mut cmd = Command::new("journalctl");
                cmd.args(["--user", "-u", config::SYSTEMD_SERVICE_NAME, "--no-pager"]);
                if parsed.options.contains_key("follow") {
                    cmd.arg("--follow");
                }
                return command_status(&mut cmd);
            }
            systemctl(&[action, "--no-pager", config::SYSTEMD_SERVICE_NAME])
        }
        other => {
            eprintln!("Unknown service action: {other}");
            1
        }
    }
}

fn run_status() -> i32 {
    let result = config::read_deployment_config_env();
    let cfg = result.config;
    println!(
        "PUBLIC_ORIGIN: {}",
        cfg.public_origin.as_deref().unwrap_or("not configured")
    );
    println!("RP_ID: {}", std::env::var("RP_ID").unwrap_or_default());
    println!("listen: {}:{}", cfg.bind_host, cfg.port);
    println!(
        "trusted proxies: {:?}, client IP: {:?}",
        cfg.trusted_proxies, cfg.client_ip_header
    );
    println!("valid configuration: {}", result.errors.is_empty());
    println!("JMux {}", config::RUNNING_VERSION);
    println!("data dir:     {}", config::data_dir().display());
    println!("database:     {}", config::database_path().display());
    println!("env file:     {}", config::env_file_path().display());
    match open_db() {
        Ok(db) => println!("devices:      {}", db.list_credentials().len()),
        Err(error) => println!("database:     unavailable ({error})"),
    }
    #[cfg(target_os = "linux")]
    {
        let unit = config::service_unit_path();
        if unit.exists() {
            println!("service:      installed ({})", unit.display());
        } else {
            println!("service:      not installed");
        }
    }
    0
}

fn run_uninstall(options: &HashMap<String, String>) -> i32 {
    let purge = options.contains_key("purge");
    if purge && !options.contains_key("yes") {
        eprintln!("Use --purge --yes to confirm deletion of local data.");
        return 1;
    }
    if run_service(&ParsedArgs {
        subcommand: Some("uninstall".into()),
        ..Default::default()
    }) != 0
    {
        return 1;
    }
    let dir = config::data_dir();
    if purge && dir.exists() {
        if !dir.is_absolute() || dir.is_symlink() || !dir.is_dir() {
            eprintln!("Unsafe data path");
            return 1;
        }
        if let Err(err) = std::fs::remove_dir_all(dir) {
            eprintln!("Cannot purge data: {err}");
            return 1;
        }
    }
    0
}

fn diagnostics(parsed: &ParsedArgs) -> Result<(), String> {
    let action = parsed.subcommand.as_deref().unwrap_or("summary");
    let since = env_value(&parsed.options, "since").unwrap_or_else(|| {
        if action == "list" {
            "30m".into()
        } else {
            "24h".into()
        }
    });
    let minutes = since
        .get(..since.len().saturating_sub(1))
        .and_then(|v| v.parse::<i64>().ok())
        .and_then(|n| {
            n.checked_mul(match since.chars().last() {
                Some('m') => 1,
                Some('h') => 60,
                Some('d') => 1440,
                _ => 0,
            })
        })
        .filter(|n| (1..=10080).contains(n))
        .ok_or("Expected --since 1m to 7d")?;
    let cutoff = now_ms() - minutes * 60_000;
    let db = open_db()?;
    if action == "clear" && (!parsed.options.contains_key("yes") || parsed.target.is_some()) {
        return Err("Use jmux diagnostics clear --yes".into());
    }
    let id = parsed
        .target
        .as_deref()
        .and_then(|t| t.parse::<i64>().ok())
        .filter(|n| *n > 0);
    let rows = db.diagnostic_report(action, cutoff, id)?;
    if rows.is_empty() && action == "inspect" {
        return Err("Event not found".into());
    }
    for row in rows {
        println!("{row}");
    }
    Ok(())
}

fn run_update(options: &HashMap<String, String>) -> i32 {
    println!(
        "JMux {} installed; no approved release source. No network check or automatic update.",
        config::RUNNING_VERSION
    );
    if options.contains_key("check") {
        0
    } else {
        1
    }
}

/// Dispatches a CLI command. Returns the process exit code.
pub async fn run(args: &[String]) -> i32 {
    let parsed = parse_args(args);
    if !cfg!(target_os = "linux")
        && (matches!(parsed.command.as_str(), "service" | "uninstall")
            || (parsed.command == "setup" && parsed.options.contains_key("service")))
    {
        eprintln!("当前平台不支持 systemd，请使用 setup --no-service。");
        return 1;
    }
    match parsed.command.as_str() {
        "help" | "" => {
            show_help();
            0
        }
        "version" => {
            println!("{}", config::RUNNING_VERSION);
            0
        }
        "setup" => run_setup(&parsed.options),
        "doctor" => run_doctor(&parsed.options).await,
        "pair" => run_pair().await,
        "diagnostics" => match diagnostics(&parsed) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("{e}");
                1
            }
        },
        #[cfg(windows)]
        "codex-remote" if matches!(args, [_, action] if action == "list") => {
            config::load_env_file();
            crate::codex::remote::list_local()
        }
        #[cfg(windows)]
        "codex-desktop" => {
            let result = match args {
                [_] => crate::codex::desktop::launch().await,
                [_, mode] if mode == "serve" => crate::codex::desktop::serve().await,
                _ => {
                    eprintln!("用法：jmux codex-desktop [serve]");
                    return 2;
                }
            };
            match result {
                Ok(()) => 0,
                Err(error) => {
                    eprintln!("桌面启动失败，{error}");
                    1
                }
            }
        }
        #[cfg(windows)]
        "mirror" => match open_db().and_then(|db| {
            crate::windows_mirror::command(&db, &parsed).map_err(|e| {
                format!("无法管理只读镜像，请核对接入开关、账号、工作区、CLI 和控制台。{e}")
            })
        }) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{error}");
                1
            }
        },
        "devices" => run_devices(&parsed),
        "service" => run_service(&parsed),
        "status" | "info" => run_status(),
        "update" => run_update(&parsed.options),
        "uninstall" => run_uninstall(&parsed.options),
        "start" => {
            // `start` is normally handled by main; reaching here means a
            // direct CLI dispatch. Treat it as a successful no-op so callers
            // can decide to start the server.
            0
        }
        other => {
            eprintln!("Unknown command: {other}. Run jmux help.");
            1
        }
    }
}

/// Returns true when the arguments should start the server.
pub fn should_start_server(args: &[String]) -> bool {
    let parsed = parse_args(args);
    parsed.command.is_empty() || parsed.command == "start"
}

/// Returns true when the process must exit instead of starting the server.
pub fn is_cli_command(args: &[String]) -> bool {
    !should_start_server(args)
}
