//! 统一会话 API：本应用会话与检测到的外部 Agent 会话。
//!
//! 删除只允许作用于本应用保存的会话；外部会话是只读的，不触碰其文件。

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use serde_json::Value;

use crate::{control::ControlService, sessions, Error, Result};

#[derive(Debug, Deserialize)]
pub struct SessionQuery {
    /// 只返回最近 N 天；缺省或 0 表示全部。
    pub days: Option<u32>,
}

pub async fn list(
    State(service): State<ControlService>,
    Query(query): Query<SessionQuery>,
) -> Result<Json<sessions::SessionList>> {
    Ok(Json(sessions::collect(service.store(), query.days).await?))
}

pub async fn remove(
    State(service): State<ControlService>,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    let Some(raw) = service.store().mobile_sessions().await? else {
        return Err(unremovable());
    };
    let mut stored: Vec<Value> = serde_json::from_str(&raw).unwrap_or_default();
    let before = stored.len();
    stored.retain(|session| session.get("id").and_then(Value::as_str) != Some(id.as_str()));
    if stored.len() == before {
        return Err(unremovable());
    }
    service
        .store()
        .set_mobile_sessions(&serde_json::to_string(&stored)?)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn unremovable() -> Error {
    Error::Config("只能删除本应用保存的会话；外部检测到的会话为只读".into())
}
