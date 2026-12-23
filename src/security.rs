// SPDX-License-Identifier: MIT
//! Edge security: trusted proxies, client attribution, rate limiting,
//! HTTPS/Host transport guard and strict Origin guard.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;

use axum::http::{HeaderMap, Method, StatusCode};

use crate::config::{
    cidr_contains, is_loopback_bind_host, is_loopback_hostname, parse_cidr, ClientIpHeader,
    DeploymentConfig, ParsedCidr,
};

pub const SHARED_CLIENT_KEY: &str = "shared";
pub const HSTS_HEADER_VALUE: &str = "max-age=31536000";

#[derive(Debug, Clone)]
pub struct ProxyTrust {
    pub client_ip_header: ClientIpHeader,
    pub proxy_hops: u8,
    pub trusted_proxies: Vec<ParsedCidr>,
}

impl ProxyTrust {
    pub fn from_config(config: &DeploymentConfig) -> Self {
        Self {
            client_ip_header: config.client_ip_header.clone(),
            proxy_hops: config.proxy_hops,
            trusted_proxies: config
                .trusted_proxies
                .iter()
                .filter_map(|e| parse_cidr(e))
                .collect(),
        }
    }
}

pub fn normalize_ip_address(raw: &str) -> Option<String> {
    let mut trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() > 2 {
        trimmed = &trimmed[1..trimmed.len() - 1];
    }
    if let Some(rest) = trimmed
        .strip_prefix("::ffff:")
        .or_else(|| trimmed.strip_prefix("::FFFF:"))
    {
        if rest.parse::<std::net::Ipv4Addr>().is_ok() {
            return Some(rest.to_string());
        }
    }
    trimmed.parse::<IpAddr>().ok().map(|_| trimmed.to_string())
}

pub fn is_loopback_address(raw: &str) -> bool {
    let Some(normalized) = normalize_ip_address(raw) else {
        return false;
    };
    if normalized == "::1" {
        return true;
    }
    normalized.starts_with("127.") && normalized.parse::<std::net::Ipv4Addr>().is_ok()
}

pub fn first_header_string(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
}

/// A header that must carry exactly one value; duplicate header lines are ambiguous.
pub fn single_header_string(headers: &HeaderMap, name: &str) -> Option<String> {
    let mut values = headers.get_all(name).iter();
    let first = values.next()?;
    if values.next().is_some() {
        return None;
    }
    first.to_str().ok().map(|s| s.trim().to_string())
}

pub fn is_trusted_peer(remote_address: Option<&str>, trust: &ProxyTrust) -> bool {
    let Some(raw) = remote_address else {
        return false;
    };
    let Some(ip) = normalize_ip_address(raw) else {
        return false;
    };
    if is_loopback_address(&ip) {
        return true;
    }
    trust
        .trusted_proxies
        .iter()
        .any(|cidr| cidr_contains(cidr, &ip))
}

pub fn read_declared_header_ip(headers: &HeaderMap, trust: &ProxyTrust) -> Option<String> {
    match trust.client_ip_header {
        ClientIpHeader::None => None,
        ClientIpHeader::XRealIp => {
            single_header_string(headers, "x-real-ip").and_then(|v| normalize_ip_address(&v))
        }
        ClientIpHeader::CfConnectingIp => {
            single_header_string(headers, "cf-connecting-ip").and_then(|v| normalize_ip_address(&v))
        }
        ClientIpHeader::XForwardedFor => {
            let mut joined = Vec::new();
            for value in headers.get_all("x-forwarded-for").iter() {
                if let Ok(text) = value.to_str() {
                    joined.push(text.to_string());
                }
            }
            if joined.is_empty() {
                return None;
            }
            let joined = joined.join(",");
            let hops: Vec<&str> = joined
                .split(',')
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            let needed = trust.proxy_hops as usize;
            if hops.len() < needed {
                return None;
            }
            normalize_ip_address(hops[hops.len() - needed])
        }
    }
}

pub fn resolve_client_address(
    remote_address: Option<&str>,
    headers: &HeaderMap,
    trust: &ProxyTrust,
) -> (Option<String>, &'static str) {
    let Some(socket_ip) = remote_address.and_then(normalize_ip_address) else {
        return (None, "unresolved");
    };
    if !is_trusted_peer(Some(&socket_ip), trust) {
        return (Some(socket_ip), "socket");
    }
    if trust.client_ip_header == ClientIpHeader::None {
        return (None, "unresolved");
    }
    let header_ip = read_declared_header_ip(headers, trust);
    match header_ip {
        Some(ip) if !is_loopback_address(&ip) => (Some(ip), "header"),
        _ => (None, "unresolved"),
    }
}

pub fn extract_real_client_ip(
    remote_address: Option<&str>,
    headers: &HeaderMap,
    trust: &ProxyTrust,
) -> String {
    resolve_client_address(remote_address, headers, trust)
        .0
        .unwrap_or_else(|| SHARED_CLIENT_KEY.to_string())
}

pub fn is_forwarded_https(
    remote_address: Option<&str>,
    headers: &HeaderMap,
    trust: &ProxyTrust,
) -> bool {
    if let Ok(origin) = std::env::var("PUBLIC_ORIGIN") {
        if origin.trim().to_ascii_lowercase().starts_with("https://") {
            return true;
        }
    }
    if is_trusted_peer(remote_address, trust) {
        if let Some(proto) = first_header_string(headers, "x-forwarded-proto") {
            if proto
                .split(',')
                .next()
                .map(|p| p.trim().to_ascii_lowercase())
                .as_deref()
                == Some("https")
            {
                return true;
            }
        }
    }
    false
}

// ---------------------------------------------------------------------------
// Rate limiter
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct RateVerdict {
    pub allowed: bool,
    pub retry_after_seconds: u64,
}

#[derive(Default)]
struct IpBucket {
    timestamps: Vec<u64>,
    failures: u32,
    banned_until: u64,
}

struct RateLimiterInner {
    buckets: HashMap<String, IpBucket>,
    shared_timestamps: Vec<u64>,
}

pub struct PublicIpRateLimiter {
    max_requests: usize,
    window_ms: u64,
    max_failures: u32,
    ban_duration_ms: u64,
    shared_max_requests: usize,
    inner: Mutex<RateLimiterInner>,
}

impl PublicIpRateLimiter {
    pub fn new(
        max_requests_per_minute: usize,
        window_ms: u64,
        max_failures: u32,
        ban_duration_ms: u64,
        shared_max_requests_per_minute: usize,
    ) -> Self {
        Self {
            max_requests: max_requests_per_minute,
            window_ms,
            max_failures,
            ban_duration_ms,
            shared_max_requests: shared_max_requests_per_minute,
            inner: Mutex::new(RateLimiterInner {
                buckets: HashMap::new(),
                shared_timestamps: Vec::new(),
            }),
        }
    }

    pub fn auth_default() -> Self {
        Self::new(10, 60_000, 8, 15 * 60 * 1000, 60)
    }

    fn now_ms() -> u64 {
        chrono::Utc::now().timestamp_millis().max(0) as u64
    }

    fn is_shared(key: &str) -> bool {
        key == SHARED_CLIENT_KEY || key == "unknown"
    }

    pub fn check_and_record_request(&self, raw_ip: &str) -> RateVerdict {
        self.check_and_record_at(raw_ip, Self::now_ms())
    }

    pub fn check_and_record_at(&self, raw_ip: &str, now: u64) -> RateVerdict {
        let mut guard = self.inner.lock().unwrap();
        if Self::is_shared(raw_ip) {
            guard
                .shared_timestamps
                .retain(|ts| now.saturating_sub(*ts) < self.window_ms);
            if guard.shared_timestamps.len() >= self.shared_max_requests {
                let oldest = guard.shared_timestamps.first().copied().unwrap_or(now);
                let wait = (oldest + self.window_ms).saturating_sub(now);
                return RateVerdict {
                    allowed: false,
                    retry_after_seconds: wait.div_ceil(1000).max(1),
                };
            }
            guard.shared_timestamps.push(now);
            return RateVerdict {
                allowed: true,
                retry_after_seconds: 0,
            };
        }

        if guard.buckets.len() >= 512 {
            let window_ms = self.window_ms;
            guard.buckets.retain(|_, bucket| {
                bucket
                    .timestamps
                    .retain(|t| now.saturating_sub(*t) < window_ms);
                !(bucket.timestamps.is_empty()
                    && bucket.banned_until <= now
                    && bucket.failures == 0)
            });
        }

        let bucket = guard.buckets.entry(raw_ip.to_string()).or_default();
        if bucket.banned_until > now {
            let wait = bucket.banned_until - now;
            return RateVerdict {
                allowed: false,
                retry_after_seconds: wait.div_ceil(1000).max(1),
            };
        }
        bucket
            .timestamps
            .retain(|ts| now.saturating_sub(*ts) < self.window_ms);
        if bucket.timestamps.len() >= self.max_requests {
            bucket.banned_until = now + self.ban_duration_ms;
            return RateVerdict {
                allowed: false,
                retry_after_seconds: (self.ban_duration_ms / 1000).max(1),
            };
        }
        bucket.timestamps.push(now);
        RateVerdict {
            allowed: true,
            retry_after_seconds: 0,
        }
    }

    pub fn record_failure(&self, raw_ip: &str) {
        if Self::is_shared(raw_ip) {
            return;
        }
        let now = Self::now_ms();
        let mut guard = self.inner.lock().unwrap();
        let bucket = guard.buckets.entry(raw_ip.to_string()).or_default();
        bucket.failures += 1;
        if bucket.failures >= self.max_failures {
            bucket.banned_until = now + self.ban_duration_ms;
        }
    }

    pub fn clear_failures(&self, raw_ip: &str) {
        if Self::is_shared(raw_ip) {
            return;
        }
        let mut guard = self.inner.lock().unwrap();
        if let Some(bucket) = guard.buckets.get_mut(raw_ip) {
            bucket.failures = 0;
            bucket.banned_until = 0;
        }
    }
}

// ---------------------------------------------------------------------------
// Transport guard
// ---------------------------------------------------------------------------

fn read_forwarded_proto(headers: &HeaderMap) -> Option<String> {
    first_header_string(headers, "x-forwarded-proto").and_then(|proto| {
        let first = proto
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if first.is_empty() {
            None
        } else {
            Some(first)
        }
    })
}

fn normalize_host_header(value: Option<&str>) -> Option<(String, String)> {
    let value = value?.trim();
    if value.is_empty()
        || value.contains('/')
        || value.contains('?')
        || value.contains('@')
        || value.contains('#')
    {
        return None;
    }
    let (hostname_raw, port_part) = match value.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(':') => (h, Some(p)),
        _ => (value, None),
    };
    let hostname = hostname_raw.trim().to_ascii_lowercase();
    if hostname.is_empty() || hostname.contains(char::is_whitespace) {
        return None;
    }
    let port: u16 = match port_part {
        None => 443,
        Some(p) => {
            if p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let parsed: u32 = p.parse().ok()?;
            if parsed == 0 || parsed > 65535 {
                return None;
            }
            parsed as u16
        }
    };
    let host = if port == 443 {
        hostname.clone()
    } else {
        format!("{hostname}:{port}")
    };
    Some((host, hostname))
}

pub struct TransportError {
    pub status: StatusCode,
    pub message: String,
}

pub fn check_transport(
    remote_address: Option<&str>,
    headers: &HeaderMap,
    public_origin: &str,
    trust: &ProxyTrust,
) -> Result<(), TransportError> {
    let trusted_peer = is_trusted_peer(remote_address, trust);
    if trusted_peer {
        if let Some(proto) = read_forwarded_proto(headers) {
            if proto != "https" {
                return Err(TransportError {
                    status: StatusCode::FORBIDDEN,
                    message: format!(
                        "JMux only serves HTTPS. The reverse proxy forwarded a {proto} request; open {public_origin} instead (or make the proxy redirect HTTP to HTTPS)."
                    ),
                });
            }
        }
    }
    let public_host = public_origin
        .strip_prefix("https://")
        .unwrap_or(public_origin)
        .trim_end_matches('/')
        .to_ascii_lowercase();
    if let Some((host, hostname)) =
        normalize_host_header(single_header_string(headers, "host").as_deref())
    {
        if host == public_host || is_loopback_hostname(&hostname) {
            return Ok(());
        }
    }
    if trusted_peer {
        if let Some(forwarded) = first_header_string(headers, "x-forwarded-host") {
            let first = forwarded.split(',').next().map(|s| s.trim());
            if let Some((host, _)) = normalize_host_header(first) {
                if host == public_host {
                    return Ok(());
                }
            }
        }
    }
    Err(TransportError {
        status: StatusCode::MISDIRECTED_REQUEST,
        message: format!(
            "This JMux server only answers for {public_origin}. If you use a reverse proxy, forward the original Host header (or X-Forwarded-Host)."
        ),
    })
}

// ---------------------------------------------------------------------------
// Origin guard
// ---------------------------------------------------------------------------

fn parse_origin(raw: &str) -> Option<(String, String, String)> {
    let raw = raw.trim();
    if raw.is_empty() || raw == "null" {
        return None;
    }
    let (scheme, rest) = if let Some(rest) = raw.strip_prefix("https://") {
        ("https", rest)
    } else {
        let rest = raw.strip_prefix("http://")?;
        ("http", rest)
    };
    if rest.is_empty()
        || rest.contains('/')
        || rest.contains('?')
        || rest.contains('#')
        || rest.contains('@')
    {
        return None;
    }
    let (hostname_raw, port_part) = match rest.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(':') => (h, Some(p)),
        _ => (rest, None),
    };
    let hostname = hostname_raw.trim().to_ascii_lowercase();
    if hostname.is_empty() || hostname.contains(char::is_whitespace) {
        return None;
    }
    let default_port = if scheme == "https" { 443 } else { 80 };
    let port: u16 = match port_part {
        None => default_port,
        Some(p) => {
            if p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            p.parse::<u32>().ok().filter(|p| *p > 0 && *p <= 65535)? as u16
        }
    };
    let host = if port == default_port {
        hostname.clone()
    } else {
        format!("{hostname}:{port}")
    };
    let origin = format!("{scheme}://{host}");
    Some((origin, host, hostname))
}

pub fn parse_origin_string(raw: &str) -> Option<(String, String, String)> {
    parse_origin(raw)
}

pub fn normalize_origin_string(raw: Option<&str>) -> Option<String> {
    let raw = raw?;
    parse_origin(raw).map(|(origin, _, _)| origin)
}

fn origin_matches_fallback_host(
    origin_header: &str,
    host_header: Option<&str>,
    forwarded_host: Option<&str>,
) -> bool {
    let Some((_, origin_host, origin_hostname)) = parse_origin(origin_header) else {
        return false;
    };
    let mut candidates: Vec<String> = Vec::new();
    if let Some(host) = host_header {
        let first = host
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if !first.is_empty() {
            candidates.push(first.clone());
        }
    }
    if let Some(host) = forwarded_host {
        let first = host
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if !first.is_empty() {
            candidates.push(first);
        }
    }
    if candidates.contains(&origin_host) {
        return true;
    }
    let loopback_names = ["localhost", "127.0.0.1", "[::1]", "::1"];
    let req_host_only = host_header
        .map(|h| {
            h.split(',')
                .next()
                .unwrap_or("")
                .trim()
                .split(':')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
        })
        .unwrap_or_default();
    loopback_names.contains(&origin_hostname.as_str())
        && loopback_names.contains(&req_host_only.as_str())
}

pub fn effective_public_origin(configured: Option<&str>) -> Option<String> {
    match configured {
        Some(raw) => normalize_origin_string(Some(raw)).filter(|o| o.starts_with("https://")),
        None => None,
    }
}

pub fn check_http_origin(
    method: &Method,
    headers: &HeaderMap,
    public_origin: Option<&str>,
) -> Result<(), String> {
    let configured = effective_public_origin(public_origin);
    let request_origin = first_header_string(headers, "origin");
    let host = first_header_string(headers, "host");
    let forwarded = first_header_string(headers, "x-forwarded-host");
    let state_changing = matches!(
        *method,
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    );
    if state_changing {
        let Some(origin) = request_origin.as_deref() else {
            return Err("Forbidden: state-changing requests must carry an Origin header.".into());
        };
        if let Some(configured) = configured {
            if normalize_origin_string(Some(origin)).as_deref() != Some(configured.as_str()) {
                return Err("Forbidden: Origin header must strictly match PUBLIC_ORIGIN.".into());
            }
            return Ok(());
        }
        if !origin_matches_fallback_host(origin, host.as_deref(), forwarded.as_deref()) {
            return Err("Forbidden: Cross-site state-changing request rejected.".into());
        }
        return Ok(());
    }
    if let Some(origin) = request_origin.as_deref() {
        if let Some(configured) = configured {
            if normalize_origin_string(Some(origin)).as_deref() != Some(configured.as_str()) {
                return Err("Forbidden: Cross-origin API read rejected.".into());
            }
        } else if !origin_matches_fallback_host(origin, host.as_deref(), forwarded.as_deref()) {
            return Err("Forbidden: Cross-origin API read rejected.".into());
        }
    }
    Ok(())
}

pub fn check_ws_upgrade(
    remote_address: Option<&str>,
    headers: &HeaderMap,
    public_origin: Option<&str>,
    trust: &ProxyTrust,
) -> Result<(), String> {
    let configured = normalize_origin_string(public_origin);
    let request_origin = first_header_string(headers, "origin");
    if let Some(configured_origin) = configured {
        let Some(origin) = request_origin.as_deref() else {
            return Err("WebSocket upgrade Origin does not match PUBLIC_ORIGIN.".into());
        };
        if normalize_origin_string(Some(origin)).as_deref() != Some(configured_origin.as_str()) {
            return Err("WebSocket upgrade Origin does not match PUBLIC_ORIGIN.".into());
        }
        if configured_origin.starts_with("https://") && is_trusted_peer(remote_address, trust) {
            if let Some(proto) = read_forwarded_proto(headers) {
                if proto != "https" {
                    return Err(
                        "WebSocket upgrade arrived over plain HTTP; JMux only accepts wss://."
                            .into(),
                    );
                }
            }
        }
        return Ok(());
    }
    let Some(origin) = request_origin.as_deref() else {
        return Ok(());
    };
    let host = first_header_string(headers, "host");
    let forwarded = first_header_string(headers, "x-forwarded-host");
    if !origin_matches_fallback_host(origin, host.as_deref(), forwarded.as_deref()) {
        return Err("Cross-site WebSocket upgrade rejected.".into());
    }
    Ok(())
}

/// Whether a non-loopback bind must drop peers outside TRUSTED_PROXIES.
pub fn should_drop_peer(config: &DeploymentConfig, remote_address: Option<&str>) -> bool {
    if is_loopback_bind_host(&config.bind_host) {
        return false;
    }
    let trust = ProxyTrust::from_config(config);
    !is_trusted_peer(remote_address, &trust)
}
