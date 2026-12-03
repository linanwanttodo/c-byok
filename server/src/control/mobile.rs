//! 局域网手机端 WebSocket 网关。
//!
//! 桌面 App 在独立网卡地址（默认 0.0.0.0:13294）上挂载本网关，手机 App
//! 通过 `?token=` 携带配对 token 连接，token 由桌面端"移动端"页展示。
//! RPC 采用 JSON 文本帧：请求 `{type, id?}`，响应 `{type, id?, data?}`。

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Mutex;

use axum::{
    extract::{Query, State, WebSocketUpgrade},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json, Router,
};
use serde_json::{json, Value};

use crate::control::ControlService;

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
    let _ = sink.send(Message::Text(CONNECTED_HINT.into())).await;
    let mut events = crate::control::acp::subscribe_events();
    loop {
        tokio::select! {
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
            // 手机端请求：JSON RPC（ping / models / acp_start / acp_request 等）。
            incoming = stream.next() => {
                let Some(Ok(Message::Text(text))) = incoming else { return; };
                let reply = match serde_json::from_str::<Value>(&text) {
                    Ok(request) => handle(&service, request).await,
                    Err(error) => json!({ "type": "error", "data": format!("invalid json: {error}") }),
                };
                let message = match serde_json::to_string(&reply) {
                    Ok(message) => message,
                    Err(_) => continue,
                };
                if sink.send(Message::Text(message.into())).await.is_err() {
                    return;
                }
            }
        }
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
