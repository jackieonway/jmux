// SPDX-License-Identifier: MIT
//! JMux server and CLI binary.
//!
//! Middleware order mirrors the original deployment contract:
//! client_meta (outermost) -> no-store -> Origin guard -> transport guard ->
//! session_slide (innermost) -> routes -> static assets -> API 404 ->
//! SPA fallback -> unified error handling.

mod auth;
mod capabilities;
mod cli;
mod codex;
mod config;
mod connections;
#[cfg(windows)]
mod conpty;
mod db;
#[cfg(target_os = "linux")]
mod dedicated;
mod errors;
mod jwt;
mod operations;
mod provider_cli;
mod push;
mod realtime;
mod routes;
mod screen;
mod security;
mod state;
#[cfg(target_os = "linux")]
mod status;
mod tmux;
mod transcript;
mod uploads;
mod util;
mod webauthn;
#[cfg(windows)]
mod windows_data;
#[cfg(windows)]
mod windows_mirror;
#[cfg(windows)]
mod windows_quota;
#[cfg(windows)]
mod windows_sessions;
#[cfg(windows)]
mod windows_tray;
mod workspace;
mod ws;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{ConnectInfo, Extension, Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{any, delete, get, post, put};
use axum::Router;
use serde_json::json;
use tokio::signal;

use routes::ClientMeta;
use state::{build_auth_cookie, AppState};
use util::json_response;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Desktop 的专属子进程不读取 JMux 的服务配置，标准输出只承载官方协议。
    #[cfg(windows)]
    if let Some(status) = codex::desktop::child(&args) {
        std::process::exit(status);
    }
    #[cfg(windows)]
    if args.first().is_some_and(|s| s == "--claude-quota") {
        // 状态栏仅处理本次 stdin，不加载服务环境或凭据。
        if windows_quota::capture(&args).is_err() {
            std::process::exit(1);
        }
        return;
    }
    #[cfg(target_os = "linux")]
    if args.first().is_some_and(|s| s == "--pty-agent") {
        if dedicated::broker(&args).is_err() {
            std::process::exit(1);
        }
        return;
    }
    #[cfg(windows)]
    if args.first().is_some_and(|s| s == "--pty-agent") {
        if args.len() != 1 || windows_sessions::agent::run().is_err() {
            std::process::exit(1);
        }
        return;
    }
    run(args);
}

// PTY agents only poll local fds. Keep them independent of the web runtime.
#[tokio::main]
async fn run(args: Vec<String>) {
    let options = cli::parse_args(&args).options;
    for (flag, key) in [("port", "SERVER_PORT"), ("database-path", "DATABASE_PATH")] {
        if let Some(value) = options.get(flag) {
            std::env::set_var(key, value);
        }
    }
    #[cfg(windows)]
    if let Err(e) = windows_data::verify_env() {
        eprintln!("JMux 配置文件权限校验失败，{e}");
        std::process::exit(1);
    }
    #[cfg(windows)]
    if args.first().is_some_and(|v| v == "tray") {
        windows_tray::capture_environment();
    }
    config::load_env_file();
    config::configure_cli_path();

    #[cfg(windows)]
    let tray = args.first().is_some_and(|v| v == "tray");
    #[cfg(not(windows))]
    let tray = false;
    if !tray && cli::is_cli_command(&args) {
        let code = cli::run(&args).await;
        if code != 0 {
            std::process::exit(code);
        }
        return;
    }

    #[cfg(windows)]
    let _instance = match windows_tray::claim(tray, &args) {
        Ok(Some(lock)) => lock,
        Ok(None) => return,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    if let Err(error) = serve(&args).await {
        #[cfg(windows)]
        if tray {
            windows_tray::unavailable(error).await;
            drop(_instance);
            windows_tray::restart_if_requested();
            return;
        }
        eprintln!("{error}");
        #[cfg(windows)]
        if args.iter().any(|a| a == "--interactive") {
            eprintln!(
                "首次使用请通过开始菜单打开 JMux 或使用 setup --no-service 配置。按回车关闭。"
            );
            let _ = std::io::stdin().read_line(&mut String::new());
        }
        std::process::exit(1);
    }
    #[cfg(windows)]
    if tray {
        drop(_instance);
        windows_tray::restart_if_requested();
    }
}

async fn serve(_args: &[String]) -> Result<(), String> {
    let boot_config = config::require_production_config().map_err(|errors| {
        config::print_config_problems(&errors);
        "配置缺失或无效，请核对访问地址和工作区。".to_owned()
    })?;
    #[cfg(windows)]
    windows_data::prepare(true).map_err(|e| format!("JMux 数据目录校验失败，{e}"))?;
    let db_path = config::database_path();
    if let Some(parent) = db_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Cannot create data directory {}: {e}", parent.display()))?;
    }
    let db = db::Db::open(&db_path)
        .map_err(|e| format!("Cannot open database {}: {e}", db_path.display()))?;
    db.purge_expired(util::now_ms());
    let state = Arc::new(AppState::new(db, boot_config.clone()));

    // The Claude status-line scripts embed this process's runtime path; refresh
    // them at boot in case an upgrade relocated it. A failure only degrades
    // usage capture, never blocks startup (mirrors the original edge behaviour).
    #[cfg(target_os = "linux")]
    status::repair_claude_quota();

    let app = build_router(state.clone());

    let bind = format!("{}:{}", boot_config.bind_host, boot_config.port);
    let listener = tokio::net::TcpListener::bind(&bind)
        .await
        .map_err(|e| format!("Cannot bind {bind}: {e}"))?;
    println!(
        "{} {} listening on http://{}",
        config::PRODUCT_NAME,
        config::RUNNING_VERSION,
        bind
    );

    #[cfg(windows)]
    windows_tray::ready(&state, &bind);
    #[cfg(windows)]
    let desktop = codex::desktop::on_start(&state.codex, _args).await;
    let background = tokio::spawn(background_tasks(state.clone()));
    #[cfg(target_os = "linux")]
    tokio::spawn(push::watch_claude(state.clone()));
    #[cfg(windows)]
    let shutdown = windows_shutdown(state.terminals.clone());
    #[cfg(not(windows))]
    let shutdown = shutdown_signal();
    let server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown);
    let result = server.await;
    background.abort();
    #[cfg(windows)]
    if let Some(desktop) = desktop {
        desktop.on_exit(&state.codex).await;
    }
    result.map_err(|e| format!("Server error: {e}"))
}

#[cfg(windows)]
async fn windows_shutdown(terminals: windows_sessions::Sessions) {
    loop {
        if windows_tray::wait_for_exit().await {
            break;
        }
        if signal::ctrl_c().await.is_err() {
            return;
        }
        let sessions = terminals.clone();
        if tokio::task::spawn_blocking(move || {
            sessions.confirm_exit(|list| {
                eprintln!("退出会结束下列终端及子进程，重启后无法恢复。");
                for title in list {
                    eprintln!("  {title}");
                }
                eprintln!("输入 YES 确认退出，直接回车取消。");
                let mut line = String::new();
                std::io::stdin().read_line(&mut line).is_ok() && line.trim() == "YES"
            })
        })
        .await
        .unwrap_or(false)
        {
            break;
        }
        eprintln!("继续运行。");
    }
    while !terminals.empty() {
        tokio::time::sleep(Duration::from_millis(25)).await
    }
}
#[cfg(not(windows))]
async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut set) = signal::unix::signal(signal::unix::SignalKind::terminate()) {
            set.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = terminate => {} }
}

fn build_router(state: Arc<AppState>) -> Router {
    let public_api = Router::new()
        .route("/health", get(health))
        .route("/health/probe", get(health_probe));

    let auth_api = Router::new()
        .route("/status", get(routes::auth::status))
        .route("/pair/verify", get(routes::auth::pair_verify))
        .route(
            "/passkey/register/options",
            post(routes::auth::register_options),
        )
        .route(
            "/passkey/register/verify",
            post(routes::auth::register_verify),
        )
        .route("/passkey/login/options", post(routes::auth::login_options))
        .route("/passkey/login/verify", post(routes::auth::login_verify))
        .route("/login", any(routes::auth::legacy_removed))
        .route("/register", any(routes::auth::legacy_removed))
        .route("/devices", get(routes::auth::list_devices))
        .route("/devices/{id}", delete(routes::auth::delete_device))
        .route("/user", get(routes::auth::current_user))
        .route("/logout", post(routes::auth::logout));

    let jmux_api = Router::new()
        .route("/capabilities", get(capabilities::status))
        .route("/diagnostics", post(routes::diagnostics::ingest))
        .route("/codex-tasks", get(routes::codex_tasks::list_tasks))
        .route("/codex-tasks/catalog", get(routes::codex_tasks::catalog))
        .route(
            "/codex-tasks/{id}/archived",
            post(routes::codex_tasks::manage_archived),
        )
        .route("/codex-tasks/{id}", get(routes::codex_tasks::task_detail))
        .route(
            "/codex-tasks/{id}/terminal",
            post(routes::codex_tasks::task_terminal),
        )
        .route("/claude/archive", put(routes::phone::archive_claude))
        .route(
            "/codex-tasks/{id}/release",
            post(routes::codex_tasks::release_view),
        )
        .route(
            "/codex-tasks/{id}/history",
            get(routes::codex_tasks::task_history),
        )
        .route(
            "/codex-tasks/{id}/skills",
            get(routes::codex_tasks::task_skills),
        )
        .route(
            "/codex-tasks/{id}/models",
            get(routes::codex_tasks::task_models),
        )
        .route(
            "/codex-tasks/{id}/goal",
            get(routes::codex_tasks::task_goal),
        )
        .route(
            "/codex-tasks/{id}/item-image",
            get(routes::codex_tasks::task_item_image),
        )
        .route(
            "/codex-tasks/{id}/files",
            post(routes::codex_tasks::task_files),
        )
        .route(
            "/codex-tasks/{id}/file",
            post(routes::codex_tasks::task_file),
        )
        .route(
            "/codex-tasks/{id}/messages",
            post(routes::codex_tasks::task_message)
                .layer(axum::extract::DefaultBodyLimit::max(25 * 1024 * 1024)),
        )
        .route(
            "/codex-tasks/{id}/commands",
            post(routes::codex_tasks::task_command),
        )
        .route(
            "/codex-tasks/{id}/interrupt",
            post(routes::codex_tasks::task_interrupt),
        )
        .route(
            "/codex-tasks/{id}/prompts/{prompt}",
            post(routes::codex_tasks::task_prompt),
        )
        .route("/status", get(routes::status::server_status))
        .route(
            "/status/claude-quota",
            get(routes::status::claude_quota).put(routes::status::update_claude_quota),
        )
        .route("/sessions", get(routes::phone::list_sessions))
        .route("/sessions/{id}/detail", get(routes::phone::session_detail))
        .route(
            "/sessions/{id}/tool-images/{toolId}/{index}",
            get(routes::phone::tool_image),
        )
        .route(
            "/sessions/{id}/message-images/{messageId}/{index}",
            get(routes::phone::message_image),
        )
        .route("/sessions/{id}/files", post(routes::phone::workspace_files))
        .route("/sessions/{id}/skills", get(routes::phone::session_skills))
        .route("/sessions/{id}/send", post(routes::phone::session_send))
        .route("/sessions/{id}/model", post(routes::phone::session_model))
        .route("/sessions/{id}/prompt", post(routes::phone::session_prompt))
        .route(
            "/sessions/{id}/prompt/custom",
            post(routes::phone::session_prompt_custom),
        )
        .route("/sessions/{id}/input", post(routes::phone::session_input))
        .route("/sessions/{id}/alias", put(routes::phone::session_alias))
        .route("/sessions/{id}/close", post(routes::phone::session_close))
        .route("/claude/models", get(routes::phone::claude_models));

    #[cfg(windows)]
    let jmux_api = jmux_api
        .route("/codex-remote", get(codex::remote::workspaces))
        .route(
            "/codex-remote/{workspace}/directories",
            get(codex::remote::directories),
        )
        .route(
            "/codex-remote/{workspace}/models",
            get(codex::remote::models),
        )
        .route(
            "/codex-remote/{workspace}/start",
            post(codex::remote::start).layer(axum::extract::DefaultBodyLimit::max(128 * 1024)),
        )
        .route(
            "/codex-remote/summary/{workspace}",
            get(codex::remote::summary),
        )
        .route(
            "/codex-remote/{workspace}/{thread}/{resource}",
            get(codex::remote::resource)
                .post(codex::remote::resource)
                .layer(axum::extract::DefaultBodyLimit::max(25 * 1024 * 1024)),
        )
        .route(
            "/codex-remote/{workspace}/{thread}/prompts/{prompt}",
            post(codex::remote::prompt),
        )
        .route("/codex-remote/{workspace}", get(codex::remote::threads))
        .route(
            "/codex-remote/{workspace}/{thread}",
            get(codex::remote::history),
        )
        .route(
            "/codex-remote/{workspace}/{thread}/control",
            post(codex::remote::control).layer(axum::extract::DefaultBodyLimit::max(128 * 1024)),
        );

    let settings_api = Router::new()
        .route("/access", get(routes::settings::access))
        .route(
            "/locale",
            get(routes::settings::get_locale).put(routes::settings::put_locale),
        )
        .route(
            "/notification-preferences",
            get(routes::settings::get_notification_preferences)
                .put(routes::settings::put_notification_preferences),
        )
        .route(
            "/completion-notifications/status",
            post(routes::settings::completion_notification_status),
        )
        .route(
            "/completion-notifications",
            put(routes::settings::put_completion_notification),
        )
        .route(
            "/push/vapid-public-key",
            get(routes::settings::vapid_public_key),
        )
        .route("/push/subscribe", post(routes::settings::push_subscribe))
        .route("/push/register", post(routes::settings::push_register))
        .route(
            "/push/unsubscribe",
            post(routes::settings::push_unsubscribe),
        )
        .route("/push/test", post(routes::settings::push_test))
        .route("/push/test/{id}", post(routes::settings::push_test_path));

    let providers_api = Router::new()
        .route(
            "/initial/{kind}",
            post(routes::providers::initial_suggestions),
        )
        .route("/models", get(routes::providers::models))
        .route(
            "/dedicated",
            get(routes::providers::list).post(routes::providers::spawn_external),
        )
        .route(
            "/dedicated/{id}/history",
            get(routes::providers::dedicated_history),
        )
        .route(
            "/dedicated/{id}/goal",
            post(routes::providers::dedicated_goal),
        )
        .route(
            "/dedicated/{id}/skills",
            get(routes::providers::dedicated_skills),
        )
        .route(
            "/dedicated/{id}/files",
            post(routes::providers::dedicated_files),
        )
        .route(
            "/dedicated/{id}/attachments",
            post(routes::providers::dedicated_attachments)
                .layer(axum::extract::DefaultBodyLimit::max(25 * 1024 * 1024)),
        )
        .route(
            "/dedicated/{id}/{kind}/{message}/{index}",
            get(routes::providers::dedicated_image),
        )
        .route(
            "/fs/dir-suggestions",
            get(routes::providers::dir_suggestions),
        );

    Router::new()
        .merge(public_api)
        .nest("/api/auth", auth_api)
        .nest("/api/jmux", jmux_api)
        .nest("/api/settings", settings_api)
        .nest("/api/providers", providers_api)
        .route(
            "/api/jmux/downloads/{ticket}/{name}",
            get(workspace::download),
        )
        .route("/ws", get(ws::event_stream))
        .route("/shell", get(ws::shell))
        .route("/api/system/{*rest}", any(removed_route))
        .route("/api/system", any(removed_route))
        .route("/api/fleet/{*rest}", any(removed_route))
        .route("/api/fleet", any(removed_route))
        .merge(static_routes())
        .fallback(spa_fallback)
        // axum applies layers outermost-first in reverse add order. client_meta
        // is added LAST so it runs FIRST and injects ClientMeta before the
        // transport guard and session_slide extract it. Otherwise those
        // extractors fail with 500 on every real request.
        //
        // Execution order (outermost first): client_meta -> no_store ->
        // origin_guard -> transport_guard -> session_slide. no_store runs
        // BEFORE origin_guard so an origin-rejected 403 still carries the
        // no-store header, matching the original edge chain where the
        // Cache-Control middleware precedes the strict Origin guard.
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            capabilities::guard,
        ))
        .layer(middleware::from_fn_with_state(state.clone(), session_slide))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            transport_guard,
        ))
        .layer(middleware::from_fn_with_state(state.clone(), origin_guard))
        .layer(middleware::from_fn(no_store))
        .layer(middleware::from_fn_with_state(state.clone(), client_meta))
        .with_state(state)
}

/// Mirrors the original `authenticateToken` sliding-session side effect: when a
/// request carries the auth cookie, the session is valid, and it is past half
/// its lifetime, issue a fresh cookie so an active user is not logged out.
///
/// This middleware never rejects a request — authentication/401 stays in each
/// handler's `require_auth`, so no status-code behaviour changes. Bearer tokens
/// are deliberately excluded, matching the original `cookieToken === token`
/// guard (continuing to extend a cookie on a Bearer-only request would be wrong).
async fn session_slide(
    State(state): State<Arc<AppState>>,
    Extension(meta): Extension<ClientMeta>,
    request: Request,
    next: Next,
) -> Response {
    #[cfg(windows)]
    if state.paused() && request.uri().path() != "/health" {
        return errors::AppError::new(503, "PHONE_PAUSED", "本机已暂停手机访问。").into_response();
    }
    let headers = request.headers().clone();
    let mut response = next.run(request).await;
    // Login and logout own their Set-Cookie. Never replace a deletion with a renewal.
    if response.headers().contains_key(header::SET_COOKIE) || !response.status().is_success() {
        return response;
    }
    let refresh = auth::get_request_token(&headers).and_then(|token| {
        let session = auth::get_authenticated_session(&state, &token)?;
        auth::maybe_slide_cookie(&state, &headers, &session, &token)
    });
    if let Some(new_token) = refresh {
        let trust = state.proxy_trust();
        let cookie = build_auth_cookie(
            &new_token,
            state.session_max_age_seconds(),
            meta.remote_address.as_deref(),
            &headers,
            &trust,
        );
        if let Ok(value) = HeaderValue::from_str(&cookie) {
            response.headers_mut().insert(header::SET_COOKIE, value);
        }
    }
    response
}

async fn client_meta(
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    mut request: Request,
    next: Next,
) -> Response {
    request.extensions_mut().insert(ClientMeta {
        remote_address: Some(addr.ip().to_string()),
    });
    next.run(request).await
}

async fn no_store(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn transport_guard(
    State(state): State<Arc<AppState>>,
    Extension(meta): Extension<ClientMeta>,
    request: Request,
    next: Next,
) -> Response {
    // HSTS is set before the transport verdict, matching the original edge
    // guard: even a rejected misdirected request still teaches the browser
    // to use HTTPS. Only an explicitly configured https origin enables it.
    let configured_origin = state.public_origin_for_guard();
    let hsts = configured_origin
        .as_deref()
        .filter(|o| o.starts_with("https://"))
        .map(|_| security::HSTS_HEADER_VALUE);

    let trust = state.proxy_trust();
    let remote = meta.remote_address.as_deref();
    let mut response = if security::should_drop_peer(&state.boot_config, remote) {
        StatusCode::FORBIDDEN.into_response()
    } else {
        let origin = configured_origin.unwrap_or_else(|| "https://localhost".to_string());
        match security::check_transport(remote, request.headers(), &origin, &trust) {
            Err(error) => json_response(error.status, &json!({ "error": error.message })),
            Ok(()) => next.run(request).await,
        }
    };
    if let Some(value) = hsts {
        if let Ok(parsed) = HeaderValue::from_str(value) {
            response
                .headers_mut()
                .insert("strict-transport-security", parsed);
        }
    }
    response
}

async fn origin_guard(
    State(state): State<Arc<AppState>>,
    request: Request,
    next: Next,
) -> Response {
    let origin = state.public_origin_for_guard();
    if let Err(message) =
        security::check_http_origin(request.method(), request.headers(), origin.as_deref())
    {
        return json_response(StatusCode::FORBIDDEN, &json!({ "error": message }));
    }
    next.run(request).await
}

async fn health(State(state): State<Arc<AppState>>) -> Response {
    json_response(
        StatusCode::OK,
        &json!({
            "status": "ok",
            "product": config::PRODUCT_TOKEN,
            "protocolVersion": config::PROTOCOL_VERSION,
            "timestamp": util::now_ms(),
            "version": config::RUNNING_VERSION,
            "bootId": state.boot_id,
        }),
    )
}

async fn health_probe(
    State(state): State<Arc<AppState>>,
    axum::extract::ConnectInfo(addr): ConnectInfo<SocketAddr>,
    request: Request,
) -> Response {
    let trust = state.proxy_trust();
    let remote = Some(addr.ip().to_string());
    let (ip, source) =
        security::resolve_client_address(remote.as_deref(), request.headers(), &trust);
    let forwarded = request
        .headers()
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    json_response(
        StatusCode::OK,
        &json!({
            "product": config::PRODUCT_TOKEN,
            "bootId": state.boot_id,
            "clientIp": ip,
            "clientIpSource": source,
            "forwardedProto": forwarded,
        }),
    )
}

async fn removed_route() -> Response {
    json_response(
        StatusCode::GONE,
        &json!({ "error": "This API namespace has been removed.", "code": "GONE" }),
    )
}

include!(concat!(env!("OUT_DIR"), "/ui.rs"));

fn asset_revision() -> &'static str {
    REVISION
}

fn static_routes() -> Router<Arc<AppState>> {
    FILES
        .iter()
        .fold(Router::new(), |router, &(path, mime, data)| {
            router.route(
                path,
                get(move || async move {
                    let mut response = util::bytes_response(StatusCode::OK, mime, data.to_vec());
                    response
                        .headers_mut()
                        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                    response
                }),
            )
        })
}

async fn spa_fallback(uri: axum::http::Uri) -> Response {
    let path = uri.path();
    if path == "/api" || path.starts_with("/api/") {
        return json_response(
            StatusCode::NOT_FOUND,
            &json!({
                "success": false,
                "error": {
                    "code": "NOT_FOUND",
                    "message": format!("Unknown API route: GET {}", path),
                }
            }),
        );
    }
    if matches!(path, "/input-check" | "/input-check/") {
        return Redirect::permanent("/input-check/index.html").into_response();
    }
    let last = path.rsplit('/').next().unwrap_or("");
    if (path != "/index.html" && last.contains('.'))
        || ["/assets/", "/core/", "/vendor/", "/input-check/"]
            .iter()
            .any(|p| path.starts_with(p))
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let html = include_str!("../web/dist/index.html");
    util::text_response(StatusCode::OK, "text/html; charset=utf-8", html.to_string())
}

async fn background_tasks(state: Arc<AppState>) {
    let mut ticker = tokio::time::interval(Duration::from_secs(60 * 60));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        ticker.tick().await;
        #[cfg(any(windows, target_os = "linux"))]
        crate::uploads::cleanup();
        state.db.purge_expired(util::now_ms());
        state.db.prune_viewport_events(7 * 24 * 60 * 60 * 1000);
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    mod windows_shell_test {
        include!("windows_shell_test.rs");
    }
    use super::*;
    use crate::config::{ClientIpHeader, DeploymentConfig};
    use axum::body::{to_bytes, Body};
    use axum::http::Request;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::atomic::{AtomicU64, Ordering};
    use tower::ServiceExt;

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    pub(crate) fn test_state() -> (Arc<AppState>, std::path::PathBuf) {
        // Unique per test even when they run concurrently — now_ms() can collide.
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "jmux-test-{}-{}-{}",
            std::process::id(),
            util::now_ms(),
            seq
        ));
        let db_path = dir.join("jmux.db");
        let db = db::Db::open(&db_path).expect("open test db");
        let boot_config = DeploymentConfig {
            public_origin: None,
            bind_host: "127.0.0.1".to_string(),
            port: 3001,
            trusted_proxies: vec![],
            client_ip_header: ClientIpHeader::None,
            proxy_hops: 1,
        };
        let mut state = AppState::new(db, boot_config);
        state.codex.socket_path = dir.join("control.sock");
        (Arc::new(state), dir)
    }

    fn request(method: &str, uri: &str) -> Request<Body> {
        Request::builder()
            .method(method)
            .uri(uri)
            .header("host", "127.0.0.1")
            .body(Body::empty())
            .unwrap()
    }

    /// Sends a request through the FULL middleware stack. ConnectInfo is what
    /// `into_make_service_with_connect_info` injects in production; we set it
    /// manually so `client_meta` can attribute an address.
    async fn call(app: &Router, req: Request<Body>) -> (StatusCode, String) {
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 12345);
        let mut req = req;
        req.extensions_mut().insert(ConnectInfo(addr));
        let resp = app.clone().oneshot(req).await.expect("router service call");
        let status = resp.status();
        let body = to_bytes(resp.into_body(), 1024 * 1024)
            .await
            .expect("read body");
        (status, String::from_utf8_lossy(&body).to_string())
    }

    #[tokio::test]
    async fn stale_build_cannot_save_preferences() {
        let (mut state, dir) = test_state();
        let origin = "https://test.example.com";
        Arc::get_mut(&mut state).unwrap().boot_config.public_origin = Some(origin.into());
        let token = auth::generate_token(&state, &state.db.ensure_owner_user(), None);
        let app = build_router(state.clone());
        for (boot, assets) in [
            ("old", asset_revision()),
            (&*state.boot_id, "old"),
            (&*state.boot_id, asset_revision()),
        ] {
            let mut req = request("PUT", "/api/settings/locale");
            for (key, val) in [
                ("origin", origin),
                ("x-jmux-boot", boot),
                ("x-jmux-assets", assets),
                ("x-jmux-protocol", "2"),
            ] {
                req.headers_mut().insert(key, val.parse().unwrap());
            }
            req.headers_mut()
                .insert("cookie", format!("jmux_auth={token}").parse().unwrap());
            *req.body_mut() = Body::from(r#"{"locale":"en"}"#);
            let (code, body) = call(&app, req).await;
            if boot == "old" || assets == "old" {
                assert_eq!(code, 409);
            } else {
                assert!(code.is_success(), "{body}");
            }
        }
        drop((app, state));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn legacy_commands_do_not_reach_handlers() {
        let (mut state, dir) = test_state();
        let origin = "https://test.example.com";
        Arc::get_mut(&mut state).unwrap().boot_config.public_origin = Some(origin.into());
        let owner = state.db.ensure_owner_user();
        let token = auth::generate_token(&state, &owner, None);
        let app = build_router(state);
        for path in [
            "jmux/codex-tasks/t/terminal",
            "jmux/codex-tasks/t/messages",
            "jmux/codex-tasks/t/interrupt",
            "jmux/codex-tasks/t/commands",
            "jmux/codex-tasks/t/prompts/p",
            "jmux/sessions/s/prompt/custom",
            "jmux/sessions/s/input",
            "jmux/sessions/s/send",
            "jmux/sessions/s/close",
            "providers/dedicated",
        ] {
            let mut req = request("POST", &format!("/api/{path}"));
            req.headers_mut().insert("origin", origin.parse().unwrap());
            req.headers_mut()
                .insert("cookie", format!("jmux_auth={token}").parse().unwrap());
            let (status, body) = call(&app, req).await;
            assert_eq!(status, 403, "{path} {body}");
            assert!(body.contains("CONTROL_DISABLED"), "{body}");
        }
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_account_contract() {
        if std::env::var_os("JMUX_TEST_ACCOUNT").is_none() {
            let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
            std::fs::create_dir(&root).unwrap();
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "tests::windows_account_contract"])
                .env("JMUX_TEST_ACCOUNT", "1")
                .env("JMUX_DATA_DIR", &root)
                .env("CLAUDE_CONFIG_DIR", &root)
                .env("CODEX_HOME", &root)
                .env_remove("JMUX_WORKSPACE_HOME")
                .env_remove("JMUX_WORKSPACE_ROOTS")
                .env_remove("JMUX_WORKSPACE_DRIVES")
                .env("JMUX_WORKSPACE_MODE", "account")
                .env("JMUX_TERMINAL_WRITE", "1")
                .env("JMUX_READ_ONLY", "0")
                .env("PUBLIC_ORIGIN", "https://jmux.test")
                .env("RP_ID", "jmux.test")
                .status()
                .unwrap();
            std::fs::remove_dir_all(root).unwrap();
            assert!(result.success());
            return;
        }
        assert!(config::require_production_config().is_ok());
        let (state, dir) = test_state();
        let owner = state.db.ensure_owner_user();
        let outsider = state
            .db
            .create_user("other", "disabled:passkey-only")
            .unwrap();
        assert!(!capabilities::can_read_tasks(&state, outsider.id));
        let other = auth::generate_token(&state, &outsider, None);
        assert!(workspace::windows::open_thread(dir.to_str().unwrap()).is_none());
        let token = auth::generate_token(&state, &owner, None);
        let app = build_router(state);
        let path = "/api/jmux/capabilities";
        assert_eq!(call(&app, request("GET", path)).await.0, 401);
        let authenticated = |path| {
            let mut req = request("GET", path);
            req.headers_mut()
                .insert("cookie", format!("jmux_auth={token}").parse().unwrap());
            req.headers_mut()
                .insert("origin", "https://jmux.test".parse().unwrap());
            req
        };
        let (status, body) = call(&app, authenticated(path)).await;
        assert_eq!(status, 200, "{body}");
        let data: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(data["capabilities"]["workspaceMode"], "account");
        assert_eq!(data["capabilities"]["taskRead"], true);
        assert_ne!(data["codexTransport"], "disabled");
        let (status, body) = call(
            &app,
            authenticated("/api/providers/fs/dir-suggestions?prefix=~"),
        )
        .await;
        assert_eq!(status, 409, "{body}");
        assert!(body.contains("WORKSPACE_CLIENT_UPDATE"));
        let (status, body) = call(
            &app,
            authenticated("/api/providers/fs/dir-suggestions?view=drives"),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let drives: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(!drives["data"]["drives"].as_array().unwrap().is_empty());
        assert_eq!(drives["data"]["roots"], serde_json::json!([]));
        let mut denied = authenticated("/api/providers/fs/dir-suggestions?view=drives");
        denied
            .headers_mut()
            .insert("cookie", format!("jmux_auth={other}").parse().unwrap());
        assert_eq!(call(&app, denied).await.0, 403);
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_contract() {
        if std::env::var_os("JMUX_TEST_WINDOWS_CONTRACT").is_none() {
            let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
            std::fs::create_dir(&root).unwrap();
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "tests::windows_contract"])
                .env("JMUX_TEST_WINDOWS_CONTRACT", "1")
                .env("JMUX_DATA_DIR", &root)
                .env("CLAUDE_CONFIG_DIR", &root)
                .env("CODEX_HOME", &root)
                .status()
                .unwrap();
            std::fs::remove_dir_all(root).unwrap();
            assert!(result.success());
            return;
        }
        let (state, dir) = test_state();
        let token = auth::generate_token(&state, &state.db.ensure_owner_user(), None);
        let app = build_router(state);
        for (method, path, expected) in [
            ("GET", "/api/jmux/capabilities", 200),
            ("GET", "/api/jmux/status", 200),
            ("GET", "/api/providers/dedicated", 200),
            ("GET", "/api/jmux/codex-tasks", 403),
            ("GET", "/api/jmux/sessions", 403),
            ("GET", "/api/jmux/status/claude-quota", 200),
            ("GET", "/api/providers/dedicated/test/history", 403),
            ("POST", "/api/providers/dedicated/test/files", 403),
            ("POST", "/api/providers/dedicated/test/goal", 403),
            ("POST", "/api/providers/dedicated/test/attachments", 403),
        ] {
            let mut req = request(method, path);
            req.headers_mut()
                .insert("cookie", format!("jmux_auth={token}").parse().unwrap());
            req.headers_mut()
                .insert("origin", "http://127.0.0.1".parse().unwrap());
            let (status, body) = call(&app, req).await;
            assert_eq!(status, expected, "{path} {body}");
            let v: serde_json::Value = serde_json::from_str(&body).unwrap();
            if path.ends_with("capabilities") {
                assert_eq!(v["platform"], "windows");
                assert_eq!(v["capabilities"]["quota"], true);
                assert_eq!(v["codexTransport"], "disabled");
                for flag in [
                    "taskRead",
                    "taskTerminal",
                    "taskModels",
                    "taskGoal",
                    "taskArchive",
                    "mirrorRead",
                    "notifications",
                    "fileRead",
                    "codexControl",
                    "tmuxDiscovery",
                    "terminalRecovery",
                    "claudeChat",
                    "taskWrite",
                    "approval",
                    "upload",
                ] {
                    assert_eq!(v["capabilities"][flag], false);
                }
            } else if path == "/api/jmux/status" {
                assert_eq!(v["system"]["environment"], "Windows x64");
                assert!(v["system"]["memory"]["totalBytes"].as_u64().unwrap() > 0);
                assert_eq!(v["terminals"]["limit"], 16);
                assert_eq!(v["quotas"]["codex"]["state"], "disabled");
                assert!(v["quotas"]["claude"]["capture"].is_string());
            } else if path.ends_with("/claude-quota") {
                assert!(v["claude"]["capture"].is_string());
            } else if expected == 403 {
                assert_eq!(v["code"], "CONTROL_DISABLED")
            } else {
                assert_eq!(v["active"], 0)
            }
        }
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn embedded_asset_contract() {
        let (state, dir) = test_state();
        let app = build_router(state);
        for &(path, mime, data) in FILES {
            let mut req = request("GET", path);
            req.extensions_mut()
                .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 12345))));
            let resp = app.clone().oneshot(req).await.unwrap();
            assert_eq!(resp.status(), StatusCode::OK, "{path}");
            assert_eq!(resp.headers()[header::CONTENT_TYPE], mime, "{path}");
            let body = to_bytes(resp.into_body(), data.len()).await.unwrap();
            assert!(body.as_ref() == data, "{path}");
        }
        assert_eq!(
            call(&app, request("GET", "/")).await,
            call(&app, request("GET", "/index.html")).await
        );
        for path in ["/assets/missing", "/missing.js", "/input-check/missing"] {
            assert_eq!(
                call(&app, request("GET", path)).await.0,
                StatusCode::NOT_FOUND
            );
        }
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn health_passes_full_middleware_stack() {
        let (state, dir) = test_state();
        let app = build_router(state);
        let (status, body) = call(&app, request("GET", "/health")).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "GET /health must be 200, got {status}: {body}"
        );
        let value: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(value["status"], "ok");
        assert_eq!(value["product"], config::PRODUCT_TOKEN);
        assert_eq!(value["protocolVersion"], config::PROTOCOL_VERSION);
        assert!(value.get("timestamp").is_some());
        assert!(value.get("bootId").is_some());
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn health_probe_returns_client_attribution() {
        let (state, dir) = test_state();
        let app = build_router(state);
        let (status, body) = call(&app, request("GET", "/health/probe")).await;
        assert_eq!(status, StatusCode::OK, "probe body: {body}");
        let value: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(value["product"], config::PRODUCT_TOKEN);
        assert!(value.get("clientIp").is_some());
        assert!(value.get("clientIpSource").is_some());
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn protected_api_without_auth_is_401_not_500() {
        let (state, dir) = test_state();
        let app = build_router(state);
        let (status, body) = call(&app, request("GET", "/api/jmux/sessions")).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "missing auth must be 401 (a 500 here means the middleware extension chain is broken): {body}"
        );
        assert!(body.contains("Authentication required"), "body: {body}");
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn unknown_api_route_is_404() {
        let (state, dir) = test_state();
        let app = build_router(state);
        let (status, body) = call(&app, request("GET", "/api/does-not-exist")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "body: {body}");
        let value: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(value["error"]["code"], "NOT_FOUND");
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn removed_namespace_is_410() {
        let (state, dir) = test_state();
        let app = build_router(state);
        let (status, _) = call(&app, request("GET", "/api/system/anything")).await;
        assert_eq!(status, StatusCode::GONE);
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn spa_fallback_for_client_routes() {
        let (state, dir) = test_state();
        let app = build_router(state);
        let (status, body) = call(&app, request("GET", "/#/status")).await;
        assert_eq!(status, StatusCode::OK, "SPA route must serve index: {body}");
        assert!(
            body.contains("<html") || body.contains("<!DOCTYPE"),
            "body: {body}"
        );
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn service_worker_has_no_store_and_version() {
        let (state, dir) = test_state();
        let app = build_router(state);
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 12345);
        let mut req = request("GET", "/sw.js");
        req.extensions_mut().insert(ConnectInfo(addr));
        let resp = app.oneshot(req).await.expect("router service call");
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-store"
        );
        let body = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
        let text = String::from_utf8_lossy(&body);
        assert!(
            !text.contains("__JMUX_RUNNING_VERSION__"),
            "version placeholder must be replaced"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn no_store_on_all_responses() {
        let (state, dir) = test_state();
        let app = build_router(state);
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 12345);
        let mut req = request("GET", "/health");
        req.extensions_mut().insert(ConnectInfo(addr));
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(
            resp.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-store"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn sliding_cookie_respects_bearer_and_logout() {
        let (mut state, dir) = test_state();
        let origin = "https://test.example.com";
        Arc::get_mut(&mut state).unwrap().boot_config.public_origin = Some(origin.into());
        let owner = state.db.ensure_owner_user();
        let token = jwt::sign_token(
            owner.id,
            &owner.username,
            None,
            state.db.get_token_version(owner.id),
            60,
            &state.jwt_secret,
        );
        let app = build_router(state);
        for (method, path, bearer, expected) in [
            ("GET", "/api/auth/user", false, 200),
            ("GET", "/api/auth/user", true, 401),
            ("POST", "/api/auth/logout", false, 200),
            ("GET", "/api/auth/user", false, 401),
        ] {
            let mut req = request(method, path);
            req.extensions_mut()
                .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 1234))));
            req.headers_mut().insert("origin", origin.parse().unwrap());
            req.headers_mut()
                .insert("cookie", format!("jmux_auth={token}").parse().unwrap());
            if bearer {
                req.headers_mut()
                    .insert("authorization", "Bearer invalid".parse().unwrap());
            }
            let res = app.clone().oneshot(req).await.unwrap();
            assert_eq!(res.status(), expected);
            assert_eq!(
                res.headers()["strict-transport-security"],
                "max-age=31536000"
            );
            if expected == 401 {
                assert!(!res.headers().contains_key("set-cookie"));
            } else {
                let cookie = res.headers()["set-cookie"].to_str().unwrap();
                assert!(cookie.starts_with("jmux_auth="));
                assert_eq!(cookie.contains("Max-Age=0"), method == "POST");
            }
        }
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn repeated_socket_release() {
        use futures_util::StreamExt;
        use tokio_tungstenite::{connect_async, tungstenite::client::IntoClientRequest};
        let (state, dir) = test_state();
        let user = state.db.ensure_owner_user();
        let token = auth::generate_token(&state, &user, None);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = build_router(state.clone()).into_make_service_with_connect_info::<SocketAddr>();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        for _ in 0..100 {
            let mut req = format!("ws://{addr}/ws").into_client_request().unwrap();
            req.headers_mut()
                .insert("origin", format!("http://{addr}").parse().unwrap());
            req.headers_mut()
                .insert("cookie", format!("jmux_auth={token}").parse().unwrap());
            let (mut ws, _) = connect_async(req).await.unwrap();
            assert!(ws
                .next()
                .await
                .unwrap()
                .unwrap()
                .to_text()
                .unwrap()
                .contains("server_hello"));
            assert_eq!(state.events.receiver_count(), 1);
            ws.close(None).await.unwrap();
            drop(ws);
            tokio::time::timeout(Duration::from_secs(2), async {
                while state.events.receiver_count() != 0 || state.connections.active() != 0 {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
        }
        server.abort();
        let _ = server.await;
        drop(state);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn device_revocation_cancels_both_sockets() {
        use futures_util::StreamExt;
        use tokio_tungstenite::{connect_async, tungstenite::client::IntoClientRequest};
        let (state, dir) = test_state();
        let user = state.db.ensure_owner_user();
        let issue = |id: &str| {
            let (code, _, _) = state.db.create_pairing_token(60000);
            state
                .db
                .consume_pairing_token_and_create_credential(&code, id, b"fixture", 0, id, &[])
                .unwrap();
            auth::generate_token(&state, &user, Some(id.into()))
        };
        let a = issue("device-one");
        let b = issue("device-two");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let router = build_router(state.clone());
        let app = router
            .clone()
            .into_make_service_with_connect_info::<SocketAddr>();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let mut sockets = vec![];
        for path in ["ws", "shell"] {
            let mut req = format!("ws://{addr}/{path}").into_client_request().unwrap();
            req.headers_mut()
                .insert("origin", format!("http://{addr}").parse().unwrap());
            req.headers_mut()
                .insert("cookie", format!("jmux_auth={a}").parse().unwrap());
            sockets.push(connect_async(req).await.unwrap().0);
        }
        assert!(sockets[0]
            .next()
            .await
            .unwrap()
            .unwrap()
            .to_text()
            .unwrap()
            .contains("server_hello"));
        let mut req = request("DELETE", "/api/auth/devices/device-one");
        req.headers_mut()
            .insert("origin", "http://127.0.0.1".parse().unwrap());
        req.headers_mut()
            .insert("cookie", format!("jmux_auth={b}").parse().unwrap());
        let (status, body) = call(&router, req).await;
        assert_eq!(status, 200, "{body}");
        for _ in 0..100 {
            state.broadcast_event(json!({"type":"after-revocation"}));
        }
        for mut socket in sockets {
            if let Some(Ok(msg)) = tokio::time::timeout(Duration::from_secs(2), socket.next())
                .await
                .unwrap()
            {
                assert!(msg.is_close());
            }
        }
        assert!(auth::get_authenticated_session(&state, &a).is_none());
        assert!(auth::get_authenticated_session(&state, &b).is_some());
        server.abort();
        let _ = server.await;
        drop((router, state));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn websocket_upgrades_fail_closed() {
        use tokio_tungstenite::{
            connect_async,
            tungstenite::{client::IntoClientRequest, Error},
        };
        let (state, dir) = test_state();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = build_router(state).into_make_service_with_connect_info::<SocketAddr>();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        for path in ["ws", "shell"] {
            for (origin, expected) in [
                (format!("http://{addr}"), 401),
                ("https://other.invalid".into(), 403),
            ] {
                let mut req = format!("ws://{addr}/{path}").into_client_request().unwrap();
                req.headers_mut().insert("origin", origin.parse().unwrap());
                match connect_async(req).await {
                    Err(Error::Http(resp)) => assert_eq!(resp.status(), expected),
                    _ => panic!("unexpected handshake result for {path}"),
                }
            }
        }
        server.abort();
        let _ = server.await;
        std::fs::remove_dir_all(dir).unwrap();
    }
}
