// SPDX-License-Identifier: MIT
//! WebSocket endpoints: the auth event stream (`/ws`) and the interactive
//! tmux shell bridge (`/shell`).
//!
//! Both endpoints validate the upgrade Origin and the Passkey session before
//! handing the socket to Tokio. Subscriptions are held only in memory; after a
//! reconnect the client is expected to refetch state over HTTP.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::extract::{Extension, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio::time::{interval, MissedTickBehavior};

use crate::auth;
use crate::routes::ClientMeta;
use crate::security::check_ws_upgrade;
use crate::state::AppState;
use crate::tmux;
use crate::util::now_ms;

const PING_SECS: u64 = 25;
const AUTH_CHECK_SECS: u64 = 5;
const INIT_TIMEOUT_SECS: u64 = 10;

fn text_frame(value: &Value) -> Message {
    Message::Text(Utf8Bytes::from(value.to_string()))
}

fn close_frame(code: u16, reason: &str) -> Message {
    Message::Close(Some(CloseFrame {
        code,
        reason: Utf8Bytes::from(reason.to_string()),
    }))
}

fn authenticate_upgrade(
    state: &AppState,
    meta: &ClientMeta,
    headers: &HeaderMap,
) -> Result<String, (StatusCode, String)> {
    if let Err(message) = check_ws_upgrade(
        meta.remote_address.as_deref(),
        headers,
        state.public_origin_for_guard().as_deref(),
        &state.proxy_trust(),
    ) {
        return Err((StatusCode::FORBIDDEN, message));
    }
    let Some(token) = auth::get_request_token(headers) else {
        return Err((
            StatusCode::UNAUTHORIZED,
            "Authentication required. Sign in with Passkey.".into(),
        ));
    };
    let Some(_) = auth::get_authenticated_session(state, &token) else {
        return Err((
            StatusCode::UNAUTHORIZED,
            "Invalid or expired Passkey session.".into(),
        ));
    };
    Ok(token)
}

struct Sender {
    sink: futures_util::stream::SplitSink<WebSocket, Message>,
    state: Arc<AppState>,
    token: String,
}
impl Sender {
    async fn send(&mut self, frame: Message) -> Result<(), ()> {
        self.send_checked(frame, None).await
    }
    async fn send_checked(
        &mut self,
        frame: Message,
        sub: Option<&crate::codex::events::Subscription>,
    ) -> Result<(), ()> {
        self.send_if(frame, || sub.is_none_or(|s| s.valid())).await
    }
    async fn send_if(&mut self, frame: Message, valid: impl FnOnce() -> bool) -> Result<(), ()> {
        use futures_util::Sink;
        use std::pin::Pin;
        if matches!(&frame, Message::Text(s) if s.len() > crate::connections::FRAME) {
            return Err(());
        }
        tokio::time::timeout(Duration::from_secs(3), async {
            std::future::poll_fn(|cx| Pin::new(&mut self.sink).poll_ready(cx))
                .await
                .map_err(|_| ())?;
            {
                let _guard = self.state.connections.admission.read().unwrap();
                if !matches!(frame, Message::Close(_))
                    && auth::get_authenticated_session(&self.state, &self.token).is_none()
                {
                    return Err(());
                }
                if !valid() {
                    return Err(());
                }
                Pin::new(&mut self.sink).start_send(frame).map_err(|_| ())?;
            }
            self.sink.flush().await.map_err(|_| ())
        })
        .await
        .map_err(|_| ())?
    }
}

fn upgrade(state: Arc<AppState>, ws: WebSocketUpgrade, token: String, shell: bool) -> Response {
    let Some(session) = auth::get_authenticated_session(&state, &token) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Some(mut lease) = state
        .connections
        .acquire(session.credential_id.as_deref().unwrap_or("legacy"))
    else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    ws.max_message_size(crate::connections::FRAME)
        .max_frame_size(crate::connections::FRAME)
        .write_buffer_size(0)
        .max_write_buffer_size(2 * crate::connections::FRAME)
        .on_upgrade(move |socket| async move {
            let serving = async {
                if shell {
                    shell_socket_loop(state.clone(), socket, token.clone()).await
                } else {
                    event_socket_loop(state.clone(), socket, token.clone()).await
                }
            };
            tokio::pin!(serving);
            loop {
                if auth::get_authenticated_session(&state, &token).is_none() {
                    break;
                }
                tokio::select! { biased;
                    _ = lease.changed.changed() => {},
                    _ = &mut serving => break,
                }
            }
            drop(lease);
        })
}

async fn session_active(state: &AppState, token: &str, sender: &mut Sender) -> bool {
    if auth::get_authenticated_session(state, token).is_some() {
        return true;
    }
    let _ = sender.send(close_frame(1008, "Session revoked")).await;
    false
}

async fn target_active(target: &tmux::VerifiedTmuxTarget, sender: &mut Sender) -> bool {
    let tmux_check = serde_json::to_value(&target.tmux).unwrap_or(Value::Null);
    let process_check = serde_json::to_value(&target.process).unwrap_or(Value::Null);
    if tmux::assert_fresh_external_tmux_target(Some(&tmux_check), Some(&process_check))
        .await
        .is_err()
    {
        let error = json!({
            "type": "error",
            "code": "SHELL_TARGET_CHANGED",
            "message": "The attached tmux target is no longer valid.",
        });
        let _ = sender.send(text_frame(&error)).await;
        let _ = sender.send(close_frame(1008, "Shell target changed")).await;
        return false;
    }
    true
}

// Windows 仅接入 Codex 任务事件，禁止复用 tmux 和旧聊天协议。
fn event_supported(kind: &str, windows: bool) -> bool {
    if windows {
        matches!(kind, "task.subscribe" | "task.unsubscribe")
    } else {
        !kind.starts_with("chat.")
    }
}

#[test]
fn windows_event_protocol() {
    for kind in ["task.subscribe", "task.unsubscribe"] {
        assert!(event_supported(kind, true));
        assert!(event_supported(kind, false));
    }
    for kind in [
        "chat.send",
        "chat.subscribe",
        "pane.subscribe",
        "pane.unsubscribe",
        "discovery.subscribe",
        "discovery.unsubscribe",
        "task.write",
        "task.subscribe.extra",
    ] {
        assert!(!event_supported(kind, true));
    }
    assert!(!event_supported("chat.send", false));
    assert!(event_supported("discovery.subscribe", false));
}

/// Handles `GET /ws`, the authenticated event stream.
pub async fn event_stream(
    State(state): State<Arc<AppState>>,
    Extension(meta): Extension<ClientMeta>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let token = match authenticate_upgrade(&state, &meta, &headers) {
        Ok(values) => values,
        Err(response) => return response.into_response(),
    };
    upgrade(state, ws, token, false)
}

async fn event_socket_loop(state: Arc<AppState>, socket: WebSocket, token: String) {
    let (sink, mut receiver) = socket.split();
    let mut sender = Sender {
        sink,
        state: state.clone(),
        token: token.clone(),
    };
    let mut discovery = crate::realtime::Feed::default();
    let mut pane = crate::realtime::Feed::default();
    let mut task: Option<crate::codex::events::Subscription> = None;
    let mut events = state.events.subscribe();
    let mut ping = interval(Duration::from_secs(PING_SECS));
    ping.set_missed_tick_behavior(MissedTickBehavior::Skip);
    ping.reset();
    let mut auth_tick = interval(Duration::from_secs(AUTH_CHECK_SECS));
    auth_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

    let hello = json!({
        "type": "server_hello",
        "protocolVersion": crate::config::PROTOCOL_VERSION,
        "bootId": state.boot_id,
        "serverTime": now_ms(),
    });
    if !session_active(&state, &token, &mut sender).await
        || sender.send(text_frame(&hello)).await.is_err()
    {
        return;
    }

    loop {
        tokio::select! {
            _ = ping.tick() => {
                if !session_active(&state, &token, &mut sender).await { break; }
                if sender.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break;
                }
            }
            msg=async { task.as_mut().unwrap().next().await }, if task.is_some()=>{
                if matches!(msg["kind"].as_str(),Some("task.invalidated"|"task.resync_required")){task=None;}
                if sender.send_checked(text_frame(&msg),task.as_ref()).await.is_err(){break;}
            }
            Some(msg)=discovery.next(), if discovery.active()=>{
                if sender.send(text_frame(&msg)).await.is_err(){break;}
            }
            msg=pane.next(), if pane.active()=>{
                if let Some(msg)=msg {if sender.send(text_frame(&msg)).await.is_err(){break;}}
            }
            event = events.recv() => {
                if !session_active(&state, &token, &mut sender).await { break; }
                match event {
                    Ok(payload) => {
                        let parsed = serde_json::from_str::<Value>(&payload).unwrap_or(Value::Null);
                        let framed = json!({ "type": "jmux_event", "event": parsed });
                        if sender.send(text_frame(&framed)).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => break,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            incoming = receiver.next() => {
                match incoming {
                    Some(Ok(Message::Text(raw))) => {
                        if !session_active(&state, &token, &mut sender).await { break; }
                        let value = serde_json::from_str::<Value>(raw.as_ref()).ok();
                        let Some(value) = value else { continue };
                        let Some(kind) = value.get("type").and_then(|v| v.as_str()) else { continue };
                        if !event_supported(kind, cfg!(windows)) {
                            let error = json!({
                                "type": "error",
                                "code": "PROTOCOL_UNSUPPORTED",
                                "message": "Unsupported event protocol.",
                            });
                            if sender.send(text_frame(&error)).await.is_err() {
                                break;
                            }
                        } else {
                            let response=match kind{
                                "task.subscribe"=>{
                                    task=None;
                                    let Some(session)=auth::get_authenticated_session(&state,&token) else{break};
                                    match crate::codex::events::Subscription::open(&state,session,&value){
                                        Ok((sub,ack))=>{if ack["kind"]=="task.snapshot"{task=Some(sub);}Some(ack)},
                                        Err(_)=>Some(json!({"kind":"task.invalidated"})),
                                    }
                                },
                                "task.unsubscribe"=>{task=None;None},
                                "discovery.subscribe"=>discovery.subscribe(&state.hub,false,&value).await,
                                "pane.subscribe"=>pane.subscribe(&state.hub,true,&value).await,
                                "pane.unsubscribe"=>{pane=Default::default();None},
                                "discovery.unsubscribe"=>{discovery=Default::default();None},
                                _=>Some(json!({"kind":"protocol_error","code":"UNKNOWN_MESSAGE_TYPE"})),
                            };
                            if let Some(msg)=response{if sender.send(text_frame(&msg)).await.is_err(){break;}}
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(Message::Pong(_))) | Some(Ok(Message::Binary(_))) => {}
                    Some(Err(_)) => break,
                    _ => {}
                }
            }
            _ = auth_tick.tick() => {
                if task.as_ref().is_some_and(|s|!s.valid()) {
                    let invalid=task.take().unwrap().invalid();
                    if sender.send(text_frame(&invalid)).await.is_err(){break;}
                }
                if !session_active(&state, &token, &mut sender).await { break; }
            }
        }
    }
}

/// Handles `GET /shell`, the typed-attach interactive tmux bridge.
pub async fn shell(
    State(state): State<Arc<AppState>>,
    Extension(meta): Extension<ClientMeta>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let token = match authenticate_upgrade(&state, &meta, &headers) {
        Ok(values) => values,
        Err(response) => return response.into_response(),
    };
    upgrade(state, ws, token, true)
}

async fn shell_socket_loop(state: Arc<AppState>, socket: WebSocket, token: String) {
    let (sink, mut receiver) = socket.split();
    let mut sender = Sender {
        sink,
        state: state.clone(),
        token: token.clone(),
    };
    let mut ping = interval(Duration::from_secs(PING_SECS));
    ping.set_missed_tick_behavior(MissedTickBehavior::Skip);
    ping.reset();
    let mut auth_tick = interval(Duration::from_secs(AUTH_CHECK_SECS));
    auth_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut poll = interval(Duration::from_millis(400));
    poll.set_missed_tick_behavior(MissedTickBehavior::Skip);

    let init = tokio::time::timeout(Duration::from_secs(INIT_TIMEOUT_SECS), receiver.next()).await;
    let init = match init {
        Ok(Some(Ok(Message::Text(raw)))) => serde_json::from_str::<Value>(raw.as_ref()).ok(),
        _ => None,
    };
    if !matches!(
        init.as_ref()
            .and_then(|v| v.get("type"))
            .and_then(|v| v.as_str()),
        Some("init")
    ) {
        let _ = sender
            .send(text_frame(&json!({
                "type": "error",
                "code": "PROTOCOL_ERROR",
                "message": "The first message must be init.",
            })))
            .await;
        return;
    }
    let init = init.unwrap_or(Value::Null);

    #[cfg(any(windows, target_os = "linux"))]
    if init["mode"] == "dedicated" {
        dedicated_loop(&mut sender, &mut receiver, &init).await;
        return;
    }
    #[cfg(windows)]
    if init["mode"] == "mirror" {
        windows_mirror_loop(&mut sender, &mut receiver, &init).await;
        return;
    }
    if cfg!(windows) {
        return;
    }
    let tmux_value = init.get("tmux").or_else(|| init.get("tmuxIdentity"));
    let generation_value = init.get("generation").or_else(|| init.get("process"));
    let target = match tmux::assert_fresh_external_tmux_target(tmux_value, generation_value).await {
        Ok(target) => target,
        Err(error) => {
            let _ = sender.send(text_frame(&error.body())).await;
            return;
        }
    };

    if auth::get_authenticated_session(&state, &token).is_none() {
        return;
    }
    let ready = json!({
        "type": "ready",
        "shellProtocolVersion": 1,
        "sessionId": target.tmux.pane_id.clone(),
        "size": tmux::read_window_size(&target.tmux).await,
    });
    if sender.send(text_frame(&ready)).await.is_err() {
        return;
    }

    let mut last_screen = String::new();
    loop {
        tokio::select! {
            _ = ping.tick() => {
                if !session_active(&state, &token, &mut sender).await { break; }
                if sender.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break;
                }
            }
            incoming = receiver.next() => {
                match incoming {
                    Some(Ok(Message::Text(raw))) => {
                        if !session_active(&state, &token, &mut sender).await { break; }
                        let Some(value) = serde_json::from_str::<Value>(raw.as_ref()).ok() else { continue };
                        let Some(kind) = value.get("type").and_then(|v| v.as_str()) else { continue };
                        if kind == "detach" { break; }
                        // A shared pane is a read-only mirror, independent of dedicated PTY flags.
                        let _=sender.send(text_frame(&json!({"type":"error","code":"SHARED_READ_ONLY"}))).await;
                        break;
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(Message::Pong(_))) | Some(Ok(Message::Binary(_))) => {}
                    Some(Err(_)) => break,
                    _ => {}
                }
            }
            _ = poll.tick() => {
                if !session_active(&state, &token, &mut sender).await { break; }
                if !target_active(&target, &mut sender).await { break; }
                match tmux::capture_tmux_pane(&target).await {
                    Ok(screen) => {
                        if screen != last_screen {
                            last_screen = screen.clone();
                            let frame = json!({ "type": "output", "data": screen });
                            if sender.send(text_frame(&frame)).await.is_err() {
                                break;
                            }
                        }
                    }
                    Err(error) => {
                        let _ = sender.send(text_frame(&error.body())).await;
                    }
                }
            }
            _ = auth_tick.tick() => {
                if !session_active(&state, &token, &mut sender).await { break; }

            }
        }
    }
}

#[cfg(any(windows, target_os = "linux"))]
async fn dedicated_loop(
    sender: &mut Sender,
    receiver: &mut futures_util::stream::SplitStream<WebSocket>,
    init: &Value,
) {
    use crate::capabilities::Capability;
    #[cfg(target_os = "linux")]
    use tokio::io::AsyncReadExt;
    let state = sender.state.clone();
    let token = sender.token.clone();
    if init["shellProtocolVersion"] != 2
        || init["bootId"] != state.boot_id
        || init["assetRevision"] != crate::asset_revision()
        || !Capability::Terminal.enabled()
    {
        return;
    }
    let Some(session) = auth::get_authenticated_session(&state, &sender.token) else {
        return;
    };
    let Some(id) = init["sessionId"].as_str() else {
        return;
    };
    #[cfg(target_os = "linux")]
    let connection = crate::dedicated::connect(&state, session.user.id, id).await;
    #[cfg(windows)]
    let chat = init["purpose"] == "claude";
    #[cfg(windows)]
    if chat {
        let terminals = state.terminals.clone();
        let id = id.to_owned();
        let user = session.user.id;
        if !tokio::task::spawn_blocking(move || terminals.chat_bound(user, &id))
            .await
            .unwrap_or(false)
        {
            let _ = sender
                .send(text_frame(
                    &json!({"type":"error","code":"TRANSCRIPT_UNAVAILABLE"}),
                ))
                .await;
            return;
        }
    }
    #[cfg(windows)]
    let connection = state.terminals.connect(session.user.id, id);
    let mut pipe = match connection {
        Ok(pipe) => pipe,
        Err(code) => {
            let _ = sender
                .send(text_frame(&json!({"type":"error","code":code})))
                .await;
            return;
        }
    };
    if sender
        .send(text_frame(&json!({"type":"ready","sessionId":id})))
        .await
        .is_err()
    {
        return;
    }
    #[cfg(windows)]
    let permitted = {
        let weak = Arc::downgrade(&state);
        let token = token.clone();
        let id = id.to_owned();
        let user = session.user.id;
        Arc::new(move || {
            let Some(state) = weak.upgrade() else {
                return false;
            };
            if chat && !state.terminals.chat_bound(user, &id) {
                return false;
            }
            let _guard = state.connections.admission.read().unwrap();
            Capability::Terminal.enabled()
                && auth::get_authenticated_session(&state, &token).is_some()
        })
    };
    #[cfg(target_os = "linux")]
    let mut buf = [0u8; 16384];
    let mut ping = interval(Duration::from_secs(PING_SECS));
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    // 首个 tick 默认立即就绪。避免快速退出时客户端还在回复初始 Ping，漏读退出帧。
    ping.reset();
    let mut last_seen = tokio::time::Instant::now();
    let mut tick = interval(Duration::from_secs(AUTH_CHECK_SECS));
    loop {
        tokio::select! {
            _=tick.tick()=>if !session_active(&state,&token,sender).await {break;},
            _=ping.tick()=>{
                // Drop only the stale viewer, not the broker or its child.
                if last_seen.elapsed() >= Duration::from_secs(2 * PING_SECS)
                    || sender.send(Message::Ping(Vec::new().into())).await.is_err() { break; }
            }
            data=async{
                #[cfg(target_os="linux")]
                {
                    let n=pipe.read(&mut buf).await.ok()?;
                    (n>0).then(||buf[..n].to_vec())
                }
                #[cfg(windows)]
                {pipe.read().await}
            }=>{
                let Some(bytes)=data else{
                    #[cfg(windows)]
                    if session_active(&state, &token, sender).await {
                        let _ = sender.send(text_frame(&json!({"type":"error","code":"SESSION_EXITED"}))).await;
                    }
                    break;
                };
                if sender.send(Message::Binary(bytes.into())).await.is_err(){break;}
            }
            frame=receiver.next()=>{
                last_seen = tokio::time::Instant::now();
                let raw=match frame {Some(Ok(Message::Text(s)))=>s,Some(Ok(Message::Ping(_)|Message::Pong(_)))=>continue,_=>break};
                let Ok(value)=serde_json::from_str::<Value>(&raw) else{break};
                match value["type"].as_str(){
                    Some("probe") => {
                        if sender.send(text_frame(&json!({"type":"alive"}))).await.is_err(){break;}
                        continue;
                    }
                    Some("input") if value["data"].as_str().is_some_and(|s|s.len()<=16384)=>{},
                    Some("close"|"rename") if value["sessionId"]==id=>{},
                    Some("resize") if value["cols"].as_u64().is_some_and(|n|(10..=500).contains(&n)) && value["rows"].as_u64().is_some_and(|n|(3..=200).contains(&n))=>{},
                    _=>break,
                }
                #[cfg(target_os="linux")]
                if pipe.writable().await.is_err(){break;}
                let rename={
                    let _guard=state.connections.admission.read().unwrap();
                    if !Capability::Terminal.enabled()||auth::get_authenticated_session(&state,&sender.token).is_none(){break;}
                    if value["type"]=="rename" {
                        let title=value["title"].as_str().unwrap_or_default();
                        #[cfg(target_os="linux")]
                        let ok=crate::dedicated::rename(&state,session.user.id,id,title);
                        #[cfg(windows)]
                        let ok=pipe.rename(title);
                        Some(ok)
                    }else{
                        #[cfg(target_os="linux")]
                        {
                            let line=format!("{value}\n");
                            if pipe.try_write(line.as_bytes()).ok()!=Some(line.len()){break;}
                        }
                        #[cfg(windows)]
                        if !pipe.send(value,permitted.clone()){break;}
                        None
                    }
                };
                if let Some(ok)=rename {
                    if sender.send(text_frame(&json!({"type":"rename","ok":ok}))).await.is_err(){break;}
                }
            }
        }
    }
}

#[cfg(windows)]
async fn windows_mirror_loop(
    sender: &mut Sender,
    receiver: &mut futures_util::stream::SplitStream<WebSocket>,
    init: &Value,
) {
    let state = sender.state.clone();
    let Some(session) = auth::get_authenticated_session(&state, &sender.token) else {
        return;
    };
    let Some(id) = init["sessionId"].as_str() else {
        return;
    };
    let generation = &init["generation"];
    if init["shellProtocolVersion"] != 1
        || init["bootId"] != state.boot_id
        || init["assetRevision"] != crate::asset_revision()
        || generation.is_null()
    {
        return;
    }
    let snapshot = || crate::windows_mirror::snapshot(&state.db, session.user.id, id, generation);
    // 等待网络可写期间来源可能已被撤销，入队前再次核验当前代次。
    let current = || {
        crate::windows_mirror::row(&state.db, session.user.id, id)
            .is_some_and(|v| &v["generation"] == generation)
    };
    if sender
        .send_if(
            text_frame(&json!({"type":"ready","shellProtocolVersion":1,"sessionId":id})),
            current,
        )
        .await
        .is_err()
    {
        return;
    }
    let mut poll = interval(Duration::from_millis(200));
    poll.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut ping = interval(Duration::from_secs(PING_SECS));
    ping.reset();
    let mut previous = None;
    loop {
        tokio::select! {
            frame=receiver.next()=>match frame{
                Some(Ok(Message::Pong(_)|Message::Ping(_)))=>continue,
                Some(Ok(Message::Close(_)))|None|Some(Err(_))=>break,
                Some(Ok(Message::Text(s))) if serde_json::from_str::<Value>(&s).is_ok_and(|v|v["type"]=="detach")=>break,
                _=>{
                    let _=sender.send(text_frame(&json!({"type":"error","code":"SHARED_READ_ONLY"}))).await;
                    break;
                }
            },
            _=poll.tick()=>{
                if auth::get_authenticated_session(&state,&sender.token).is_none(){break}
                let Some(screen)=snapshot() else{break};
                if previous.as_ref()!=Some(&screen){
                    if sender.send_if(text_frame(&json!({"type":"output","data":screen})),current).await.is_err(){break}
                    previous=Some(screen);
                }
            },
            _=ping.tick()=>if sender.send(Message::Ping(Vec::new().into())).await.is_err(){break}
        }
    }
}
