//! Publishes the configured model catalog to Cursor.
use axum::{
    body::{Body, Bytes},
    extract::{Extension, State},
    http::{header, HeaderValue, Request, Response, StatusCode},
};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use bytes::{BufMut, BytesMut};
use prost::Message;

use crate::{
    api::cursor::proxy::{self, CursorProxy},
    config,
    cursor::{
        protocol::{
            connect::{self, COMPRESSION_FLAG},
            proto::agent::v1 as agent,
        },
        services::official_catalog::OfficialCatalog,
        transport::TransportRegistry,
    },
    model::{format_token_count, parse_token_count, ModelConfig},
    plugin::PluginModelDescriptor,
    Error, Result,
};

const CATALOG_CACHE_DIR: &str = "cache";
const CATALOG_CACHE_FILE: &str = "cursor-available-models.pb";
/// 目录中 Auto 入口的模型名;只在开启 Auto 使用自定义模型时发布。
const AUTO_MODEL_NAME: &str = "auto";

/// Last successfully merged `AvailableModels` body (official models plus BYOK
/// additions). Cursor filters `aiSettings.modelOverrideDisabled` to the IDs in
/// each catalog response, so answering a transient upstream failure with a
/// local-only catalog makes it silently forget every hidden official model.
///
/// The cache is persisted because an app restart would otherwise lose the last
/// complete catalog; the first request after a restart can fail before a new
/// complete catalog is fetched, which is exactly when Cursor prunes the user's
/// hidden-model choices.
static LAST_COMPLETE_CATALOG: std::sync::Mutex<Option<Bytes>> = std::sync::Mutex::new(None);
static CATALOG_TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, PartialEq, Message)]
struct AvailableModelsAddition {
    #[prost(string, repeated, tag = "1")]
    model_names: Vec<String>,
    #[prost(message, repeated, tag = "2")]
    models: Vec<AvailableModel>,
}

#[derive(Clone, PartialEq, Message)]
struct AvailableModel {
    #[prost(string, tag = "1")]
    name: String,
    #[prost(bool, tag = "2")]
    default_on: bool,
    #[prost(bool, optional, tag = "5")]
    supports_agent: Option<bool>,
    #[prost(int32, optional, tag = "6")]
    degradation_status: Option<i32>,
    #[prost(message, optional, tag = "8")]
    tooltip_data: Option<TooltipData>,
    #[prost(bool, optional, tag = "9")]
    supports_thinking: Option<bool>,
    #[prost(bool, optional, tag = "10")]
    supports_images: Option<bool>,
    #[prost(bool, optional, tag = "14")]
    supports_max_mode: Option<bool>,
    #[prost(string, optional, tag = "17")]
    client_display_name: Option<String>,
    #[prost(string, optional, tag = "18")]
    server_model_name: Option<String>,
    #[prost(bool, optional, tag = "19")]
    supports_non_max_mode: Option<bool>,
    #[prost(message, optional, tag = "20")]
    tooltip_data_for_max_mode: Option<TooltipData>,
    #[prost(bool, optional, tag = "21")]
    is_recommended_for_background_composer: Option<bool>,
    #[prost(bool, optional, tag = "22")]
    supports_plan_mode: Option<bool>,
    #[prost(string, optional, tag = "24")]
    inputbox_short_model_name: Option<String>,
    #[prost(bool, optional, tag = "25")]
    supports_sandboxing: Option<bool>,
    #[prost(bool, optional, tag = "26")]
    supports_cmd_k: Option<bool>,
    #[prost(message, repeated, tag = "29")]
    parameter_definitions: Vec<ModelParameterDefinition>,
    #[prost(message, repeated, tag = "30")]
    variants: Vec<ModelVariant>,
    #[prost(string, repeated, tag = "36")]
    legacy_slugs: Vec<String>,
    #[prost(int32, optional, tag = "38")]
    named_model_section_index: Option<i32>,
    #[prost(string, optional, tag = "41")]
    vendor_name: Option<String>,
    #[prost(message, optional, tag = "42")]
    vendor: Option<AvailableModelVendor>,
    #[prost(message, repeated, tag = "48")]
    model_picker_badges: Vec<ModelPickerBadge>,
}

#[derive(Clone, PartialEq, Message)]
struct TooltipData {
    #[prost(string, optional, tag = "7")]
    markdown_content: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
struct ModelParameterDefinition {
    #[prost(string, tag = "1")]
    id: String,
    #[prost(string, tag = "2")]
    name: String,
    #[prost(string, optional, tag = "3")]
    markdown_tooltip: Option<String>,
    #[prost(message, optional, tag = "4")]
    parameter_type: Option<ModelParameterType>,
    #[prost(bool, optional, tag = "5")]
    is_cycleable_by_hotkey: Option<bool>,
}

#[derive(Clone, PartialEq, Message)]
struct ModelParameterType {
    #[prost(message, optional, tag = "1")]
    boolean_parameter: Option<BooleanParameter>,
    #[prost(message, optional, tag = "2")]
    enum_parameter: Option<EnumParameter>,
}

#[derive(Clone, PartialEq, Message)]
struct BooleanParameter {
    #[prost(message, repeated, tag = "1")]
    values: Vec<BooleanParameterValue>,
}

#[derive(Clone, PartialEq, Message)]
struct BooleanParameterValue {
    #[prost(string, tag = "1")]
    value: String,
    #[prost(string, optional, tag = "2")]
    display_name: Option<String>,
    #[prost(bool, optional, tag = "3")]
    increases_model_cost: Option<bool>,
}

#[derive(Clone, PartialEq, Message)]
struct EnumParameter {
    #[prost(message, repeated, tag = "1")]
    values: Vec<EnumParameterValue>,
}

#[derive(Clone, PartialEq, Message)]
struct EnumParameterValue {
    #[prost(string, tag = "1")]
    value: String,
    #[prost(string, optional, tag = "2")]
    display_name: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
struct ModelVariant {
    #[prost(message, repeated, tag = "1")]
    parameter_values: Vec<ModelParameterValue>,
    #[prost(string, tag = "2")]
    display_name: String,
    #[prost(bool, tag = "3")]
    is_max_mode: bool,
    #[prost(bool, optional, tag = "4")]
    is_default_max_config: Option<bool>,
    #[prost(bool, optional, tag = "5")]
    is_default_non_max_config: Option<bool>,
    #[prost(message, optional, tag = "6")]
    tooltip_data: Option<TooltipData>,
    #[prost(string, optional, tag = "8")]
    display_name_outside_picker: Option<String>,
    #[prost(string, optional, tag = "9")]
    variant_string_representation: Option<String>,
    #[prost(string, optional, tag = "11")]
    legacy_slug: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
struct ModelParameterValue {
    #[prost(string, tag = "1")]
    id: String,
    #[prost(string, tag = "2")]
    value: String,
}

#[derive(Clone, PartialEq, Message)]
struct ModelPickerBadge {
    #[prost(string, tag = "1")]
    label: String,
    #[prost(int32, tag = "2")]
    variant: i32,
    #[prost(bool, tag = "3")]
    dismiss_on_selection: bool,
}

#[derive(Clone, PartialEq, Message)]
struct AvailableModelVendor {
    #[prost(int32, tag = "1")]
    id: i32,
    #[prost(string, tag = "2")]
    display_name: String,
}

#[derive(Clone, PartialEq, Message)]
struct UsableModelsAddition {
    #[prost(message, repeated, tag = "1")]
    models: Vec<agent::ModelDetails>,
}

#[derive(Clone, PartialEq, Message)]
struct DefaultModelResponse {
    #[prost(string, tag = "1")]
    model: String,
    #[prost(string, tag = "2")]
    thinking_model: String,
    #[prost(bool, tag = "3")]
    max_mode: bool,
    #[prost(string, tag = "4")]
    next_default_set_date: String,
}

#[derive(Clone, PartialEq, Message)]
struct DefaultModelNudgeDataResponse {
    #[prost(string, tag = "1")]
    nudge_date: String,
    #[prost(bool, tag = "2")]
    should_default_switch_on_new_chat: bool,
    #[prost(string, repeated, tag = "3")]
    models_with_no_default_switch: Vec<String>,
    #[prost(string, tag = "4")]
    conversion_model_override: String,
}

const CLI_LOCAL_MODEL_API_KEY: &str = "cursor-byok-local";

const CONTEXTS: [(&str, &str); 5] = [
    ("200k", "200K"),
    ("356k", "356K"),
    ("500k", "500K"),
    ("800k", "800K"),
    ("1m", "1M"),
];
const EFFORTS: [(&str, &str); 5] = [
    ("low", "Low"),
    ("medium", "Medium"),
    ("high", "High"),
    ("xhigh", "Extra High"),
    ("max", "Max"),
];
const DEFAULT_CONTEXT: &str = "200k";

fn context_options(context_window_tokens: Option<u64>) -> Vec<(String, String)> {
    let mut contexts = CONTEXTS
        .into_iter()
        .map(|(value, display_name)| (value.to_owned(), display_name.to_owned()))
        .collect::<Vec<_>>();
    if let Some(tokens) = context_window_tokens {
        let value = tokens.to_string();
        let duplicate = contexts
            .iter()
            .any(|(existing, _)| parse_token_count(existing) == Some(tokens));
        if !duplicate {
            contexts.push((value, format!("{} (Custom)", format_token_count(tokens))));
        }
    }
    contexts
}

pub async fn available_models(
    State(registry): State<TransportRegistry>,
    Extension(proxy): Extension<CursorProxy>,
    Extension(catalog): Extension<OfficialCatalog>,
    request: Request<Body>,
) -> Result<Response<Body>> {
    let token = OfficialCatalog::token_key(request.headers());
    let models = registry.store().models().await?;
    let plugin_models = match registry.plugins() {
        Some(plugins) => plugins.configured_models().await,
        None => Vec::new(),
    };
    tracing::info!(
        model_count = models.len(),
        plugin_model_count = plugin_models.len(),
        "appending BYOK models to Cursor AvailableModels"
    );
    let mut available_models = models.iter().map(available_model).collect::<Vec<_>>();
    available_models.extend(plugin_models.iter().map(available_plugin_model));
    if registry
        .store()
        .auto_routing_settings()
        .await
        .unwrap_or_default()
        .auto_uses_custom
    {
        let configured = registry.store().default_model_id().await?;
        if let Some(auto_entry) =
            auto_available_model(&models, &plugin_models, configured.as_deref())
        {
            available_models.push(auto_entry);
        }
    }
    let local = AvailableModelsAddition {
        model_names: models
            .iter()
            .map(|model| model.model_hash.clone())
            .chain(plugin_models.iter().map(|model| model.id.clone()))
            .collect(),
        models: available_models,
    }
    .encode_to_vec();
    match proxy::forward_buffered(&proxy, request).await {
        Ok(upstream) if upstream.status.is_success() => {
            if let Ok((_, payload)) = unary_payload(&upstream.body) {
                let byok_hashes = models
                    .iter()
                    .map(|model| model.model_hash.clone())
                    .collect::<std::collections::HashSet<_>>();
                if let Ok(slugs) = super::official_catalog::slugs_from_available_models_payload(
                    &payload,
                    &byok_hashes,
                ) {
                    catalog.remember_available_models(token, slugs);
                }
            }
            match merge_response(upstream, local) {
                Ok((response, body, upstream_models)) => {
                    if upstream_models {
                        remember_catalog(&body);
                        Ok(response)
                    } else if let Some(cached) = cached_catalog() {
                        tracing::warn!(
                            "Cursor AvailableModels returned no models; serving last complete catalog"
                        );
                        Ok(local_response(cached.to_vec()))
                    } else {
                        Err(missing_catalog_error())
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "Cursor AvailableModels merge failed");
                    Ok(local_response(fallback_catalog_body(cached_catalog())?))
                }
            }
        }
        Ok(upstream) => {
            tracing::warn!(
                status = %upstream.status,
                "Cursor AvailableModels upstream rejected request"
            );
            Ok(local_response(fallback_catalog_body(cached_catalog())?))
        }
        Err(error) => {
            tracing::warn!(%error, "Cursor AvailableModels upstream unavailable");
            Ok(local_response(fallback_catalog_body(cached_catalog())?))
        }
    }
}

pub async fn usable_models(
    State(registry): State<TransportRegistry>,
    Extension(proxy): Extension<CursorProxy>,
    request: Request<Body>,
) -> Result<Response<Body>> {
    let models = registry.store().models().await?;
    let plugin_models = match registry.plugins() {
        Some(plugins) => plugins.configured_models().await,
        None => Vec::new(),
    };
    tracing::info!(
        model_count = models.len(),
        plugin_model_count = plugin_models.len(),
        "appending BYOK models to Cursor GetUsableModels"
    );
    let local = UsableModelsAddition {
        models: models
            .iter()
            .map(usable_model)
            .chain(plugin_models.iter().map(usable_plugin_model))
            .collect(),
    }
    .encode_to_vec();
    match proxy::forward_buffered(&proxy, request).await {
        Ok(upstream) if upstream.status.is_success() => {
            merge_response(upstream, local).map(|(response, _, _)| response)
        }
        Ok(upstream) => {
            tracing::warn!(
                status = %upstream.status,
                "Cursor GetUsableModels upstream rejected request; using local catalog"
            );
            Ok(local_response(local))
        }
        Err(error) => {
            tracing::warn!(%error, "Cursor GetUsableModels upstream unavailable; using local catalog");
            Ok(local_response(local))
        }
    }
}

pub async fn default_model_for_cli(
    State(registry): State<TransportRegistry>,
) -> Result<Response<Body>> {
    let models = registry.store().models().await?;
    let configured = registry.store().default_model_id().await?;
    let plugin_models = configured_plugin_models(&registry).await;
    Ok(local_response(
        agent::GetDefaultModelForCliResponse {
            model: default_model_details(&models, &plugin_models, configured.as_deref()),
        }
        .encode_to_vec(),
    ))
}

pub async fn default_model(State(registry): State<TransportRegistry>) -> Result<Response<Body>> {
    let models = registry.store().models().await?;
    let configured = registry.store().default_model_id().await?;
    let plugin_models = configured_plugin_models(&registry).await;
    Ok(local_response(
        default_model_response(&models, &plugin_models, configured.as_deref()).encode_to_vec(),
    ))
}

pub async fn default_model_nudge(
    State(registry): State<TransportRegistry>,
) -> Result<Response<Body>> {
    let models = registry.store().models().await?;
    let plugin_models = configured_plugin_models(&registry).await;
    Ok(local_response(
        default_model_nudge_response(&models, &plugin_models).encode_to_vec(),
    ))
}

pub async fn get_allowed_model_intents(
    State(registry): State<TransportRegistry>,
) -> Result<Response<Body>> {
    let models = registry.store().models().await?;
    let plugin_models = configured_plugin_models(&registry).await;
    Ok(local_response(
        agent::GetAllowedModelIntentsResponse {
            model_intents: allowed_model_intents(&models, &plugin_models),
        }
        .encode_to_vec(),
    ))
}

/// `GetAllowedModelIntents` 的固定意图列表:三个标准意图(Cursor 客户端的
/// Auto 快速/均衡/推理档位)加上每个 BYOK 模型的 hash,让 Auto 拾取器能
/// 看到全部已配置模型。意图到具体模型的解析是后续服务端工作。
fn allowed_model_intents(
    models: &[ModelConfig],
    plugin_models: &[PluginModelDescriptor],
) -> Vec<String> {
    const STANDARD_INTENTS: [&str; 3] = ["fast", "balanced", "reasoning"];
    STANDARD_INTENTS
        .into_iter()
        .map(str::to_owned)
        .chain(
            models
                .iter()
                .map(|model| model.model_hash.clone())
                .chain(plugin_models.iter().map(|model| model.id.clone())),
        )
        .collect()
}

async fn configured_plugin_models(registry: &TransportRegistry) -> Vec<PluginModelDescriptor> {
    match registry.plugins() {
        Some(plugins) => plugins.configured_models().await,
        None => Vec::new(),
    }
}

fn default_model_details(
    models: &[ModelConfig],
    plugin_models: &[PluginModelDescriptor],
    configured: Option<&str>,
) -> Option<agent::ModelDetails> {
    if let Some(configured) = configured {
        if let Some(model) = models.iter().find(|model| model.model_hash == configured) {
            return Some(usable_model(model));
        }
        if let Some(model) = plugin_models.iter().find(|model| model.id == configured) {
            return Some(usable_plugin_model(model));
        }
    }
    models
        .first()
        .map(usable_model)
        .or_else(|| plugin_models.first().map(usable_plugin_model))
}

fn default_model_id<'a>(
    models: &'a [ModelConfig],
    plugin_models: &'a [PluginModelDescriptor],
    configured: Option<&str>,
) -> &'a str {
    if let Some(configured) = configured {
        if let Some(model) = models.iter().find(|model| model.model_hash == configured) {
            return model.model_hash.as_str();
        }
        if let Some(model) = plugin_models.iter().find(|model| model.id == configured) {
            return model.id.as_str();
        }
    }
    models
        .first()
        .map(|model| model.model_hash.as_str())
        .or_else(|| plugin_models.first().map(|model| model.id.as_str()))
        .unwrap_or_default()
}

fn default_model_response(
    models: &[ModelConfig],
    plugin_models: &[PluginModelDescriptor],
    configured: Option<&str>,
) -> DefaultModelResponse {
    let model = default_model_id(models, plugin_models, configured).to_owned();
    DefaultModelResponse {
        thinking_model: model.clone(),
        model,
        max_mode: false,
        next_default_set_date: String::new(),
    }
}

fn default_model_nudge_response(
    models: &[ModelConfig],
    plugin_models: &[PluginModelDescriptor],
) -> DefaultModelNudgeDataResponse {
    DefaultModelNudgeDataResponse {
        nudge_date: "0".into(),
        should_default_switch_on_new_chat: false,
        models_with_no_default_switch: models
            .iter()
            .map(|model| model.model_hash.clone())
            .chain(plugin_models.iter().map(|model| model.id.clone()))
            .collect(),
        conversion_model_override: String::new(),
    }
}

fn merge_response(
    upstream: proxy::BufferedResponse,
    extra: Vec<u8>,
) -> Result<(Response<Body>, Bytes, bool)> {
    let (framed, payload) = match unary_payload(&upstream.body) {
        Ok(value) => value,
        Err(error) => {
            tracing::warn!(
                %error,
                "Cursor model catalog frame unsupported for BYOK merge; failing open with upstream response"
            );
            let body = upstream.body.clone();
            return Ok((upstream.into_response(), body, false));
        }
    };
    // `model_names` (field 1) is empty in real Cursor responses; the catalog
    // itself is the repeated `models` field (2).
    let upstream_models = !top_level_models(&payload).is_empty();
    let body = if framed {
        let mut merged = BytesMut::with_capacity(5 + payload.len() + extra.len());
        merged.put_u8(0);
        merged.put_u32((payload.len() + extra.len()) as u32);
        merged.extend_from_slice(&payload);
        merged.extend_from_slice(&extra);
        merged.freeze()
    } else {
        let mut merged = BytesMut::with_capacity(payload.len() + extra.len());
        merged.extend_from_slice(&payload);
        merged.extend_from_slice(&extra);
        merged.freeze()
    };
    let response = upstream.with_body(body.clone());
    Ok((response, body, upstream_models))
}

fn remember_catalog(body: &Bytes) {
    match LAST_COMPLETE_CATALOG.lock() {
        Ok(mut cached) => *cached = Some(body.clone()),
        Err(error) => tracing::warn!(%error, "Cursor catalog cache lock poisoned"),
    }
    let Some(path) = catalog_cache_path() else {
        return;
    };
    if let Err(error) = write_catalog(&path, body) {
        tracing::warn!(
            %error,
            path = %path.display(),
            "failed to persist the complete Cursor catalog"
        );
    }
}

fn cached_catalog() -> Option<Bytes> {
    if let Ok(cached) = LAST_COMPLETE_CATALOG.lock() {
        if let Some(body) = cached.as_ref() {
            return Some(body.clone());
        }
    }
    let path = catalog_cache_path()?;
    match read_catalog(&path) {
        Ok(Some(body)) => {
            tracing::info!(
                bytes = body.len(),
                path = %path.display(),
                "loaded the persisted complete Cursor catalog"
            );
            if let Ok(mut cached) = LAST_COMPLETE_CATALOG.lock() {
                *cached = Some(body.clone());
            }
            Some(body)
        }
        Ok(None) => None,
        Err(error) => {
            tracing::warn!(
                %error,
                path = %path.display(),
                "failed to read the persisted Cursor catalog"
            );
            None
        }
    }
}

fn catalog_cache_path() -> Option<PathBuf> {
    config::managed_data_dir()
        .ok()
        .map(|directory| directory.join(CATALOG_CACHE_DIR).join(CATALOG_CACHE_FILE))
}

fn read_catalog(path: &Path) -> std::io::Result<Option<Bytes>> {
    match std::fs::read(path) {
        Ok(bytes) if bytes.is_empty() => Ok(None),
        Ok(bytes) => Ok(Some(Bytes::from(bytes))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn write_catalog(path: &Path, body: &Bytes) -> std::io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "catalog cache path has no parent directory",
        )
    })?;
    std::fs::create_dir_all(parent)?;
    let temporary = temporary_catalog_path(path);
    std::fs::write(&temporary, body)?;
    std::fs::rename(&temporary, path)
}

/// Concurrent catalog refreshes each need their own temporary file; a shared
/// `.tmp` name lets one writer publish another writer's half-written body.
fn temporary_catalog_path(path: &Path) -> PathBuf {
    path.with_extension(format!(
        "tmp.{}.{}",
        std::process::id(),
        CATALOG_TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ))
}

fn fallback_catalog_body(cached: Option<Bytes>) -> Result<Vec<u8>> {
    match cached {
        Some(body) => {
            tracing::warn!(
                bytes = body.len(),
                "serving the last complete Cursor catalog"
            );
            Ok(body.to_vec())
        }
        None => Err(missing_catalog_error()),
    }
}

/// Refuses to answer with a partial catalog. Cursor prunes every hidden model
/// missing from a successful response, so the local-only fallback used to lose
/// the user's preferences whenever the first request after a restart failed.
fn missing_catalog_error() -> Error {
    tracing::error!(
        "no complete Cursor catalog is cached; refusing to serve a partial catalog that would reset model preferences"
    );
    Error::Protocol(
        "Cursor AvailableModels is unavailable and no complete catalog is cached".into(),
    )
}

/// Names from the repeated `models` field (2). Real `AvailableModels` responses
/// leave `model_names` (field 1) empty, so this is the completeness signal.
fn top_level_models(payload: &[u8]) -> Vec<String> {
    let mut models = Vec::new();
    let mut offset = 0;
    while let Some((number, value)) = read_wire_field(payload, &mut offset) {
        if number != 2 {
            continue;
        }
        let Some(inner) = value else {
            continue;
        };
        let mut inner_offset = 0;
        while let Some((number, field)) = read_wire_field(inner, &mut inner_offset) {
            if number == 1 {
                if let Some(name) = field.and_then(|bytes| std::str::from_utf8(bytes).ok()) {
                    models.push(name.to_string());
                    break;
                }
            }
        }
    }
    models
}

fn read_wire_field<'a>(payload: &'a [u8], offset: &mut usize) -> Option<(u64, Option<&'a [u8]>)> {
    let key = read_varint(payload, offset)?;
    let number = key >> 3;
    match key & 0x7 {
        0 => {
            read_varint(payload, offset)?;
            Some((number, None))
        }
        1 => {
            *offset = offset.checked_add(8)?;
            (*offset <= payload.len()).then_some((number, None))
        }
        2 => {
            let length = read_varint(payload, offset)? as usize;
            let end = offset.checked_add(length)?;
            if end > payload.len() {
                return None;
            }
            let value = &payload[*offset..end];
            *offset = end;
            Some((number, Some(value)))
        }
        5 => {
            *offset = offset.checked_add(4)?;
            (*offset <= payload.len()).then_some((number, None))
        }
        _ => None,
    }
}

fn read_varint(payload: &[u8], offset: &mut usize) -> Option<u64> {
    let mut value = 0_u64;
    for shift in (0..64).step_by(7) {
        let byte = *payload.get(*offset)?;
        *offset += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

fn local_response(body: Vec<u8>) -> Response<Body> {
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/proto"),
    );
    response
}

fn unary_payload(body: &Bytes) -> Result<(bool, std::borrow::Cow<'_, [u8]>)> {
    if body.len() < 5 {
        return Ok((false, std::borrow::Cow::Borrowed(body)));
    }
    let flags = body[0];
    let length = u32::from_be_bytes([body[1], body[2], body[3], body[4]]) as usize;
    if length != body.len() - 5 {
        return Ok((false, std::borrow::Cow::Borrowed(body)));
    }
    match flags {
        0 => Ok((true, std::borrow::Cow::Borrowed(&body[5..]))),
        COMPRESSION_FLAG => {
            let decompressed = connect::decompress_payload(flags, body.slice(5..))?;
            Ok((true, std::borrow::Cow::Owned(decompressed.to_vec())))
        }
        _ => Err(Error::Protocol(format!(
            "cannot merge compressed or terminal model catalog frame: flags={flags}"
        ))),
    }
}

fn available_model(model: &ModelConfig) -> AvailableModel {
    let contexts = context_options(model.context_window_tokens);
    let tooltip = model_tooltip(model);
    let variants = model_variants(
        &model.model_hash,
        &model.display_name,
        &tooltip,
        &contexts,
        true,
    );
    let legacy_slugs = variants
        .iter()
        .filter_map(|variant| variant.legacy_slug.clone())
        .collect();
    AvailableModel {
        name: model.model_hash.clone(),
        default_on: true,
        supports_agent: Some(true),
        degradation_status: Some(0),
        tooltip_data: Some(tooltip.clone()),
        supports_thinking: Some(true),
        supports_images: Some(true),
        supports_max_mode: Some(true),
        client_display_name: Some(model.display_name.clone()),
        server_model_name: Some(model.model_hash.clone()),
        supports_non_max_mode: Some(true),
        tooltip_data_for_max_mode: Some(tooltip),
        is_recommended_for_background_composer: Some(false),
        supports_plan_mode: Some(true),
        inputbox_short_model_name: Some(model.display_name.clone()),
        supports_sandboxing: Some(true),
        supports_cmd_k: Some(false),
        parameter_definitions: model_parameters(&contexts, true),
        variants,
        legacy_slugs,
        named_model_section_index: Some(1),
        vendor_name: Some("cursor".into()),
        vendor: Some(AvailableModelVendor {
            id: 6,
            display_name: "Cursor".into(),
        }),
        model_picker_badges: vec![ModelPickerBadge {
            label: model
                .group_name
                .clone()
                .unwrap_or_else(|| provider_host(&model.base_url)),
            variant: 1,
            dismiss_on_selection: false,
        }],
    }
}

/// 徽章回退标签:base_url 的主机名。入库时已校验为带主机的 HTTP(S) URL,
/// 解析失败仅是理论分支,此时原样返回 base_url。
fn provider_host(base_url: &str) -> String {
    reqwest::Url::parse(base_url.trim())
        .ok()
        .and_then(|url| url.host_str().map(str::to_lowercase))
        .unwrap_or_else(|| base_url.trim().into())
}

fn model_parameters(
    contexts: &[(String, String)],
    thinking: bool,
) -> Vec<ModelParameterDefinition> {
    let mut parameters = vec![ModelParameterDefinition {
        id: "context".into(),
        name: "Context".into(),
        markdown_tooltip: Some("Context size used to trigger conversation compaction.".into()),
        parameter_type: Some(ModelParameterType {
            boolean_parameter: None,
            enum_parameter: Some(EnumParameter {
                values: contexts
                    .iter()
                    .map(|(value, display_name)| EnumParameterValue {
                        value: value.clone(),
                        display_name: Some(display_name.clone()),
                    })
                    .collect(),
            }),
        }),
        is_cycleable_by_hotkey: Some(false),
    }];
    if thinking {
        parameters.push(ModelParameterDefinition {
            id: "reasoning".into(),
            name: "Effort".into(),
            markdown_tooltip: Some("Effort the model uses to generate its response.".into()),
            parameter_type: Some(ModelParameterType {
                boolean_parameter: None,
                enum_parameter: Some(EnumParameter {
                    values: EFFORTS
                        .into_iter()
                        .map(|(value, display_name)| EnumParameterValue {
                            value: value.into(),
                            display_name: Some(display_name.into()),
                        })
                        .collect(),
                }),
            }),
            is_cycleable_by_hotkey: Some(true),
        });
    }
    parameters.push(ModelParameterDefinition {
        id: "fast".into(),
        name: "Fast".into(),
        markdown_tooltip: Some("Significantly faster but consumes more usage".into()),
        parameter_type: Some(ModelParameterType {
            boolean_parameter: Some(BooleanParameter {
                values: vec![
                    BooleanParameterValue {
                        value: "false".into(),
                        display_name: None,
                        increases_model_cost: None,
                    },
                    BooleanParameterValue {
                        value: "true".into(),
                        display_name: Some("Fast".into()),
                        increases_model_cost: Some(true),
                    },
                ],
            }),
            enum_parameter: None,
        }),
        is_cycleable_by_hotkey: Some(false),
    });
    parameters
}

fn model_variants(
    name: &str,
    display_name: &str,
    tooltip: &TooltipData,
    contexts: &[(String, String)],
    thinking: bool,
) -> Vec<ModelVariant> {
    // 非思考模型没有 Effort 轴,变体网格只剩 Context × Fast。
    let efforts: &[Option<(&str, &str)>] = if thinking {
        &[
            Some(EFFORTS[0]),
            Some(EFFORTS[1]),
            Some(EFFORTS[2]),
            Some(EFFORTS[3]),
            Some(EFFORTS[4]),
        ]
    } else {
        &[None]
    };
    let mut variants = Vec::with_capacity(contexts.len() * efforts.len() * 2);
    for (context, context_name) in contexts {
        for effort in efforts {
            for fast in [false, true] {
                variants.push(model_variant(
                    name,
                    display_name,
                    tooltip,
                    context,
                    context_name,
                    *effort,
                    fast,
                ));
            }
        }
    }
    variants
}

fn model_variant(
    name: &str,
    display_name: &str,
    tooltip: &TooltipData,
    context: &str,
    context_name: &str,
    effort: Option<(&str, &str)>,
    fast: bool,
) -> ModelVariant {
    let mut suffix = Vec::with_capacity(3);
    if context != DEFAULT_CONTEXT {
        suffix.push(context_name);
    }
    if let Some((_, effort_name)) = effort {
        suffix.push(effort_name);
    }
    if fast {
        suffix.push("Fast");
    }
    let suffix = suffix.join(" ");
    let display_name = if suffix.is_empty() {
        display_name.to_owned()
    } else {
        format!(
            "{display_name} <span style=\"color: var(--cursor-text-tertiary);\">{suffix}</span>"
        )
    };
    let is_default =
        context == DEFAULT_CONTEXT && !fast && effort.is_none_or(|(effort, _)| effort == "high");
    let mut parameter_values = vec![ModelParameterValue {
        id: "context".into(),
        value: context.into(),
    }];
    if let Some((effort, _)) = effort {
        parameter_values.push(ModelParameterValue {
            id: "reasoning".into(),
            value: effort.into(),
        });
    }
    parameter_values.push(ModelParameterValue {
        id: "fast".into(),
        value: fast.to_string(),
    });
    ModelVariant {
        parameter_values,
        display_name: display_name.clone(),
        is_max_mode: false,
        is_default_max_config: is_default.then_some(true),
        is_default_non_max_config: is_default.then_some(true),
        tooltip_data: Some(tooltip.clone()),
        display_name_outside_picker: Some(display_name),
        variant_string_representation: Some(match effort {
            Some((effort, _)) => {
                format!("{name}[context={context},reasoning={effort},fast={fast}]")
            }
            None => format!("{name}[context={context},fast={fast}]"),
        }),
        legacy_slug: Some(format!(
            "{name}-{context}{}{}",
            effort
                .map(|(effort, _)| format!("-{effort}"))
                .unwrap_or_default(),
            if fast { "-fast" } else { "" }
        )),
    }
}

fn model_tooltip(model: &ModelConfig) -> TooltipData {
    TooltipData {
        markdown_content: Some(model.tooltip_data.clone()),
    }
}

fn available_plugin_model(model: &PluginModelDescriptor) -> AvailableModel {
    let tooltip = TooltipData {
        markdown_content: model.description.clone(),
    };
    // Effort 与上下文档位由宿主统一提供,与内置模型一致;插件不再声明这两项。
    let contexts = context_options(None);
    let variants = model_variants(&model.id, &model.display_name, &tooltip, &contexts, true);
    let legacy_slugs = variants
        .iter()
        .filter_map(|variant| variant.legacy_slug.clone())
        .collect();
    AvailableModel {
        name: model.id.clone(),
        default_on: true,
        supports_agent: Some(true),
        degradation_status: Some(0),
        tooltip_data: Some(tooltip.clone()),
        supports_thinking: Some(true),
        supports_images: Some(model.images),
        supports_max_mode: Some(false),
        client_display_name: Some(model.display_name.clone()),
        server_model_name: Some(model.id.clone()),
        supports_non_max_mode: Some(true),
        tooltip_data_for_max_mode: Some(tooltip.clone()),
        is_recommended_for_background_composer: Some(false),
        supports_plan_mode: Some(true),
        inputbox_short_model_name: Some(model.display_name.clone()),
        supports_sandboxing: Some(true),
        supports_cmd_k: Some(false),
        parameter_definitions: model_parameters(&contexts, true),
        variants,
        legacy_slugs,
        named_model_section_index: Some(1),
        vendor_name: Some(model.provider_type.clone()),
        vendor: Some(AvailableModelVendor {
            id: 6,
            display_name: model.provider_type.clone(),
        }),
        model_picker_badges: vec![ModelPickerBadge {
            label: model.plugin_name.clone(),
            variant: 1,
            dismiss_on_selection: false,
        }],
    }
}

/// Cursor Auto 入口开启自定义模型时的目录项:名为 `auto`,以配置的默认模型
/// 作为该入口的底层模型;没有可用的默认模型时不发布 Auto 条目。
fn auto_available_model(
    models: &[ModelConfig],
    plugin_models: &[PluginModelDescriptor],
    configured: Option<&str>,
) -> Option<AvailableModel> {
    let display_name = default_model_details(models, plugin_models, configured)
        .map(|details| details.display_name)?;
    let mut entry = available_model(&fallback_model_config());
    entry.name = AUTO_MODEL_NAME.into();
    entry.server_model_name = Some(AUTO_MODEL_NAME.into());
    entry.inputbox_short_model_name = Some("Auto".into());
    entry.client_display_name = Some("Auto".into());
    entry.tooltip_data = Some(TooltipData {
        markdown_content: Some(format!("Auto ({display_name})")),
    });
    entry.tooltip_data_for_max_mode = entry.tooltip_data.clone();
    entry.model_picker_badges = vec![ModelPickerBadge {
        label: "Auto".into(),
        variant: 1,
        dismiss_on_selection: false,
    }];
    Some(entry)
}

/// Auto 条目只是默认模型的目录占位;目录合并需要完整的字段形状,用最小
/// 配置生成后再覆盖 Auto 的名字与显示信息。
fn fallback_model_config() -> ModelConfig {
    ModelConfig {
        model_hash: AUTO_MODEL_NAME.into(),
        sort_order: 0,
        display_name: "Auto".into(),
        group_name: None,
        model_type: crate::model::ModelType::OpenAi,
        base_url: "https://auto.invalid/v1/chat/completions".into(),
        use_full_url: true,
        api_key: String::new(),
        tooltip_data: "Auto".into(),
        model_id: AUTO_MODEL_NAME.into(),
        reasoning_effort: None,
        openai_endpoint: crate::model::OPENAI_CHAT_ENDPOINT.into(),
        openai_extra_params_enabled: false,
        openai_extra_params: serde_json::json!({}),
        custom_headers_enabled: false,
        custom_headers: serde_json::json!({}),
        anthropic_extra_params_enabled: false,
        anthropic_extra_params: serde_json::json!({}),
        context_window_tokens: None,
        max_completion_tokens: None,
        anthropic_max_tokens: None,
        anthropic_thinking_effort: None,
        thinking_budget_tokens: None,
        created_at_ms: 0,
        updated_at_ms: 0,
    }
}

fn cli_local_model_credentials() -> agent::model_details::Credentials {
    agent::model_details::Credentials::ApiKeyCredentials(agent::ApiKeyCredentials {
        api_key: CLI_LOCAL_MODEL_API_KEY.into(),
        base_url: None,
    })
}

fn usable_plugin_model(model: &PluginModelDescriptor) -> agent::ModelDetails {
    agent::ModelDetails {
        model_id: model.id.clone(),
        display_model_id: model.id.clone(),
        display_name: model.display_name.clone(),
        display_name_short: model.display_name.clone(),
        thinking_details: Some(agent::ThinkingDetails::default()),
        credentials: Some(cli_local_model_credentials()),
        ..Default::default()
    }
}

fn usable_model(model: &ModelConfig) -> agent::ModelDetails {
    agent::ModelDetails {
        model_id: model.model_hash.clone(),
        display_model_id: model.model_hash.clone(),
        display_name: model.display_name.clone(),
        display_name_short: model.display_name.clone(),
        thinking_details: Some(agent::ThinkingDetails::default()),
        credentials: Some(cli_local_model_credentials()),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ModelType, OPENAI_CHAT_ENDPOINT};

    fn model() -> ModelConfig {
        ModelConfig {
            model_hash: "local-model-hash".into(),
            sort_order: 0,
            display_name: "Local Model".into(),
            group_name: None,
            model_type: ModelType::OpenAi,
            base_url: "https://provider.example/v1/chat/completions".into(),
            use_full_url: true,
            api_key: "provider-secret".into(),
            tooltip_data: "Local Model".into(),
            model_id: "upstream-model".into(),
            reasoning_effort: None,
            openai_endpoint: OPENAI_CHAT_ENDPOINT.into(),
            openai_extra_params_enabled: false,
            openai_extra_params: serde_json::json!({}),
            custom_headers_enabled: false,
            custom_headers: serde_json::json!({}),
            anthropic_extra_params_enabled: false,
            anthropic_extra_params: serde_json::json!({}),
            context_window_tokens: None,
            max_completion_tokens: None,
            anthropic_max_tokens: None,
            anthropic_thinking_effort: None,
            thinking_budget_tokens: None,
            created_at_ms: 0,
            updated_at_ms: 0,
        }
    }

    #[test]
    fn cli_model_details_use_local_routing_credentials() {
        let details = usable_model(&model());
        assert_eq!(details.model_id, "local-model-hash");
        assert_eq!(details.display_name, "Local Model");
        let agent::model_details::Credentials::ApiKeyCredentials(credentials) =
            details.credentials.expect("API credentials")
        else {
            panic!("expected API key credentials");
        };
        assert_eq!(credentials.api_key, CLI_LOCAL_MODEL_API_KEY);
        assert_eq!(credentials.base_url, None);
        assert_ne!(credentials.api_key, "provider-secret");
    }

    #[test]
    fn cli_plugin_model_details_use_local_routing_credentials() {
        let details = usable_plugin_model(&PluginModelDescriptor {
            id: "plugin:test/provider/model".into(),
            plugin_id: "plugin:test".into(),
            plugin_name: "Test Plugin".into(),
            provider_id: "provider".into(),
            model_id: "model".into(),
            display_name: "Plugin Model".into(),
            description: None,
            icon: String::new(),
            provider_type: "test".into(),
            max_output_tokens: None,
            images: false,
            enabled: true,
        });
        assert_eq!(details.model_id, "plugin:test/provider/model");
        let agent::model_details::Credentials::ApiKeyCredentials(credentials) =
            details.credentials.expect("API credentials")
        else {
            panic!("expected API key credentials");
        };
        assert_eq!(credentials.api_key, CLI_LOCAL_MODEL_API_KEY);
        assert_eq!(credentials.base_url, None);
    }

    #[test]
    fn cli_default_responses_use_the_local_model_hash() {
        let models = vec![model()];
        let details = default_model_details(&models, &[], None).expect("default model");
        assert_eq!(details.model_id, "local-model-hash");

        let response = default_model_response(&models, &[], None);
        assert_eq!(response.model, "local-model-hash");
        assert_eq!(response.thinking_model, "local-model-hash");

        let nudge = default_model_nudge_response(&models, &[]);
        assert_eq!(
            nudge.models_with_no_default_switch,
            vec!["local-model-hash"]
        );
    }

    #[test]
    fn allowed_intents_list_standard_intents_plus_every_model() {
        let models = vec![model()];
        let intents = allowed_model_intents(&models, &[]);
        assert_eq!(intents.len(), 4);
        assert_eq!(&intents[..3], &["fast", "balanced", "reasoning"]);
        assert_eq!(intents[3], "local-model-hash");

        let plugin = PluginModelDescriptor {
            id: "plugin:test/provider/model".into(),
            plugin_id: "plugin:test".into(),
            plugin_name: "Test Plugin".into(),
            provider_id: "provider".into(),
            model_id: "model".into(),
            display_name: "Plugin Model".into(),
            description: None,
            icon: String::new(),
            provider_type: "test".into(),
            max_output_tokens: None,
            images: false,
            enabled: true,
        };
        let intents = allowed_model_intents(&models, &[plugin]);
        assert_eq!(intents.len(), 5);
        assert_eq!(intents[4], "plugin:test/provider/model");
    }

    #[test]
    fn auto_entry_uses_the_configured_default_model() {
        let models = vec![model()];
        let configured = Some("local-model-hash");

        let entry = auto_available_model(&models, &[], configured).expect("auto entry");
        assert_eq!(entry.name, AUTO_MODEL_NAME);
        assert_eq!(entry.server_model_name.as_deref(), Some(AUTO_MODEL_NAME));
        assert_eq!(entry.client_display_name.as_deref(), Some("Auto"));

        // 未配置的默认 ID 与 default_model_details 一样回退到第一个模型。
        let fallback = auto_available_model(&models, &[], Some("missing-hash")).expect("fallback");
        assert_eq!(
            fallback
                .tooltip_data
                .and_then(|tooltip| tooltip.markdown_content),
            Some("Auto (Local Model)".into())
        );

        // 没有可用模型时不发布条目。
        assert!(auto_available_model(&[], &[], None).is_none());
        assert!(auto_available_model(&[], &[], configured).is_none());
    }
}

#[cfg(test)]
mod catalog_cache_tests {
    use super::*;

    fn upstream_with_model(name: &str) -> Vec<u8> {
        let mut entry = vec![0x0a, name.len() as u8];
        entry.extend_from_slice(name.as_bytes());
        let mut body = vec![0x12, entry.len() as u8];
        body.extend_from_slice(&entry);
        body
    }

    #[test]
    fn top_level_models_reads_the_repeated_models_field() {
        assert_eq!(top_level_models(&upstream_with_model("o")), vec!["o"]);
        assert!(top_level_models(&[]).is_empty());
    }

    #[test]
    fn merge_response_appends_local_models_and_reports_upstream_models() {
        let upstream_body = upstream_with_model("o");
        let upstream = proxy::BufferedResponse {
            status: StatusCode::OK,
            headers: axum::http::HeaderMap::new(),
            body: Bytes::copy_from_slice(&upstream_body),
        };
        let local = {
            let mut body = vec![0x0a, 0x01, b'l'];
            body.extend_from_slice(&upstream_with_model("l"));
            body
        };
        let (_, body, has_upstream_models) = merge_response(upstream, local.clone()).unwrap();
        assert!(has_upstream_models);
        let mut expected = upstream_body;
        expected.extend_from_slice(&local);
        assert_eq!(body.as_ref(), expected.as_slice());
    }

    #[test]
    fn fallback_prefers_the_last_complete_catalog() {
        let cached = Bytes::from_static(b"official+local");
        assert_eq!(
            fallback_catalog_body(Some(cached.clone())).unwrap(),
            cached.to_vec()
        );
        assert!(fallback_catalog_body(None).is_err());
    }

    #[test]
    fn persisted_catalog_round_trips() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory
            .path()
            .join(CATALOG_CACHE_DIR)
            .join(CATALOG_CACHE_FILE);
        let body = Bytes::from_static(b"official+local");
        write_catalog(&path, &body).unwrap();
        assert_eq!(read_catalog(&path).unwrap(), Some(body));
    }

    #[test]
    fn catalog_temporary_paths_are_unique() {
        let path = Path::new("/tmp/catalog.pb");
        let first = temporary_catalog_path(path);
        let second = temporary_catalog_path(path);
        assert_ne!(first, second);
        assert!(first
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.contains(&std::process::id().to_string())));
    }

    #[test]
    fn missing_or_empty_persisted_catalog_is_absent() {
        let directory = tempfile::tempdir().unwrap();
        assert_eq!(
            read_catalog(&directory.path().join("missing.pb")).unwrap(),
            None
        );
        let empty = directory.path().join("empty.pb");
        std::fs::write(&empty, b"").unwrap();
        assert_eq!(read_catalog(&empty).unwrap(), None);
    }
}
