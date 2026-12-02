//! Implements model alias endpoints.
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    alias::{Alias, AliasInput},
    Error, Result,
};

use super::ControlService;

#[derive(Clone, Debug, Serialize)]
pub struct AliasTargetView {
    pub model_hash: String,
    pub display_name: Option<String>,
    pub available: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct AliasView {
    #[serde(flatten)]
    pub alias: Alias,
    /// Raw target hashes in priority order; mirrors `alias.config.targets`.
    pub target_hashes: Vec<String>,
    /// Resolved targets in priority order.
    pub targets: Vec<AliasTargetView>,
    /// The alias can serve requests when at least one target exists.
    pub available: bool,
}

#[derive(Deserialize)]
pub struct AliasTargets {
    pub targets: Vec<String>,
}

impl ControlService {
    pub async fn aliases(&self) -> Result<Vec<AliasView>> {
        let aliases = self.store().aliases().await?;
        let mut views = Vec::with_capacity(aliases.len());
        for alias in aliases {
            views.push(self.alias_view(alias).await?);
        }
        Ok(views)
    }

    pub async fn alias_view(&self, alias: Alias) -> Result<AliasView> {
        let mut targets = Vec::with_capacity(alias.config.targets.len());
        for target in &alias.config.targets {
            let model = self.store().model(target).await?;
            targets.push(AliasTargetView {
                model_hash: target.clone(),
                display_name: model.as_ref().map(|model| model.display_name.clone()),
                available: model.is_some(),
            });
        }
        let available = targets.iter().any(|target| target.available);
        let target_hashes = alias.config.targets.clone();
        Ok(AliasView {
            alias,
            target_hashes,
            targets,
            available,
        })
    }

    pub async fn save_alias(&self, id: Option<&str>, input: &AliasInput) -> Result<Alias> {
        self.store().save_alias(id, input).await
    }

    pub async fn delete_alias(&self, id: &str) -> Result<()> {
        self.store().delete_alias(id).await
    }

    /// Replaces the target list of an alias; the order is the priority.
    pub async fn reorder_alias_targets(&self, id: &str, targets: Vec<String>) -> Result<Alias> {
        let alias = self
            .store()
            .alias(id)
            .await?
            .ok_or_else(|| Error::RunNotFound(format!("alias {id}")))?;
        let mut input = alias.config.clone();
        input.targets = targets;
        self.store().save_alias(Some(id), &input).await
    }
}

pub async fn list(State(service): State<ControlService>) -> Result<Json<Vec<AliasView>>> {
    Ok(Json(service.aliases().await?))
}

pub async fn create(
    State(service): State<ControlService>,
    Json(input): Json<AliasInput>,
) -> Result<(StatusCode, Json<Alias>)> {
    Ok((
        StatusCode::CREATED,
        Json(service.save_alias(None, &input).await?),
    ))
}

pub async fn update(
    State(service): State<ControlService>,
    Path(id): Path<String>,
    Json(input): Json<AliasInput>,
) -> Result<Json<Alias>> {
    Ok(Json(service.save_alias(Some(&id), &input).await?))
}

pub async fn remove(
    State(service): State<ControlService>,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    service.delete_alias(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn reorder_targets(
    State(service): State<ControlService>,
    Path(id): Path<String>,
    Json(input): Json<AliasTargets>,
) -> Result<Json<Alias>> {
    Ok(Json(
        service.reorder_alias_targets(&id, input.targets).await?,
    ))
}
