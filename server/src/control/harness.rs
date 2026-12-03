//! Implements local application control endpoints.
use axum::{extract::State, Json};

use crate::{
    local_app::{CursorHarnessStatus, SetEnabled},
    Result,
};

use super::ControlService;

pub async fn status(State(service): State<ControlService>) -> Result<Json<CursorHarnessStatus>> {
    Ok(Json(service.cursor_harness().status().await?))
}

pub async fn initialize_ca(
    State(service): State<ControlService>,
) -> Result<Json<CursorHarnessStatus>> {
    Ok(Json(service.cursor_harness().initialize_ca().await?))
}

pub async fn set_enabled(
    State(service): State<ControlService>,
    Json(input): Json<SetEnabled>,
) -> Result<Json<CursorHarnessStatus>> {
    Ok(Json(
        service.cursor_harness().set_enabled(input.enabled).await?,
    ))
}

pub async fn sync_model_cache(State(service): State<ControlService>) -> Result<Json<()>> {
    service.sync_cursor_model_cache().await?;
    Ok(Json(()))
}

pub async fn restart_cursor(
    State(service): State<ControlService>,
) -> Result<Json<CursorHarnessStatus>> {
    service.cursor_harness().restart_cursor().await?;
    Ok(Json(service.cursor_harness().status().await?))
}

pub async fn cursor_patch_status() -> Json<crate::local_app::cursor_patch::CursorPatchStatus> {
    Json(crate::local_app::cursor_patch::status())
}

pub async fn apply_cursor_patch(
    State(service): State<ControlService>,
) -> Result<Json<crate::local_app::cursor_patch::CursorPatchStatus>> {
    let status = tokio::task::spawn_blocking(crate::local_app::cursor_patch::apply_elevated)
        .await
        .map_err(|error| crate::Error::Config(format!("cursor patch task failed: {error}")))??;
    // argv.json 持久携带 test-backend-url：双击图标启动（无 CLI 参数）时
    // 注入键才有值，Agent 与模型目录才能落到本地服务。
    let service_url = format!(
        "http://127.0.0.1:{}",
        service.store().port_settings().await?.service_port
    );
    crate::local_app::cursor_patch::write_argv_entry(&service_url)?;
    Ok(Json(status))
}

pub async fn remove_cursor_patch(
    State(_service): State<ControlService>,
) -> Result<Json<crate::local_app::cursor_patch::CursorPatchStatus>> {
    let status = tokio::task::spawn_blocking(crate::local_app::cursor_patch::unpatch_elevated)
        .await
        .map_err(|error| crate::Error::Config(format!("cursor patch task failed: {error}")))??;
    crate::local_app::cursor_patch::remove_argv_entry()?;
    Ok(Json(status))
}

pub async fn version_keeper_status() -> Json<crate::local_app::version_keeper::VersionKeeperStatus>
{
    Json(crate::local_app::version_keeper::status())
}

#[derive(serde::Deserialize)]
pub struct VersionKeeperInput {
    pub held: bool,
}

pub async fn set_version_keeper(
    Json(input): Json<VersionKeeperInput>,
) -> Result<Json<crate::local_app::version_keeper::VersionKeeperStatus>> {
    let status =
        tokio::task::spawn_blocking(move || crate::local_app::version_keeper::set_held(input.held))
            .await
            .map_err(|error| {
                crate::Error::Config(format!("version keeper task failed: {error}"))
            })??;
    Ok(Json(status))
}
