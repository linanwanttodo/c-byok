#[path = "support/fixtures.rs"]
mod fixtures;

use std::{sync::Arc, time::Duration};

use axum::{
    body::Body,
    http::{Request, StatusCode},
    Router,
};
use cursor_server::{
    control,
    network::NetworkClients,
    plugin::{PluginRegistry, PluginRuntime},
    provider::{Provider, ProviderRouter},
};
use tower::ServiceExt;

async fn setup() -> (tempfile::TempDir, Router) {
    let (directory, store) = fixtures::temp_store().await;
    store
        .set_mobile_pairing_token("test-token")
        .await
        .expect("pairing token");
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
    (directory, control::mobile_router(control))
}

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

#[tokio::test]
async fn lan_router_does_not_expose_pairing_secrets() {
    let (_directory, router) = setup().await;
    for path in [
        "/__byok-api__/api/mobile/token",
        "/__byok-api__/api/mobile/pairing-info",
    ] {
        let response = router
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .expect("request");
        assert_eq!(
            response.status(),
            StatusCode::NOT_FOUND,
            "{path} must not be routable on the LAN listener"
        );
    }
}

#[tokio::test]
async fn websocket_authenticates_and_dispatches_requests() {
    let (_directory, router) = setup().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
    let address = listener.local_addr().expect("address");
    tokio::spawn(async move {
        axum::serve(listener, router).await.expect("server");
    });

    let base = format!("ws://{address}/__byok-api__/api/mobile/ws");
    for url in [base.clone(), format!("{base}?token=wrong")] {
        let error = tokio_tungstenite::connect_async(url.as_str())
            .await
            .expect_err("connection must be rejected");
        match error {
            WsError::Http(response) => assert_eq!(response.status(), StatusCode::UNAUTHORIZED),
            other => panic!("unexpected websocket error: {other}"),
        }
    }

    let (mut socket, _) = tokio_tungstenite::connect_async(format!("{base}?token=test-token"))
        .await
        .expect("paired connection");
    let hello = socket.next().await.expect("hello").expect("frame");
    assert!(hello
        .to_text()
        .expect("text")
        .contains("mobile gateway connected"));

    socket
        .send(Message::Text(r#"{"type":"ping","id":7}"#.into()))
        .await
        .expect("send");
    let reply = loop {
        let message = socket.next().await.expect("frame").expect("message");
        let text = message.to_text().expect("text");
        if text.contains("\"id\":7") {
            break text.to_string();
        }
    };
    assert!(reply.contains("pong"), "{reply}");
}
