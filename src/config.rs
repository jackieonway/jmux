// SPDX-License-Identifier: MIT
//! Deployment configuration, product paths and environment-file helpers.
//! Fail-closed validation mirrors the production contract: insecure settings
//! never reach the server bootstrap.

use std::collections::HashMap;
use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

pub const PRODUCT_NAME: &str = "JMux";
pub const PRODUCT_TOKEN: &str = "jmux";
pub const DATA_ROOT_NAME: &str = ".jmux";
pub const DATABASE_FILENAME: &str = "jmux.db";
pub const ENV_FILENAME: &str = "jmux.env";
pub const SYSTEMD_SERVICE_NAME: &str = "jmux.service";
pub const ENVIRONMENT_PREFIX: &str = "JMUX_";
pub const AUTH_COOKIE_NAME: &str = "jmux_auth";
pub const RUNNING_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const PROTOCOL_VERSION: i64 = 2;

pub const DEFAULT_BIND_HOST: &str = "127.0.0.1";
pub const DEFAULT_SERVER_PORT: u16 = 3001;
pub const MAX_PROXY_HOPS: u8 = 8;
pub const CLIENT_IP_HEADERS: [&str; 4] =
    ["none", "x-real-ip", "x-forwarded-for", "cf-connecting-ip"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientIpHeader {
    None,
    XRealIp,
    XForwardedFor,
    CfConnectingIp,
}

#[derive(Debug, Clone)]
pub struct DeploymentConfig {
    pub public_origin: Option<String>,
    pub bind_host: String,
    pub port: u16,
    pub trusted_proxies: Vec<String>,
    pub client_ip_header: ClientIpHeader,
    pub proxy_hops: u8,
}

#[derive(Debug, Clone)]
pub struct DeploymentConfigResult {
    pub config: DeploymentConfig,
    pub errors: Vec<String>,
}

pub fn home_dir() -> PathBuf {
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home);
        }
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        if !profile.trim().is_empty() {
            return PathBuf::from(profile);
        }
    }
    PathBuf::from(".")
}

/// Account home, which may differ from the service's isolated HOME or workspace root.
pub fn account_home() -> PathBuf {
    #[cfg(unix)]
    {
        let mut record = std::mem::MaybeUninit::<libc::passwd>::uninit();
        let mut buffer = vec![0u8; 16 * 1024];
        let mut result = std::ptr::null_mut();
        // SAFETY: libc writes into the supplied record and buffer; the directory is copied before either drops.
        unsafe {
            if libc::getpwuid_r(
                libc::geteuid(),
                record.as_mut_ptr(),
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                &mut result,
            ) == 0
                && !result.is_null()
                && !(*result).pw_dir.is_null()
            {
                let value = std::ffi::CStr::from_ptr((*result).pw_dir).to_bytes();
                let path = PathBuf::from(
                    <std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(value),
                );
                if path.is_absolute() {
                    return path;
                }
            }
        }
    }
    home_dir()
}

pub fn workspace_home() -> PathBuf {
    std::env::var_os("JMUX_WORKSPACE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(home_dir)
}

pub fn data_dir() -> PathBuf {
    // Keep per-instance state separate without changing the CLI account HOME.
    std::env::var_os("JMUX_DATA_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute() && dir.parent().is_some())
        .unwrap_or_else(|| {
            #[cfg(windows)]
            if let Some(base) = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
            {
                return base.join("JMux").join("data");
            }
            home_dir().join(DATA_ROOT_NAME)
        })
}

pub fn env_file_path() -> PathBuf {
    std::env::var("JMUX_ENV_FILE")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| data_dir().join(ENV_FILENAME))
}

pub fn database_path() -> PathBuf {
    std::env::var("DATABASE_PATH")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| data_dir().join(DATABASE_FILENAME))
}

pub fn service_unit_path() -> PathBuf {
    let config_home = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"));
    config_home
        .join("systemd")
        .join("user")
        .join(SYSTEMD_SERVICE_NAME)
}

/// Reads a product setting `JMUX_<name>`.
pub fn read_product_env(name: &str) -> Option<String> {
    std::env::var(format!("{ENVIRONMENT_PREFIX}{name}")).ok()
}

// ---------------------------------------------------------------------------
// Environment file
// ---------------------------------------------------------------------------

fn valid_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub fn parse_env_text(text: &str) -> Vec<(String, String)> {
    let mut values = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(sep) = line.find('=') else { continue };
        if sep == 0 {
            continue;
        }
        let key = line[..sep].trim();
        if !valid_env_key(key) {
            continue;
        }
        let value = line[sep + 1..]
            .trim()
            .trim_matches(|c| c == '\'' || c == '"');
        values.push((key.to_string(), value.to_string()));
    }
    values
}

pub fn read_env_file(path: &Path) -> std::io::Result<Vec<(String, String)>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(parse_env_text(&text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

pub fn apply_env_updates(
    existing_text: &str,
    updates: &HashMap<String, Option<String>>,
) -> Result<String, String> {
    for (key, value) in updates {
        if let Some(value) = value {
            if !valid_env_key(key) {
                return Err(format!("Invalid environment key: {key}"));
            }
            if value.contains('\n') || value.contains('\r') || value.contains('\0') {
                return Err(format!("{key} must not contain line breaks."));
            }
        }
    }
    let mut pending: Vec<(String, Option<String>)> = updates
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let mut output: Vec<String> = Vec::new();
    for raw_line in existing_text.lines() {
        let trimmed = raw_line.trim();
        let key = if !trimmed.starts_with('#') {
            trimmed.find('=').and_then(|sep| {
                if sep > 0 {
                    Some(trimmed[..sep].trim().to_string())
                } else {
                    None
                }
            })
        } else {
            None
        };
        if let Some(key) = key {
            if let Some(pos) = pending.iter().position(|(k, _)| *k == key) {
                let (_, value) = pending.remove(pos);
                if let Some(value) = value {
                    output.push(format!("{key}={value}"));
                }
                continue;
            }
        }
        output.push(raw_line.to_string());
    }
    while output.last().map(|l| l.is_empty()).unwrap_or(false) {
        output.pop();
    }
    for (key, value) in pending {
        if let Some(value) = value {
            output.push(format!("{key}={value}"));
        }
    }
    Ok(format!("{}\n", output.join("\n")))
}

pub fn write_env_file(
    path: &Path,
    updates: &HashMap<String, Option<String>>,
) -> Result<(), String> {
    let directory = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(directory, fs::Permissions::from_mode(0o700));
    }
    let existing = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    let next = apply_env_updates(&existing, updates)?;
    let temp_path = directory.join(format!(
        ".{}.{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("env"),
        std::process::id()
    ));
    let _ = fs::remove_file(&temp_path);
    fs::write(&temp_path, next).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&temp_path, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&temp_path, path).map_err(|e| {
        let _ = fs::remove_file(&temp_path);
        e.to_string()
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn executable(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            return false;
        }
    }
    meta.is_file()
}

pub fn configure_cli_path() {
    let Some(extra) =
        std::env::var_os("JMUX_CLI_PATH").or_else(|| std::env::var_os("JMUX_DISCOVERED_CLI_PATH"))
    else {
        return;
    };
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = Vec::new();
    for dir in std::env::split_paths(&extra).chain(std::env::split_paths(&inherited)) {
        if dir.is_absolute() && !paths.contains(&dir) {
            paths.push(dir);
        }
    }
    if !paths.is_empty() {
        if let Ok(path) = std::env::join_paths(paths) {
            std::env::set_var("PATH", path);
        }
    }
}

/// Loads the env file without overriding variables already present in the process.
pub fn load_env_file() {
    let path = env_file_path();
    let Ok(pairs) = read_env_file(&path) else {
        return;
    };
    for (key, value) in pairs {
        #[cfg(windows)]
        if matches!(
            key.to_ascii_uppercase().as_str(),
            "JMUX_ENV_FILE" | "JMUX_DATA_DIR" | "LOCALAPPDATA" | "USERPROFILE" | "HOME"
        ) {
            continue;
        }
        if std::env::var(&key).is_err() {
            std::env::set_var(key, value);
        }
    }
}

// ---------------------------------------------------------------------------
// Deployment contract
// ---------------------------------------------------------------------------

pub fn is_loopback_hostname(hostname: &str) -> bool {
    matches!(
        hostname.trim().to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1" | "[::1]"
    )
}

pub fn is_loopback_bind_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    if h == "localhost" || h == "::1" {
        return true;
    }
    h.starts_with("127.")
        && h.split('.').count() == 4
        && h.split('.').skip(1).all(|p| p.parse::<u8>().is_ok())
}

fn strip_ipv6_brackets(value: &str) -> &str {
    if value.starts_with('[') && value.ends_with(']') {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

#[derive(Debug, Clone)]
pub struct ParsedCidr {
    pub address: String,
    pub prefix: u8,
}

pub fn parse_cidr(entry: &str) -> Option<ParsedCidr> {
    let trimmed = entry.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = trimmed.split('/');
    let raw_address = parts.next()?;
    let raw_prefix = parts.next();
    if parts.next().is_some() || raw_address.is_empty() {
        return None;
    }
    let address = strip_ipv6_brackets(raw_address);
    let ip = address.parse::<IpAddr>().ok()?;
    let ipv4 = ip.is_ipv4();
    let max_prefix: u8 = if ipv4 { 32 } else { 128 };
    let prefix = match raw_prefix {
        None => max_prefix,
        Some(raw) => {
            if raw.is_empty() || raw.len() > 3 || !raw.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let value: u16 = raw.parse().ok()?;
            if value > max_prefix as u16 {
                return None;
            }
            value as u8
        }
    };
    Some(ParsedCidr {
        address: address.to_string(),
        prefix,
    })
}

pub fn cidr_contains(cidr: &ParsedCidr, candidate: &str) -> bool {
    let Ok(ip) = candidate.parse::<IpAddr>() else {
        return false;
    };
    match (ip, &cidr.address.parse::<IpAddr>()) {
        (IpAddr::V4(ip), Ok(IpAddr::V4(net))) => {
            let mask = if cidr.prefix == 0 {
                0u32
            } else {
                u32::MAX << (32 - cidr.prefix as u32)
            };
            (u32::from(ip) & mask) == (u32::from(*net) & mask)
        }
        (IpAddr::V6(ip), Ok(IpAddr::V6(net))) => {
            let mask = if cidr.prefix == 0 {
                0u128
            } else {
                u128::MAX << (128 - cidr.prefix as u32)
            };
            (u128::from(ip) & mask) == (u128::from(*net) & mask)
        }
        _ => false,
    }
}

struct ParsedOrigin {
    origin: String,
    hostname: String,
}

fn parse_public_origin(raw: Option<&String>, errors: &mut Vec<String>) -> Option<ParsedOrigin> {
    let value = raw.map(|s| s.trim()).unwrap_or("");
    if value.is_empty() {
        errors.push(
            "PUBLIC_ORIGIN is not set. Set it to the HTTPS address your phone opens, e.g. PUBLIC_ORIGIN=https://jmux.example.com".into(),
        );
        return None;
    }
    let Some(rest) = value.strip_prefix("https://") else {
        let scheme = value.split("://").next().unwrap_or(value);
        let shown = if value.contains("://") {
            format!("{scheme}://")
        } else {
            value.to_string()
        };
        errors.push(format!(
            "PUBLIC_ORIGIN must use https:// (got {shown}). JMux does not support plain-HTTP deployments."
        ));
        return None;
    };
    if rest.contains('@') {
        errors.push("PUBLIC_ORIGIN must only contain an HTTPS host and optional port.".into());
        return None;
    }
    let (host_port, has_suffix) = match rest.find(['/', '?', '#']) {
        Some(idx) => (&rest[..idx], true),
        None => (rest, false),
    };
    if has_suffix {
        let suffix = &rest[host_port.len()..];
        if suffix != "/" {
            errors.push("PUBLIC_ORIGIN must only contain an HTTPS host and optional port.".into());
            return None;
        }
    }
    if host_port.is_empty() {
        errors.push(format!("PUBLIC_ORIGIN \"{value}\" is not a valid URL."));
        return None;
    }
    let (hostname_raw, port_part) = match host_port.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(':') => (h, Some(p)),
        _ => (host_port, None),
    };
    let hostname = hostname_raw.trim().to_ascii_lowercase();
    if hostname.is_empty() || hostname.contains(char::is_whitespace) {
        errors.push(format!("PUBLIC_ORIGIN \"{value}\" is not a valid URL."));
        return None;
    }
    if hostname.parse::<IpAddr>().is_ok() || hostname.starts_with('[') {
        errors.push("PUBLIC_ORIGIN must use a domain name: WebAuthn Passkeys cannot be bound to a bare IP address.".into());
        return None;
    }
    let mut port: Option<u16> = None;
    if let Some(p) = port_part {
        if p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()) {
            errors.push(format!("PUBLIC_ORIGIN \"{value}\" is not a valid URL."));
            return None;
        }
        let parsed: u32 = p.parse().ok().unwrap_or(0);
        if parsed == 0 || parsed > 65535 {
            errors.push(format!("PUBLIC_ORIGIN \"{value}\" is not a valid URL."));
            return None;
        }
        if parsed != 443 {
            port = Some(parsed as u16);
        }
    }
    let host = match port {
        Some(p) => format!("{hostname}:{p}"),
        None => hostname.clone(),
    };
    let origin = format!("https://{host}");
    Some(ParsedOrigin { origin, hostname })
}

fn split_list(value: Option<&String>) -> Vec<String> {
    value
        .map(|v| {
            v.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

pub fn read_deployment_config(env: &HashMap<String, String>) -> DeploymentConfigResult {
    let mut errors: Vec<String> = Vec::new();
    let get = |key: &str| env.get(key).cloned();

    let parsed_origin = parse_public_origin(get("PUBLIC_ORIGIN").as_ref(), &mut errors);
    let public_origin = parsed_origin.as_ref().map(|o| o.origin.clone());
    let public_hostname = parsed_origin.as_ref().map(|o| o.hostname.clone());

    let rp_id = get("RP_ID")
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty());
    match &rp_id {
        None => errors.push(
            "RP_ID is not set. Set it to the domain of PUBLIC_ORIGIN, e.g. RP_ID=jmux.example.com"
                .into(),
        ),
        Some(rp) => {
            if let Some(hostname) = &public_hostname {
                if hostname != rp && !hostname.ends_with(&format!(".{rp}")) {
                    errors.push(format!(
                        "RP_ID \"{rp}\" does not match PUBLIC_ORIGIN host \"{hostname}\". RP_ID must equal that host or one of its parent domains."
                    ));
                }
            }
        }
    }

    let bind_host = get("HOST")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| DEFAULT_BIND_HOST.to_string());
    if bind_host != "localhost" && strip_ipv6_brackets(&bind_host).parse::<IpAddr>().is_err() {
        errors.push(format!(
            "HOST \"{bind_host}\" must be an IP address (default {DEFAULT_BIND_HOST})."
        ));
    }

    let raw_port = get("SERVER_PORT")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| DEFAULT_SERVER_PORT.to_string());
    let parsed_port = if !raw_port.is_empty()
        && raw_port.len() <= 5
        && raw_port.chars().all(|c| c.is_ascii_digit())
    {
        raw_port.parse::<u32>().ok()
    } else {
        None
    };
    let port_valid = matches!(parsed_port, Some(p) if (1..=65535).contains(&p));
    if !port_valid {
        errors.push(format!(
            "SERVER_PORT \"{raw_port}\" must be an integer between 1 and 65535."
        ));
    }
    let port = if port_valid {
        parsed_port.unwrap() as u16
    } else {
        DEFAULT_SERVER_PORT
    };

    let trusted_all = split_list(get("TRUSTED_PROXIES").as_ref());
    let invalid: Vec<String> = trusted_all
        .iter()
        .filter(|e| parse_cidr(e).is_none())
        .cloned()
        .collect();
    if !invalid.is_empty() {
        errors.push(format!(
            "TRUSTED_PROXIES contains invalid entries: {} (use IPs or CIDRs such as 172.17.0.0/16).",
            invalid.join(", ")
        ));
    }
    let trusted_proxies: Vec<String> = trusted_all
        .into_iter()
        .filter(|e| parse_cidr(e).is_some())
        .collect();
    if !is_loopback_bind_host(&bind_host) && trusted_proxies.is_empty() {
        errors.push(format!(
            "HOST={bind_host} exposes JMux beyond loopback, so TRUSTED_PROXIES must list the reverse proxy addresses allowed to connect (all other peers are dropped)."
        ));
    }

    let raw_header = get("CLIENT_IP_HEADER")
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "none".into());
    let client_ip_header = match raw_header.as_str() {
        "x-real-ip" => ClientIpHeader::XRealIp,
        "x-forwarded-for" => ClientIpHeader::XForwardedFor,
        "cf-connecting-ip" => ClientIpHeader::CfConnectingIp,
        "none" => ClientIpHeader::None,
        _ => {
            errors.push(format!(
                "CLIENT_IP_HEADER \"{}\" must be one of: {}.",
                get("CLIENT_IP_HEADER").unwrap_or_default(),
                CLIENT_IP_HEADERS.join(", ")
            ));
            ClientIpHeader::None
        }
    };

    let raw_hops = get("TRUSTED_PROXY_HOPS")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "1".into());
    let parsed_hops = if !raw_hops.is_empty() && raw_hops.chars().all(|c| c.is_ascii_digit()) {
        raw_hops.parse::<u32>().ok()
    } else {
        None
    };
    let hops_valid = matches!(parsed_hops, Some(h) if (1..=MAX_PROXY_HOPS as u32).contains(&h));
    if !hops_valid {
        errors.push(format!(
            "TRUSTED_PROXY_HOPS \"{raw_hops}\" must be an integer between 1 and {MAX_PROXY_HOPS}."
        ));
    }
    let proxy_hops = if hops_valid {
        parsed_hops.unwrap().min(MAX_PROXY_HOPS as u32) as u8
    } else {
        1
    };

    DeploymentConfigResult {
        config: DeploymentConfig {
            public_origin,
            bind_host,
            port,
            trusted_proxies,
            client_ip_header,
            proxy_hops,
        },
        errors,
    }
}

pub fn env_map() -> HashMap<String, String> {
    std::env::vars().collect()
}

pub fn read_deployment_config_env() -> DeploymentConfigResult {
    read_deployment_config(&env_map())
}

pub fn require_production_config() -> Result<DeploymentConfig, Vec<String>> {
    #[cfg(windows)]
    if crate::workspace::windows::workspaces().is_none()
        && [
            "JMUX_WORKSPACE_MODE",
            "JMUX_WORKSPACE_HOME",
            "JMUX_WORKSPACE_ROOTS",
            "JMUX_WORKSPACE_DRIVES",
        ]
        .iter()
        .any(|key| std::env::var_os(key).is_some())
    {
        return Err(vec![
            "工作区配置无效，请检查 JMUX_WORKSPACE_MODE、JMUX_WORKSPACE_HOME 和 JMUX_WORKSPACE_ROOTS。".into(),
        ]);
    }
    let result = read_deployment_config_env();
    if result.errors.is_empty() {
        Ok(result.config)
    } else {
        Err(result.errors)
    }
}

pub fn print_config_problems(errors: &[String]) {
    eprintln!("\n\x1b[31m✖\x1b[0m JMux is not configured for a safe public deployment:");
    for problem in errors {
        eprintln!("    - {problem}");
    }
    eprintln!("\n  Run \x1b[1mjmux setup\x1b[0m to fix the configuration.\n");
}
