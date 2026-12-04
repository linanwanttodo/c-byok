#[path = "support/fixtures.rs"]
mod fixtures;

use std::{sync::Arc, time::Duration};

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use cursor_server::{
    control,
    network::NetworkClients,
    plugin::{PluginRegistry, PluginRuntime},
    provider::{Provider, ProviderRouter},
};
use serde_json::{json, Value};
use tower::ServiceExt;

async fn setup() -> (tempfile::TempDir, Router) {
    let (directory, store) = fixtures::temp_store().await;
    let runtime = PluginRuntime::managed().unwrap();
    let plugins = PluginRegistry::managed(store.clone(), runtime.clone(), "0.1.0".into()).unwrap();
    let clients = NetworkClients::new(store.clone());
    let provider: Arc<dyn Provider> = Arc::new(ProviderRouter::new(
        store.clone(),
        plugins.clone(),
        clients.clone(),
        Duration::from_secs(5),
        Duration::from_secs(5),
    ));
    let control =
        control::ControlService::new(store, provider, runtime, plugins, clients, false).unwrap();
    (directory, control::api_router(control))
}

async fn send(router: Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = router.oneshot(request).await.expect("request");
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let value = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).expect("json")
    };
    (status, value)
}

fn json_request(method: &str, uri: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn list(router: Router) -> Value {
    let (status, value) = send(
        router,
        Request::builder()
            .uri("/__byok-api__/api/acp/agents")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    value
}

#[tokio::test]
async fn agents_endpoint_lists_detected_agents() {
    let (_directory, router) = setup().await;
    let value = list(router).await;
    let agents = value["agents"].as_array().expect("agents array");
    for agent in agents {
        assert!(agent["id"].is_string());
        assert!(agent["label"].is_string());
        assert!(agent["command"].is_string());
        assert!(agent["source"].is_string());
        assert!(agent["available"].is_boolean());
        assert!(agent["custom"].is_boolean());
    }
    assert!(value["selected_id"].is_null() || value["selected_id"].is_string());
}

#[tokio::test]
async fn custom_agents_can_be_added_edited_and_removed() {
    let (_directory, router) = setup().await;
    let created = json!({
        "id": "my-agent",
        "label": "My Agent",
        "command": "sh",
        "args": ["-c", "true"]
    });
    let (status, value) = send(
        router.clone(),
        json_request("POST", "/__byok-api__/api/acp/agents", created),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let custom = value["agents"]
        .as_array()
        .expect("agents")
        .iter()
        .find(|agent| agent["id"] == "my-agent")
        .expect("custom agent");
    assert_eq!(custom["source"], "Custom");
    assert_eq!(custom["custom"], true);

    let edited = json!({
        "id": "my-agent",
        "label": "Renamed Agent",
        "command": "sh "
    });
    let (status, value) = send(
        router.clone(),
        json_request("POST", "/__byok-api__/api/acp/agents", edited),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let matches = value["agents"]
        .as_array()
        .expect("agents")
        .iter()
        .filter(|agent| agent["id"] == "my-agent")
        .count();
    assert_eq!(matches, 1);
    assert!(value["agents"]
        .as_array()
        .expect("agents")
        .iter()
        .any(|agent| agent["label"] == "Renamed Agent"));

    let (status, value) = send(
        router.clone(),
        Request::builder()
            .method("DELETE")
            .uri("/__byok-api__/api/acp/agents/my-agent")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!value["agents"]
        .as_array()
        .expect("agents")
        .iter()
        .any(|agent| agent["id"] == "my-agent"));

    let (status, _) = send(
        router,
        Request::builder()
            .method("DELETE")
            .uri("/__byok-api__/api/acp/agents/my-agent")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn invalid_custom_agents_are_rejected() {
    let (_directory, router) = setup().await;
    let missing_command = json!({ "id": "x", "label": "X", "command": "" });
    let (status, value) = send(
        router.clone(),
        json_request("POST", "/__byok-api__/api/acp/agents", missing_command),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(value["message"]
        .as_str()
        .is_some_and(|message| message.contains("命令")));

    let bad_id = json!({ "id": "bad id", "label": "X", "command": "sh" });
    let (status, _) = send(
        router,
        json_request("POST", "/__byok-api__/api/acp/agents", bad_id),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn removed_global_launch_endpoints_are_gone() {
    let (_directory, router) = setup().await;
    let (status, _) = send(
        router,
        Request::builder()
            .uri("/__byok-api__/api/acp/status")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
