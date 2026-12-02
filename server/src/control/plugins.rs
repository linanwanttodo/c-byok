//! Exposes plugin discovery, resource lifecycle, model sync, and runtime endpoints.
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};

use crate::{
    plugin::{
        system_prompt::SystemPromptOptions, ImportDirectoryResponse, ImportResponse,
        OAuthBeginResponse, OAuthPollResponse, PluginDescriptor, PluginRuntimeStatus,
    },
    Result,
};

use super::ControlService;

pub async fn list(State(service): State<ControlService>) -> Result<Json<Vec<PluginDescriptor>>> {
    Ok(Json(service.plugins().await))
}

pub async fn import_directory(
    State(service): State<ControlService>,
    Json(request): Json<ImportDirectoryRequest>,
) -> Result<Json<ImportDirectoryResponse>> {
    if request.path.trim().is_empty() {
        return Err(crate::Error::Config("plugin path is required".into()));
    }
    Ok(Json(
        service
            .import_plugin_directory(std::path::Path::new(&request.path))
            .await?,
    ))
}

#[derive(serde::Deserialize)]
pub(super) struct ImportDirectoryRequest {
    path: String,
}

/// Options for the bundled host-driven system-prompt plugin.
pub async fn get_system_prompt_options(
    State(service): State<ControlService>,
) -> Result<Json<SystemPromptOptions>> {
    Ok(Json(service.system_prompt_options().await?))
}

pub async fn update_system_prompt_options(
    State(service): State<ControlService>,
    Json(input): Json<serde_json::Value>,
) -> Result<Json<SystemPromptOptions>> {
    let options = SystemPromptOptions::from_value(input)?;
    service.set_system_prompt_options(options.clone()).await?;
    Ok(Json(options))
}

pub async fn remove(
    State(service): State<ControlService>,
    Path(plugin_id): Path<String>,
) -> Result<StatusCode> {
    service.remove_plugin_configuration(&plugin_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn oauth_begin(
    State(service): State<ControlService>,
    Path((plugin_id, resource_type, method_id)): Path<(String, String, String)>,
) -> Result<Json<OAuthBeginResponse>> {
    Ok(Json(
        service
            .plugin_oauth_begin(&plugin_id, &resource_type, &method_id)
            .await?,
    ))
}

pub async fn oauth_poll(
    State(service): State<ControlService>,
    Path(session_id): Path<String>,
) -> Result<Json<OAuthPollResponse>> {
    Ok(Json(service.plugin_oauth_poll(&session_id).await?))
}

pub async fn import(
    State(service): State<ControlService>,
    Path((plugin_id, resource_type)): Path<(String, String)>,
    Json(files): Json<serde_json::Value>,
) -> Result<Json<ImportResponse>> {
    Ok(Json(
        service
            .plugin_import(&plugin_id, &resource_type, files)
            .await?,
    ))
}

/// 以附件形式返回账号资源导出文件,便于浏览器直接下载。
pub async fn export_resources(
    State(service): State<ControlService>,
    Path((plugin_id, resource_type)): Path<(String, String)>,
) -> Result<axum::response::Response> {
    let value = service
        .plugin_export_resources(&plugin_id, &resource_type)
        .await?;
    let body = serde_json::to_vec_pretty(&value)?;
    let response = axum::response::Response::builder()
        .header(axum::http::header::CONTENT_TYPE, "application/json")
        .header(
            axum::http::header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{plugin_id}-{resource_type}.json\""),
        )
        .body(axum::body::Body::from(body))
        .expect("static export response");
    Ok(response)
}

pub async fn refresh_resource(
    State(service): State<ControlService>,
    Path((plugin_id, resource_type, resource_id)): Path<(String, String, String)>,
) -> Result<StatusCode> {
    service
        .plugin_refresh_resource(&plugin_id, &resource_type, &resource_id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn action(
    State(service): State<ControlService>,
    Path((plugin_id, resource_type, resource_id, action_id)): Path<(
        String,
        String,
        String,
        String,
    )>,
    Json(input): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>> {
    Ok(Json(
        service
            .plugin_resource_action(&plugin_id, &resource_type, &resource_id, &action_id, input)
            .await?,
    ))
}

pub async fn delete_resource(
    State(service): State<ControlService>,
    Path((plugin_id, resource_type, resource_id)): Path<(String, String, String)>,
) -> Result<StatusCode> {
    service
        .plugin_delete_resource(&plugin_id, &resource_type, &resource_id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn sync_models(
    State(service): State<ControlService>,
    Path((plugin_id, provider_id)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>> {
    let count = service.plugin_sync_models(&plugin_id, &provider_id).await?;
    Ok(Json(serde_json::json!({ "models": count })))
}

pub async fn set_model_enabled(
    State(service): State<ControlService>,
    Path((plugin_id, provider_id)): Path<(String, String)>,
    Json(input): Json<serde_json::Value>,
) -> Result<StatusCode> {
    let model_id = input
        .get("modelId")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| crate::Error::Config("modelId must be a string".into()))?;
    let enabled = input
        .get("enabled")
        .and_then(serde_json::Value::as_bool)
        .ok_or_else(|| crate::Error::Config("enabled must be a boolean".into()))?;
    service
        .plugin_set_model_enabled(&plugin_id, &provider_id, model_id, enabled)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn runtime_status(
    State(service): State<ControlService>,
) -> Result<Json<PluginRuntimeStatus>> {
    Ok(Json(service.plugin_runtime_status()))
}

pub async fn initialize_runtime(
    State(service): State<ControlService>,
) -> Result<Json<PluginRuntimeStatus>> {
    Ok(Json(service.initialize_plugin_runtime()))
}

pub async fn cancel_runtime_initialization(
    State(service): State<ControlService>,
) -> Result<Json<PluginRuntimeStatus>> {
    Ok(Json(service.cancel_plugin_runtime_initialization()))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::{
        body::{to_bytes, Body},
        http::{header, Request, StatusCode},
        Router,
    };
    use tower::ServiceExt;

    use crate::{
        control::api_router,
        model::ModelInvocation,
        network::NetworkClients,
        plugin::{PluginRegistry, PluginRuntime},
        provider::{Provider, ProviderStream},
        store::Store,
    };
    use tokio_util::sync::CancellationToken;

    use super::ControlService;

    struct EmptyProvider;

    impl Provider for EmptyProvider {
        fn stream(
            &self,
            _invocation: ModelInvocation,
            _cancellation: CancellationToken,
        ) -> ProviderStream {
            Box::pin(futures_util::stream::empty())
        }
    }

    async fn app() -> (Router, tempfile::TempDir) {
        let directory = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", directory.path().join("test.db").display());
        let store = Store::connect(&url).await.unwrap();
        let runtime = PluginRuntime::for_test(directory.path().join("runtime")).unwrap();
        let plugins = PluginRegistry::for_test(store.clone(), directory.path()).unwrap();
        let service = ControlService::new(
            store.clone(),
            Arc::new(EmptyProvider),
            runtime,
            plugins,
            NetworkClients::new(store),
            false,
        )
        .unwrap();
        (api_router(service), directory)
    }

    async fn send(app: &Router, request: Request<Body>) -> (StatusCode, serde_json::Value) {
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let json = serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null);
        (status, json)
    }

    async fn get_options(app: &Router) -> (StatusCode, serde_json::Value) {
        send(
            app,
            Request::get("/__byok-api__/api/plugins/system-prompt/options")
                .body(Body::empty())
                .unwrap(),
        )
        .await
    }

    async fn put_options(app: &Router, body: serde_json::Value) -> (StatusCode, serde_json::Value) {
        send(
            app,
            Request::put("/__byok-api__/api/plugins/system-prompt/options")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
    }

    #[tokio::test]
    async fn system_prompt_options_round_trip_through_the_control_api() {
        let (app, _directory) = app().await;

        let (status, default) = get_options(&app).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            default,
            serde_json::json!({
                "system_prompt": "",
                "override": false,
                "position": "append",
                "agents": [],
                "models": []
            })
        );

        let saved = serde_json::json!({
            "system_prompt": "Be brief.",
            "override": true,
            "position": "prepend",
            "agents": ["cursor"],
            "models": ["gemini-3.8-flash"]
        });
        let (status, body) = put_options(&app, saved.clone()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, saved);

        let (status, body) = get_options(&app).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, saved);
    }

    #[tokio::test]
    async fn system_prompt_options_reject_invalid_types_and_positions() {
        let (app, _directory) = app().await;

        let (status, _) = put_options(
            &app,
            serde_json::json!({ "system_prompt": "Be brief.", "position": "middle" }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        let (status, _) = put_options(
            &app,
            serde_json::json!({ "system_prompt": "Be brief.", "override": "yes" }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    fn write_plugin_source(directory: &std::path::Path, id: &str, name: &str) {
        std::fs::create_dir_all(directory.join("assets")).unwrap();
        std::fs::write(
            directory.join("plugin.json"),
            format!(
                r#"{{
                  "apiVersion": 1,
                  "id": "{id}",
                  "name": "{name}",
                  "version": "0.1.0",
                  "icon": "assets/icon.svg",
                  "entry": "main.ts"
                }}"#
            ),
        )
        .unwrap();
        std::fs::write(directory.join("main.ts"), "export {}\n").unwrap();
        std::fs::write(
            directory.join("assets/icon.svg"),
            "<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
        )
        .unwrap();
    }

    async fn import_directory(
        app: &Router,
        path: &std::path::Path,
    ) -> (StatusCode, serde_json::Value) {
        send(
            app,
            Request::post("/__byok-api__/api/plugins/import-directory")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::json!({ "path": path }).to_string()))
                .unwrap(),
        )
        .await
    }

    #[tokio::test]
    async fn imports_a_plugin_directory_through_the_control_api() {
        let (app, directory) = app().await;
        let source = directory.path().join("source-plugin");
        write_plugin_source(&source, "example.user.plugin", "Example");

        let (status, body) = import_directory(&app, &source).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body,
            serde_json::json!({ "id": "example.user.plugin", "name": "Example" })
        );

        let (status, plugins) = send(
            &app,
            Request::get("/__byok-api__/api/plugins")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(plugins
            .as_array()
            .unwrap()
            .iter()
            .any(|plugin| plugin["id"] == "example.user.plugin"));
    }

    #[tokio::test]
    async fn import_directory_rejects_a_missing_entry() {
        let (app, directory) = app().await;
        let source = directory.path().join("broken-plugin");
        write_plugin_source(&source, "example.broken.plugin", "Broken");
        std::fs::remove_file(source.join("main.ts")).unwrap();

        let (status, _) = import_directory(&app, &source).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}
