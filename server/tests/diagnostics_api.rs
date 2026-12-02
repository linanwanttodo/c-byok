#[path = "support/fake_provider.rs"]
mod fake_provider;
#[path = "support/fixtures.rs"]
mod fixtures;

use std::{sync::Arc, time::Duration};

use axum::{
    body::Body,
    http::{Request, StatusCode},
    Router,
};
use cursor_server::{
    control::{self, ControlService},
    diagnostics::{DiagnosticCode, DiagnosticEvent, DiagnosticsConfig, DiagnosticsHub},
    network::NetworkClients,
    plugin::{PluginRegistry, PluginRuntime},
    provider::Provider,
};
use serde_json::{json, Value};
use tower::ServiceExt;

async fn setup() -> (Router, tempfile::TempDir, Arc<DiagnosticsHub>) {
    let (directory, store) = fixtures::temp_store().await;
    let config = DiagnosticsConfig {
        enabled: true,
        github_repository: "linanwanttodo/grok-build-byok".into(),
        retention_days: 7,
        max_events: 200,
        log_window: Duration::from_secs(120),
        data_dir: directory.path().join("diagnostics"),
        app_version: "1.0.6".into(),
    };
    let hub = DiagnosticsHub::new(config, store.clone()).await.unwrap();
    hub.record(
        DiagnosticEvent::new(DiagnosticCode::Sync, "database is locked")
            .with_error("sync", "database is locked"),
    );

    let runtime = PluginRuntime::managed().unwrap();
    let plugins = PluginRegistry::managed(store.clone(), runtime.clone(), "0.1.0".into()).unwrap();
    let provider: Arc<dyn Provider> = Arc::new(fake_provider::FakeProvider::default());
    let clients = NetworkClients::new(store.clone());
    let control = ControlService::new(store, provider, runtime, plugins, clients, false).unwrap();
    control.set_diagnostics(hub.clone());
    (control::api_router(control), directory, hub)
}

async fn send(router: Router, method: &str, path: &str, body: Value) -> (StatusCode, String) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = router.oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

async fn report_id(router: &Router) -> String {
    let (status, body) = send(
        router.clone(),
        "GET",
        "/__byok-api__/api/diagnostics/reports",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let reports: Value = serde_json::from_str(&body).unwrap();
    reports[0]["reportId"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn reports_and_frontend_errors_are_exposed() {
    let (router, _directory, _hub) = setup().await;

    let (status, body) = send(
        router.clone(),
        "GET",
        "/__byok-api__/api/diagnostics/reports",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let reports: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(reports[0]["code"], "CB-SYNC-001");

    let (status, body) = send(
        router.clone(),
        "POST",
        "/__byok-api__/api/diagnostics/frontend",
        json!({"code": "CB-UI-001", "message": "render failed", "stack": "at App"}),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert!(body.is_empty());

    let (status, body) = send(
        router,
        "GET",
        "/__byok-api__/api/diagnostics/reports",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let reports: Value = serde_json::from_str(&body).unwrap();
    assert!(reports
        .as_array()
        .unwrap()
        .iter()
        .any(|report| report["code"] == "CB-UI-001"));
}

#[tokio::test]
async fn detail_returns_the_redacted_report_and_a_local_issue_url() {
    let (router, _directory, _hub) = setup().await;
    let id = report_id(&router).await;

    let (status, body) = send(
        router,
        "GET",
        &format!("/__byok-api__/api/diagnostics/reports/{id}"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let detail: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(detail["summary"]["reportId"], id);
    assert_eq!(detail["diagnosticJson"]["reportId"], id);
    assert_eq!(detail["diagnosticJson"]["errorCode"], "CB-SYNC-001");
    assert!(detail["issueUrl"]
        .as_str()
        .unwrap()
        .starts_with("https://github.com/linanwanttodo/grok-build-byok/issues/new?"));
    assert!(detail["issueBody"]
        .as_str()
        .unwrap()
        .contains("CURSOR_BYOK_DIAGNOSTIC_START"));
}

#[tokio::test]
async fn detail_for_an_unknown_report_is_not_found() {
    let (router, _directory, _hub) = setup().await;
    let (status, _) = send(
        router,
        "GET",
        "/__byok-api__/api/diagnostics/reports/r-missing",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn resize_observer_noise_is_not_recorded() {
    let (router, _directory, _hub) = setup().await;

    for message in [
        "ResizeObserver loop completed with undelivered notifications.",
        "[WebView2] resizeobserver loop limit exceeded",
    ] {
        let (status, _) = send(
            router.clone(),
            "POST",
            "/__byok-api__/api/diagnostics/frontend",
            json!({
                "code": "CB-UI-002",
                "message": message,
                "stack": "at ResizeObserver"
            }),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED);
    }

    let (_, body) = send(
        router,
        "GET",
        "/__byok-api__/api/diagnostics/reports",
        json!({}),
    )
    .await;
    let reports: Value = serde_json::from_str(&body).unwrap();
    assert!(reports
        .as_array()
        .unwrap()
        .iter()
        .all(|report| report["code"] != "CB-UI-002"));
}

#[tokio::test]
async fn dismiss_hides_the_report() {
    let (router, _directory, _hub) = setup().await;
    let id = report_id(&router).await;

    let (status, _) = send(
        router.clone(),
        "POST",
        &format!("/__byok-api__/api/diagnostics/reports/{id}/dismiss"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (_, list) = send(
        router,
        "GET",
        "/__byok-api__/api/diagnostics/reports",
        json!({}),
    )
    .await;
    let reports: Value = serde_json::from_str(&list).unwrap();
    assert!(reports.as_array().unwrap().is_empty());
}
