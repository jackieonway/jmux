// SPDX-License-Identifier: MIT
//! Shared application state.

use std::collections::HashMap;
use std::sync::Mutex;

use axum::http::HeaderMap;
use tokio::sync::broadcast;

use crate::codex::CodexTasks;
use crate::config::DeploymentConfig;
use crate::db::Db;
use crate::security::{is_forwarded_https, ProxyTrust};
#[cfg(target_os = "linux")]
use crate::status::StatusSampler;

pub struct AppState {
    #[cfg(windows)]
    pub phone_paused: std::sync::atomic::AtomicBool,
    #[cfg(windows)]
    pub terminals: crate::windows_sessions::Sessions,
    #[cfg(windows)]
    pub transfers: crate::uploads::windows::Transfers,
    pub downloads: crate::workspace::Downloads,
    pub approvals: crate::tmux::approval::Approvals,
    pub launches: crate::operations::Operations,
    pub hub: crate::realtime::Hub,
    pub connections: crate::connections::Registry,
    pub db: Db,
    pub jwt_secret: Vec<u8>,
    pub boot_id: String,
    pub auth_limiter: crate::security::PublicIpRateLimiter,
    pub events: broadcast::Sender<String>,
    #[cfg(target_os = "linux")]
    pub metrics: StatusSampler,
    #[cfg(windows)]
    pub(crate) network: crate::routes::status_metrics::NetworkSampler,
    pub claude_refresh: tokio::sync::Mutex<()>,
    pub claude_models: Mutex<crate::tmux::ClaudeModelCache>,
    pub switched_models: Mutex<HashMap<String, (String, i64)>>,
    pub recent_codex_turns: Mutex<std::collections::VecDeque<(i64, String, String)>>,
    #[cfg(test)]
    pub push_stub: Mutex<crate::push::Stub>,
    pub push_last_test: Mutex<HashMap<i64, i64>>,
    pub codex: CodexTasks,
    pub boot_config: DeploymentConfig,
}

impl AppState {
    pub fn new(db: Db, boot_config: DeploymentConfig) -> Self {
        let jwt_secret = db.ensure_jwt_secret();
        let (events, _) = broadcast::channel::<String>(64);
        Self {
            #[cfg(windows)]
            phone_paused: std::sync::atomic::AtomicBool::new(
                db.get_config("windows_phone_paused").as_deref() == Some("1"),
            ),
            #[cfg(windows)]
            terminals: Default::default(),
            #[cfg(windows)]
            transfers: Default::default(),
            downloads: Default::default(),
            approvals: Default::default(),
            launches: Default::default(),
            hub: Default::default(),
            connections: Default::default(),
            db,
            jwt_secret,
            boot_id: uuid::Uuid::new_v4().to_string(),
            auth_limiter: crate::security::PublicIpRateLimiter::auth_default(),
            events,
            #[cfg(target_os = "linux")]
            metrics: StatusSampler::default(),
            #[cfg(windows)]
            network: Default::default(),
            claude_refresh: tokio::sync::Mutex::new(()),
            claude_models: Mutex::new(crate::tmux::ClaudeModelCache::default()),
            switched_models: Mutex::new(HashMap::new()),
            recent_codex_turns: Default::default(),
            #[cfg(test)]
            push_stub: Default::default(),
            push_last_test: Mutex::new(HashMap::new()),
            codex: CodexTasks::new(),
            boot_config,
        }
    }

    #[cfg(windows)]
    pub fn paused(&self) -> bool {
        self.phone_paused.load(std::sync::atomic::Ordering::Acquire)
    }

    #[cfg(windows)]
    pub fn set_paused(&self, paused: bool) -> Result<(), String> {
        let _guard = self.connections.admission.write().unwrap();
        if self.paused() == paused {
            return Ok(());
        }
        self.db
            .set_phone_pause(paused)
            .map_err(|_| "无法保存访问状态")?;
        self.phone_paused
            .store(paused, std::sync::atomic::Ordering::Release);
        if paused {
            self.codex.release_device(None);
            self.downloads.invalidate(None);
            self.connections.invalidate();
        }
        Ok(())
    }

    #[cfg(windows)]
    pub fn revoke_phone(&self, id: &str) -> bool {
        let _guard = self.connections.admission.write().unwrap();
        if !self.db.revoke_exact(id) {
            return false;
        }
        self.codex.release_device(Some(id));
        self.downloads.invalidate(Some(id));
        self.connections.invalidate();
        true
    }

    pub fn broadcast_event(&self, payload: serde_json::Value) {
        let message = payload.to_string();
        let _ = self.events.send(if message.len() > 64 * 1024 {
            r#"{"type":"resync"}"#.to_owned()
        } else {
            message
        });
    }

    pub fn public_origin_for_guard(&self) -> Option<String> {
        std::env::var("PUBLIC_ORIGIN")
            .ok()
            .or_else(|| self.boot_config.public_origin.clone())
    }

    pub fn proxy_trust(&self) -> ProxyTrust {
        ProxyTrust::from_config(&self.boot_config)
    }

    pub fn session_max_age_seconds(&self) -> i64 {
        let days = crate::jwt::resolve_session_days(
            crate::config::read_product_env("SESSION_DAYS").as_deref(),
        );
        days * 24 * 60 * 60
    }
}

pub fn build_auth_cookie(
    token: &str,
    max_age_seconds: i64,
    remote_address: Option<&str>,
    headers: &HeaderMap,
    trust: &ProxyTrust,
) -> String {
    let secure = is_forwarded_https(remote_address, headers, trust);
    let mut cookie = format!(
        "{}={}; Max-Age={}; Path=/; HttpOnly; SameSite=Strict",
        crate::config::AUTH_COOKIE_NAME,
        token,
        max_age_seconds
    );
    if secure {
        cookie.push_str("; Secure");
    }
    cookie
}

pub fn clear_auth_cookie(
    remote_address: Option<&str>,
    headers: &HeaderMap,
    trust: &ProxyTrust,
) -> String {
    let secure = is_forwarded_https(remote_address, headers, trust);
    let mut cookie = format!(
        "{}=; Max-Age=0; Path=/; HttpOnly; SameSite=Strict",
        crate::config::AUTH_COOKIE_NAME
    );
    if secure {
        cookie.push_str("; Secure");
    }
    cookie
}
