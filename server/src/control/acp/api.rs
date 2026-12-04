//! ACP 桌面 API：检测本机 Agent、维护自定义 Agent 列表。
//!
//! ACP 的启动与停止属于手机端会话流程（mobile.rs），桌面端只负责列出可用
//! Agent 并持久化用户手动添加的条目。

use axum::{
    extract::{Path, State},
    Json,
};
use serde_json::{json, Value};

use crate::{control::ControlService, Error, Result};

use super::custom::CustomAgent;
use super::detect::{self, DetectedAgent};

pub async fn list_agents(State(service): State<ControlService>) -> Result<Json<Value>> {
    let custom = load_custom(&service).await?;
    let command = service.store().acp_agent_command().await?;
    Ok(Json(agents_payload(custom, command)))
}

pub async fn save_agent(
    State(service): State<ControlService>,
    Json(input): Json<CustomAgent>,
) -> Result<Json<Value>> {
    let agent = input.validate()?;
    let mut custom = load_custom(&service).await?;
    match custom.iter_mut().find(|entry| entry.id == agent.id) {
        Some(existing) => *existing = agent,
        None => custom.push(agent),
    }
    custom.sort_by(|left, right| left.id.cmp(&right.id));
    persist_custom(&service, &custom).await?;
    let command = service.store().acp_agent_command().await?;
    Ok(Json(agents_payload(custom, command)))
}

pub async fn delete_agent(
    State(service): State<ControlService>,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    let id = id.trim();
    let mut custom = load_custom(&service).await?;
    let removed = custom.iter().find(|entry| entry.id == id).cloned();
    let before = custom.len();
    custom.retain(|entry| entry.id != id);
    if custom.len() == before {
        return Err(Error::Config("找不到该自定义 ACP Agent".into()));
    }
    persist_custom(&service, &custom).await?;
    let command = service.store().acp_agent_command().await?;
    if let (Some(removed), Some(current)) = (&removed, &command) {
        // 删掉的正是当前选中的 Agent 时，清掉选择，避免手机继续启动旧命令。
        let line = removed
            .detected(&super::catalog::search_path())
            .command_line();
        if &line == current {
            service.store().set_acp_agent_command(None).await?;
            return Ok(Json(agents_payload(custom, None)));
        }
    }
    Ok(Json(agents_payload(custom, command)))
}

pub(crate) async fn load_custom(service: &ControlService) -> Result<Vec<CustomAgent>> {
    let Some(raw) = service.store().acp_custom_agents().await? else {
        return Ok(Vec::new());
    };
    Ok(serde_json::from_str(&raw).unwrap_or_default())
}

/// mobile 网关侧使用：存储读取失败时退化为空列表，不让 ACP 列表请求失败。
pub(crate) async fn custom_agents(service: &ControlService) -> Vec<CustomAgent> {
    load_custom(service).await.unwrap_or_default()
}

async fn persist_custom(service: &ControlService, agents: &[CustomAgent]) -> Result<()> {
    let value = serde_json::to_string(agents)?;
    service.store().set_acp_custom_agents(&value).await
}

/// 手机端使用：完整 Agent 列表（自动检测 + 自定义）。
pub(crate) fn agents_value(custom: Vec<CustomAgent>, command: Option<String>) -> Value {
    agents_payload(custom, command)
}

/// 按 Agent id 生成启动命令行（手机端选择 Agent 时使用）。
pub(crate) fn command_for_id(custom: Vec<CustomAgent>, id: &str) -> Result<String> {
    let agents = detect::detect_all(custom);
    agents
        .iter()
        .find(|agent| agent.id == id)
        .map(DetectedAgent::command_line)
        .ok_or_else(|| Error::Config("找不到该 ACP Agent，请重新检测".into()))
}

fn agents_payload(custom: Vec<CustomAgent>, command: Option<String>) -> Value {
    let agents = detect::detect_all(custom);
    let selected_id = command.as_deref().and_then(|command| {
        agents
            .iter()
            .find(|agent| agent.command_line() == command)
            .map(|agent| agent.id.clone())
    });
    json!({
        "agents": agents,
        "selected_id": selected_id,
        "command": command,
    })
}
