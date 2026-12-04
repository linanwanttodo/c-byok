//! Serves the server-config snapshot Cursor reads at startup.
//!
//! Cursor's HTTP/2 agent transport calls the bidi `RunInference` RPC, which the
//! local server does not implement. Forcing HTTP/2 off makes the agent host
//! rewrite that call to the server-streaming `RunInferenceSSE` route, which is
//! served locally with the same BYOK model routing.
use std::sync::Mutex;

use axum::{
    body::Body,
    http::{header, HeaderValue, Response, StatusCode},
};
use prost::Message;

use crate::Result;

const HTTP2_CONFIG_FORCE_ALL_DISABLED: i32 = 1;

static AGENT_ORIGIN: Mutex<Option<String>> = Mutex::new(None);

pub fn set_agent_origin(origin: Option<String>) {
    *AGENT_ORIGIN.lock().expect("agent origin lock") = origin;
}

#[derive(Clone, PartialEq, Message)]
struct AgentUrlConfig {
    #[prost(string, tag = "2")]
    agentn_url: String,
}

#[derive(Clone, PartialEq, Message)]
struct ServerConfigResponse {
    #[prost(string, tag = "6")]
    config_version: String,
    #[prost(int32, tag = "7")]
    http2_config: i32,
    #[prost(message, optional, tag = "27")]
    agent_url_config: Option<AgentUrlConfig>,
    #[prost(bool, optional, tag = "28")]
    cli_sandbox_default_enabled: Option<bool>,
}

pub async fn get() -> Result<Response<Body>> {
    let payload = server_config().encode_to_vec();
    let mut response = Response::new(Body::from(payload));
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/proto"),
    );
    Ok(response)
}

fn server_config() -> ServerConfigResponse {
    // Cursor's HTTP/2 agent transport calls the bidi `RunInference` RPC, which
    // the local server does not implement. Forcing HTTP/2 off makes the agent
    // host rewrite `RunInference` to `RunInferenceSSE`, which the local server
    // serves. Advertising the HTTP/2 listener here would take that rewrite away
    // and send BYOK turns to the official backend as an unknown model.
    ServerConfigResponse {
        config_version: "cursor_byok_local_agent_v1".into(),
        http2_config: HTTP2_CONFIG_FORCE_ALL_DISABLED,
        agent_url_config: None,
        cli_sandbox_default_enabled: Some(true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forces_http1_so_agent_runs_use_the_local_sse_route() {
        set_agent_origin(Some("https://127.0.0.1:47321".into()));
        let config = server_config();
        assert_eq!(config.http2_config, HTTP2_CONFIG_FORCE_ALL_DISABLED);
        assert!(config.agent_url_config.is_none());
        assert_eq!(config.cli_sandbox_default_enabled, Some(true));

        set_agent_origin(None);
        let config = server_config();
        assert_eq!(config.http2_config, HTTP2_CONFIG_FORCE_ALL_DISABLED);
        assert!(config.agent_url_config.is_none());
    }
}
