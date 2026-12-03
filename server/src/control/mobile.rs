//! 局域网手机端 WebSocket 网关。
//!
//! 桌面 App 在独立网卡地址（默认 0.0.0.0:13294）上挂载本网关，手机 App
//! 通过 `?token=` 携带配对 token 连接，token 由桌面端"移动端"页展示。
//! RPC 采用 JSON 文本帧：请求 `{type, id?}`，响应 `{type, id?, data?}`。

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use tokio_util::sync::CancellationToken;

use axum::{
    extract::{Query, State, WebSocketUpgrade},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json, Router,
};
use serde_json::{json, Value};

use crate::control::ControlService;
use crate::provider::ModelEvent;
use crate::{Error, Result};

const CONNECTED_HINT: &str = "mobile gateway connected";
const DEFAULT_MOBILE_PORT: u16 = 13294;

static ADVERTISED_PORT: Mutex<Option<u16>> = Mutex::new(None);

#[derive(Clone)]
struct MobileState {
    service: ControlService,
}

/// 手机网关独立路由：仅供 LAN 监听器挂载。
pub fn router(service: ControlService) -> Router {
    Router::new()
        .route(
            "/__byok-api__/api/mobile/token",
            axum::routing::get(pairing_token),
        )
        .route(
            "/__byok-api__/api/mobile/pairing-info",
            axum::routing::get(pairing_info),
        )
        .route("/__byok-api__/api/mobile/ws", axum::routing::get(ws))
        .layer(
            tower_http::cors::CorsLayer::new()
                .allow_origin(tower_http::cors::AllowOrigin::any())
                .allow_methods([axum::http::Method::GET]),
        )
        .with_state(MobileState { service })
}

/// 记录网关实际绑定的端口，配对信息据此生成连接地址。
pub fn set_advertised_port(port: u16) {
    *ADVERTISED_PORT.lock().expect("mobile port lock") = Some(port);
}

/// 返回（必要时生成）配对 token，供桌面 UI 展示。
async fn pairing_token(State(state): State<MobileState>) -> Result<Json<Value>, StatusCode> {
    let token = ensure_token(&state.service)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(json!({ "token": token })))
}

/// 桌面 UI 只读查看手机端保存的会话。
pub async fn api_sessions(State(service): State<ControlService>) -> Json<Value> {
    Json(stored_sessions(&service).await)
}

/// 桌面 UI 生成二维码所需的完整配对信息（LAN 网关与主 API 共用）。
pub async fn pairing_info_value(service: &ControlService) -> Result<Value, StatusCode> {
    let token = ensure_token(service)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let port = ADVERTISED_PORT
        .lock()
        .expect("mobile port lock")
        .unwrap_or(DEFAULT_MOBILE_PORT);
    let ip = lan_ip().unwrap_or_else(|| "127.0.0.1".into());
    Ok(json!({
        "token": token,
        "ip": ip,
        "port": port,
        "ws_url": format!("ws://{ip}:{port}/__byok-api__/api/mobile/ws?token={token}"),
    }))
}

/// 主 API（桌面 UI 同源）的配对信息处理器。
pub async fn api_pairing_info(
    State(service): State<ControlService>,
) -> Result<Json<Value>, StatusCode> {
    let value = pairing_info_value(&service).await?;
    Ok(Json(value))
}

/// 重新生成配对码：旧 token 立即失效，已连接的手机会被下次握手拒绝。
pub async fn api_regenerate_pairing(
    State(service): State<ControlService>,
) -> Result<Json<Value>, StatusCode> {
    let token = uuid::Uuid::new_v4().simple().to_string();
    service
        .store()
        .set_mobile_pairing_token(&token)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let value = pairing_info_value(&service).await?;
    Ok(Json(value))
}

/// 桌面 UI 生成二维码所需的完整配对信息。
async fn pairing_info(State(state): State<MobileState>) -> Result<Json<Value>, StatusCode> {
    let value = pairing_info_value(&state.service).await?;
    Ok(Json(value))
}

/// 升级为 WebSocket 并进入 RPC 消息循环。
async fn ws(
    State(state): State<MobileState>,
    Query(params): Query<HashMap<String, String>>,
    upgrade: WebSocketUpgrade,
) -> Response {
    let token = params.get("token").map(String::as_str).unwrap_or_default();
    let expected = state
        .service
        .store()
        .mobile_pairing_token()
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    if expected.is_empty() || !constant_time_eq(expected.as_bytes(), token.as_bytes()) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    upgrade.on_upgrade(move |socket| session(socket, state.service))
}

async fn session(socket: axum::extract::ws::WebSocket, service: ControlService) {
    use axum::extract::ws::Message;
    use futures_util::{SinkExt, StreamExt};

    let (mut sink, mut stream) = socket.split();
    let (out_tx, mut out_rx) = tokio::sync::mpsc::channel::<String>(128);
    let _ = out_tx.send(CONNECTED_HINT.into()).await;
    let mut events = crate::control::acp::subscribe_events();
    let cancellations: Arc<Mutex<HashMap<u64, CancellationToken>>> = Arc::default();
    let terminals: Arc<Mutex<HashMap<u64, super::terminal::Terminal>>> = Arc::default();
    loop {
        tokio::select! {
            // 流式对话与后台任务写回的帧。
            Some(message) = out_rx.recv() => {
                if sink.send(Message::Text(message.into())).await.is_err() {
                    return;
                }
            }
            // ACP Agent 通知（session/update 等流式事件）实时推送给手机。
            event = events.recv() => {
                match event {
                    Ok(event) => {
                        let data = serde_json::from_str::<Value>(&event).unwrap_or(Value::Null);
                        let message = json!({ "type": "acp_update", "data": data });
                        if sink.send(Message::Text(message.to_string().into())).await.is_err() {
                            return;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => return,
                }
            }
            // 手机端请求：JSON RPC（ping / models / chat / acp_start ...）。
            incoming = stream.next() => {
                let Some(Ok(Message::Text(text))) = incoming else { return; };
                let Ok(request) = serde_json::from_str::<Value>(&text) else {
                    let _ = sink.send(Message::Text(
                        json!({ "type": "error", "data": "invalid json" }).to_string().into()
                    )).await;
                    continue;
                };
                let kind = request.get("type").and_then(Value::as_str).unwrap_or_default();
                match kind {
                    "chat" => {
                        let task_service = service.clone();
                        let tx = out_tx.clone();
                        let tokens = cancellations.clone();
                        tokio::spawn(async move {
                            chat_task(task_service, request, tx, tokens).await;
                        });
                    }
                    "chat_cancel" => {
                        if let Some(id) = request.get("id").and_then(Value::as_u64) {
                            if let Some(token) = cancellations.lock().expect("chat tokens").remove(&id) {
                                token.cancel();
                            }
                        }
                    }
                    "terminal_open" => {
                        let reply = open_terminal(&request, &terminals, &out_tx);
                        if sink.send(Message::Text(reply.to_string().into())).await.is_err() {
                            return;
                        }
                    }
                    "terminal_input" | "terminal_resize" | "terminal_close" => {
                        let reply = handle_terminal(&request, &terminals);
                        if sink.send(Message::Text(reply.to_string().into())).await.is_err() {
                            return;
                        }
                    }
                    _ => {
                        let reply = handle(&service, request).await;
                        let Ok(message) = serde_json::to_string(&reply) else { continue; };
                        if sink.send(Message::Text(message.into())).await.is_err() {
                            return;
                        }
                    }
                }
            }
        }
    }
}

fn open_terminal(
    request: &Value,
    terminals: &Arc<Mutex<HashMap<u64, super::terminal::Terminal>>>,
    output: &tokio::sync::mpsc::Sender<String>,
) -> Value {
    let id = request.get("id").cloned();
    let Some(key) = request.get("id").and_then(Value::as_u64) else {
        return json!({ "type": "error", "data": "terminal_open 需要 id" });
    };
    let data = request.get("data").cloned().unwrap_or(Value::Null);
    let cols = data.get("cols").and_then(Value::as_u64).unwrap_or(80) as u16;
    let rows = data.get("rows").and_then(Value::as_u64).unwrap_or(24) as u16;
    match super::terminal::Terminal::open(key, cols, rows, output.clone()) {
        Ok(terminal) => {
            terminals.lock().expect("terminals").insert(key, terminal);
            json!({ "type": "terminal_opened", "id": id, "data": { "terminal_id": key } })
        }
        Err(error) => json!({ "type": "error", "id": id, "data": error.to_string() }),
    }
}

fn handle_terminal(
    request: &Value,
    terminals: &Arc<Mutex<HashMap<u64, super::terminal::Terminal>>>,
) -> Value {
    let kind = request
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let id = request.get("id").cloned();
    let data = request.get("data").cloned().unwrap_or(Value::Null);
    let Some(terminal_id) = data.get("terminal_id").and_then(Value::as_u64) else {
        return json!({ "type": "error", "id": id, "data": "terminal_id is required" });
    };
    let mut terminals = terminals.lock().expect("terminals");
    if kind == "terminal_close" {
        terminals.remove(&terminal_id);
        return json!({ "type": "terminal_ack", "id": id, "data": { "terminal_id": terminal_id } });
    }
    let Some(terminal) = terminals.get_mut(&terminal_id) else {
        return json!({ "type": "error", "id": id, "data": "unknown terminal" });
    };
    let result = match kind {
        "terminal_input" => {
            terminal.write(data.get("data").and_then(Value::as_str).unwrap_or_default())
        }
        "terminal_resize" => {
            let cols = data.get("cols").and_then(Value::as_u64).unwrap_or(80) as u16;
            let rows = data.get("rows").and_then(Value::as_u64).unwrap_or(24) as u16;
            terminal.resize(cols, rows)
        }
        _ => Ok(()),
    };
    match result {
        Ok(()) => {
            json!({ "type": "terminal_ack", "id": id, "data": { "terminal_id": terminal_id } })
        }
        Err(error) => json!({ "type": "error", "id": id, "data": error.to_string() }),
    }
}

/// 一个流式对话：把 provider 事件翻译成手机可渲染的增量帧。
async fn chat_task(
    service: ControlService,
    request: Value,
    tx: tokio::sync::mpsc::Sender<String>,
    cancellations: Arc<Mutex<HashMap<u64, CancellationToken>>>,
) {
    use futures_util::StreamExt;

    let id = request.get("id").cloned();
    let data = request.get("data").cloned().unwrap_or(Value::Null);
    let model = data
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let messages = data
        .get("messages")
        .and_then(Value::as_array)
        .map(|messages| {
            messages
                .iter()
                .filter_map(|message| {
                    let role = message.get("role")?.as_str()?.to_owned();
                    let content = message.get("content")?.as_str()?.to_owned();
                    Some((role, content))
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if model.is_empty() || messages.is_empty() {
        let _ = tx
            .send(
                json!({ "type": "error", "id": id, "data": "chat 需要 model 与 messages" })
                    .to_string(),
            )
            .await;
        return;
    }

    let token = CancellationToken::new();
    let key = request.get("id").and_then(Value::as_u64);
    if let Some(key) = key {
        cancellations
            .lock()
            .expect("chat tokens")
            .insert(key, token.clone());
    }
    let mut stream = service.chat_stream(&model, &messages, token.clone());
    while let Some(event) = stream.next().await {
        let (message, done) = match event {
            Ok(ModelEvent::TextDelta(text)) => (
                json!({ "type": "chat_delta", "id": id, "data": { "text": text } }),
                false,
            ),
            Ok(ModelEvent::ThinkingDelta(text)) => (
                json!({ "type": "chat_thinking", "id": id, "data": { "text": text } }),
                false,
            ),
            Ok(ModelEvent::ToolCallStart {
                index,
                call_id,
                name,
            }) => (
                json!({ "type": "chat_tool_start", "id": id, "data": { "index": index, "call_id": call_id, "name": name } }),
                false,
            ),
            Ok(ModelEvent::ToolCallArgumentsDelta { index, delta }) => (
                json!({ "type": "chat_tool_args", "id": id, "data": { "index": index, "delta": delta } }),
                false,
            ),
            Ok(ModelEvent::ToolCallEnd { index }) => (
                json!({ "type": "chat_tool_end", "id": id, "data": { "index": index } }),
                false,
            ),
            Ok(ModelEvent::Done(reason)) => (
                json!({ "type": "chat_done", "id": id, "data": { "reason": format!("{reason:?}") } }),
                true,
            ),
            Ok(_) => continue,
            Err(error) => (
                json!({ "type": "error", "id": id, "data": error.to_string() }),
                true,
            ),
        };
        if tx.send(message.to_string()).await.is_err() || done {
            break;
        }
    }
    if let Some(key) = key {
        cancellations.lock().expect("chat tokens").remove(&key);
    }
}

async fn handle(service: &ControlService, request: Value) -> Value {
    let kind = request
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let id = request.get("id").cloned();
    let mut reply = match kind {
        "ping" => json!({ "type": "pong" }),
        "models" => match service.models().await {
            Ok(models) => json!({ "type": "models", "data": models }),
            Err(error) => error_value(&error),
        },
        "default_model" => match service.default_model().await {
            Ok(model) => json!({ "type": "default_model", "data": model }),
            Err(error) => error_value(&error),
        },
        "sessions_list" => {
            let sessions = stored_sessions(service).await;
            json!({ "type": "sessions_list", "data": sessions })
        }
        "desktop_info" => json!({
            "type": "desktop_info",
            "data": {
                "home": dirs::home_dir()
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "/".into()),
                "hostname": std::env::var("HOSTNAME").unwrap_or_default(),
            }
        }),
        "sessions_save" => {
            let session = request.get("data").cloned().unwrap_or(Value::Null);
            match upsert_session(service, session).await {
                Ok(sessions) => json!({ "type": "sessions_saved", "data": sessions }),
                Err(error) => error_value(&error),
            }
        }
        "sessions_delete" => {
            let id = request
                .get("data")
                .and_then(|data| data.get("id"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            match remove_session(service, id).await {
                Ok(sessions) => json!({ "type": "sessions_deleted", "data": sessions }),
                Err(error) => error_value(&error),
            }
        }
        "acp_agents" => {
            let command = service.store().acp_agent_command().await.ok().flatten();
            json!({
                "type": "acp_agents",
                "data": crate::control::acp::api::agents_value(command),
            })
        }
        "acp_select" => {
            let id = request
                .get("data")
                .and_then(|data| data.get("id"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            match crate::control::acp::api::command_for_id(id) {
                Ok(command) => match service.store().set_acp_agent_command(Some(&command)).await {
                    Ok(()) => {
                        let payload = crate::control::acp::api::agents_value(Some(command));
                        json!({ "type": "acp_agents", "data": payload })
                    }
                    Err(error) => error_value(&error),
                },
                Err(error) => error_value(&error),
            }
        }
        "acp_start" => match service.store().acp_agent_command().await {
            Ok(Some(command)) => {
                let result = crate::control::acp::start(&command).await;
                match result {
                    Ok(status) => json!({ "type": "acp_start", "data": status }),
                    Err(error) => error_value(&error),
                }
            }
            Ok(None) => json!({ "type": "error", "data": "桌面端尚未配置 ACP Agent 命令" }),
            Err(error) => error_value(&error),
        },
        "acp_request" => {
            let method = request
                .get("data")
                .and_then(|data| data.get("method"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let params = request
                .get("data")
                .and_then(|data| data.get("params"))
                .cloned()
                .unwrap_or(Value::Null);
            match crate::control::acp::request(&method, params).await {
                Ok(data) => json!({ "type": "acp_response", "data": data }),
                Err(error) => error_value(&error),
            }
        }
        "acp_stop" => match crate::control::acp::stop().await {
            Ok(()) => json!({ "type": "acp_stopped" }),
            Err(error) => error_value(&error),
        },
        other => json!({ "type": "error", "data": format!("unknown request type: {other}") }),
    };
    if let Some(id) = id {
        reply["id"] = id;
    }
    reply
}

async fn ensure_token(service: &ControlService) -> Result<String, StatusCode> {
    let store = service.store();
    if let Some(token) = store.mobile_pairing_token().await.map_err(internal_error)? {
        return Ok(token);
    }
    let token = uuid::Uuid::new_v4().simple().to_string();
    store
        .set_mobile_pairing_token(&token)
        .await
        .map_err(internal_error)?;
    Ok(token)
}

/// 探测本机局域网 IP：UDP connect 不发出数据包，仅让内核选路。
fn lan_ip() -> Option<String> {
    let socket = std::net::UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    Some(socket.local_addr().ok()?.ip().to_string())
}

const MAX_SESSIONS: usize = 500;

async fn stored_sessions(service: &ControlService) -> Value {
    service
        .store()
        .mobile_sessions()
        .await
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .unwrap_or_else(|| json!([]))
}

fn session_list(stored: Value) -> Vec<Value> {
    stored.as_array().cloned().unwrap_or_default()
}

async fn upsert_session(service: &ControlService, session: Value) -> Result<Value> {
    let id = session
        .get("id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Error::Config("session id is required".into()))?
        .to_owned();
    let mut sessions = session_list(stored_sessions(service).await);
    sessions.retain(|item| item.get("id").and_then(Value::as_str) != Some(id.as_str()));
    sessions.insert(0, session);
    sessions.truncate(MAX_SESSIONS);
    let value = Value::Array(sessions);
    service
        .store()
        .set_mobile_sessions(&serde_json::to_string(&value)?)
        .await?;
    Ok(value)
}

async fn remove_session(service: &ControlService, id: &str) -> Result<Value> {
    let mut sessions = session_list(stored_sessions(service).await);
    sessions.retain(|item| item.get("id").and_then(Value::as_str) != Some(id));
    let value = Value::Array(sessions);
    service
        .store()
        .set_mobile_sessions(&serde_json::to_string(&value)?)
        .await?;
    Ok(value)
}

fn error_value(error: &impl std::fmt::Display) -> Value {
    json!({ "type": "error", "data": error.to_string() })
}

fn internal_error(_: impl std::fmt::Display) -> StatusCode {
    StatusCode::INTERNAL_SERVER_ERROR
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0_u8;
    for (l, r) in left.iter().zip(right.iter()) {
        diff |= l ^ r;
    }
    diff == 0
}

// SocketAddr 仅在构造监听器时使用，避免未使用告警。
#[allow(dead_code)]
fn assert_socket_addr(_: SocketAddr) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_eq_matches_only_equal_inputs() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
        assert!(!constant_time_eq(b"", b"a"));
    }

    #[test]
    fn lan_ip_resolves_on_connected_hosts() {
        // 无网环境返回 None 属正常；有网时必须是合法 IP 字符串。
        if let Some(ip) = lan_ip() {
            assert!(ip.parse::<std::net::IpAddr>().is_ok());
        }
    }

    #[test]
    fn advertised_port_defaults_when_unset() {
        // 未设置时使用默认端口。
        let port = ADVERTISED_PORT
            .lock()
            .unwrap()
            .unwrap_or(DEFAULT_MOBILE_PORT);
        assert_eq!(port, DEFAULT_MOBILE_PORT);
    }
}
