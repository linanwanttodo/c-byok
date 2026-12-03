//! 脱敏设置与统计接口。

use axum::{extract::State, Json};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{control::ControlService, Result};

#[derive(Deserialize)]
pub struct RedactSettings {
    pub enabled: bool,
}

pub async fn get(State(service): State<ControlService>) -> Result<Json<Value>> {
    Ok(Json(payload(&service).await?))
}

pub async fn update(
    State(service): State<ControlService>,
    Json(settings): Json<RedactSettings>,
) -> Result<Json<Value>> {
    service
        .store()
        .set_redact_enabled(settings.enabled)
        .await?;
    Ok(Json(payload(&service).await?))
}

async fn payload(service: &ControlService) -> Result<Value> {
    let enabled = service.store().redact_enabled().await?;
    let stats = crate::redact::stats();
    Ok(json!({
        "enabled": enabled,
        "total": stats.total,
        "by_kind": stats.by_kind,
    }))
}
