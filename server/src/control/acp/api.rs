//! ACP 桌面 API：检测本机 Agent、选择启动命令、启动/停止宿主进程。

use axum::{extract::State, Json};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{control::ControlService, Error, Result};

use super::{detect, start as start_agent, status as agent_status, stop as stop_agent};

#[derive(Deserialize)]
pub struct SelectRequest {
    pub id: String,
}

pub async fn list_agents(State(service): State<ControlService>) -> Result<Json<Value>> {
    let command = service.store().acp_agent_command().await?;
    Ok(Json(agents_payload(command)))
}

pub async fn select_agent(
    State(service): State<ControlService>,
    Json(request): Json<SelectRequest>,
) -> Result<Json<Value>> {
    let agents = detect::detect();
    let agent = agents
        .iter()
        .find(|agent| agent.id == request.id)
        .ok_or_else(|| Error::Config("找不到该 ACP Agent，请重新检测".into()))?;
    let command = agent.command_line();
    service
        .store()
        .set_acp_agent_command(Some(&command))
        .await?;
    Ok(Json(agents_payload(Some(command))))
}

pub async fn start(State(service): State<ControlService>) -> Result<Json<Value>> {
    let command = service
        .store()
        .acp_agent_command()
        .await?
        .ok_or_else(|| Error::Config("请先在 ACP 页选择一个 Agent".into()))?;
    let initialize = start_agent(&command).await?;
    Ok(Json(
        json!({ "command": command, "initialize": initialize }),
    ))
}

pub async fn stop() -> Result<Json<Value>> {
    stop_agent().await?;
    Ok(Json(json!({ "running": false })))
}

pub async fn status(State(service): State<ControlService>) -> Result<Json<Value>> {
    let mut status = agent_status().await?;
    status["configured"] = json!(service.store().acp_agent_command().await?);
    Ok(Json(status))
}

pub(crate) fn agents_value(command: Option<String>) -> Value {
    agents_payload(command)
}

/// 按检测条目 id 生成启动命令行（手机端选择 Agent 时使用）。
pub(crate) fn command_for_id(id: &str) -> Result<String> {
    let agents = detect::detect();
    let agent = agents
        .iter()
        .find(|agent| agent.id == id)
        .ok_or_else(|| Error::Config("找不到该 ACP Agent，请重新检测".into()))?;
    Ok(agent.command_line())
}

fn agents_payload(command: Option<String>) -> Value {
    let agents = detect::detect();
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
