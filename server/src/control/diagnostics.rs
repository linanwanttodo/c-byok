//! Exposes captured diagnostics through the local control API.
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    control::ControlService,
    diagnostics::{
        build_report, is_ignorable_renderer_error, issue_url, render_issue, DiagnosticCode,
        DiagnosticContext, DiagnosticEvent, ReportSummary,
    },
    Error, Result,
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportDetail {
    pub summary: ReportSummary,
    pub issue_body: String,
    pub issue_url: String,
    pub diagnostic_json: serde_json::Value,
}

#[derive(Deserialize)]
pub struct FrontendError {
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub stack: Option<String>,
}

pub async fn list(State(service): State<ControlService>) -> Result<Json<Vec<ReportSummary>>> {
    let Some(hub) = service.diagnostics() else {
        return Ok(Json(Vec::new()));
    };
    Ok(Json(hub.reports().await))
}

pub async fn detail(
    State(service): State<ControlService>,
    Path(report_id): Path<String>,
) -> Result<Json<ReportDetail>> {
    let hub = hub(&service)?;
    let summary = hub
        .reports()
        .await
        .into_iter()
        .find(|summary| summary.report_id == report_id)
        .ok_or_else(|| not_found(&report_id))?;
    let report = build_report(hub, &report_id)
        .await
        .map_err(|_| not_found(&report_id))?;
    let draft = render_issue(&report)?;
    let url = issue_url(&hub.config().github_repository, &draft);
    let diagnostic_json = serde_json::to_value(&report)?;
    Ok(Json(ReportDetail {
        summary,
        issue_body: draft.body,
        issue_url: url,
        diagnostic_json,
    }))
}

pub async fn dismiss(
    State(service): State<ControlService>,
    Path(report_id): Path<String>,
) -> Result<StatusCode> {
    let hub = hub(&service)?;
    hub.dismiss(&report_id)
        .await
        .map_err(|_| not_found(&report_id))?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn frontend(
    State(service): State<ControlService>,
    Json(input): Json<FrontendError>,
) -> Result<StatusCode> {
    let hub = hub(&service)?;
    if is_ignorable_renderer_error(&input.message) {
        return Ok(StatusCode::ACCEPTED);
    }
    let code = match input.code.as_str() {
        "CB-UI-001" => DiagnosticCode::UiBoundary,
        _ => DiagnosticCode::UiUnhandled,
    };
    let mut context = DiagnosticContext::new("ui", "renderer");
    context.operation = "renderer".into();
    let mut event = DiagnosticEvent::new(code, input.message.chars().take(200).collect::<String>())
        .with_error(
            "frontend",
            input.message.chars().take(2000).collect::<String>(),
        )
        .with_context(context);
    if let Some(stack) = input.stack {
        event.error_chain = vec![stack.chars().take(4000).collect()];
    }
    hub.record(event);
    Ok(StatusCode::ACCEPTED)
}

fn hub(service: &ControlService) -> Result<&std::sync::Arc<crate::diagnostics::DiagnosticsHub>> {
    service
        .diagnostics()
        .ok_or_else(|| Error::Config("diagnostics are unavailable".into()))
}

fn not_found(report_id: &str) -> Error {
    Error::RunNotFound(format!("diagnostic report {report_id}"))
}
