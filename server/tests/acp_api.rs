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

async fn json_body(router: Router, request: Request<Body>) -> Value {
    let response = router.oneshot(request).await.expect("request");
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    serde_json::from_slice(&body).expect("json")
}

#[tokio::test]
async fn agents_endpoint_lists_detected_agents() {
    let (_directory, router) = setup().await;
    let value = json_body(
        router,
        Request::builder()
            .uri("/__byok-api__/api/acp/agents")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let agents = value["agents"].as_array().expect("agents array");
    for agent in agents {
        assert!(agent["id"].is_string());
        assert!(agent["label"].is_string());
        assert!(agent["command"].is_string());
        assert!(agent["source"].is_string());
        assert!(agent["available"].is_boolean());
    }
    assert!(value["selected_id"].is_null() || value["selected_id"].is_string());
}

#[tokio::test]
async fn selection_round_trips_through_the_detected_agents() {
    let (_directory, router) = setup().await;
    let listed = json_body(
        router.clone(),
        Request::builder()
            .uri("/__byok-api__/api/acp/agents")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let Some(agent) = listed["agents"]
        .as_array()
        .and_then(|agents| agents.iter().find(|agent| agent["available"] == true))
    else {
        return;
    };
    let id = agent["id"].as_str().expect("id").to_owned();
    let selected = json_body(
        router,
        Request::builder()
            .method("PUT")
            .uri("/__byok-api__/api/acp/selection")
            .header("content-type", "application/json")
            .body(Body::from(json!({ "id": id }).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(selected["selected_id"], Value::String(id));
    assert!(selected["command"]
        .as_str()
        .is_some_and(|value| !value.is_empty()));
}

#[tokio::test]
async fn status_reports_idle_host() {
    let (_directory, router) = setup().await;
    let value = json_body(
        router,
        Request::builder()
            .uri("/__byok-api__/api/acp/status")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(value["running"], json!(false));
}
