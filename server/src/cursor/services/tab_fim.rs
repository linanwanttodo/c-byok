//! Local FIM-backed implementation of Cursor's TAB endpoints.
//!
//! Cursor sends the current file and cursor position in a `StreamCppRequest`.
//! This module turns that into an OpenAI-compatible fill-in-the-middle call
//! (`prompt` + `suffix`) and streams the completion back as `StreamCppResponse`
//! frames, so TAB suggestions come from the configured BYOK FIM service.

use std::time::Duration;

use axum::{
    body::{to_bytes, Body, Bytes},
    http::{header, HeaderValue, Request, Response, StatusCode},
};
use futures_util::StreamExt;
use prost::Message;
use serde_json::{json, Value};

use crate::{
    cursor::{protocol::connect, transport::TransportRegistry},
    store::TabSettings,
    Error, Result,
};

const FIM_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REQUEST_BYTES: usize = 16 * 1024 * 1024;
const PREFIX_CHARS: usize = 6_000;
const SUFFIX_CHARS: usize = 2_000;
const ERROR_BODY_LIMIT: usize = 512;

#[derive(Clone, PartialEq, Message)]
struct CursorPosition {
    #[prost(int32, tag = "1")]
    line: i32,
    #[prost(int32, tag = "2")]
    column: i32,
}

#[derive(Clone, PartialEq, Message)]
struct CurrentFileInfo {
    #[prost(string, tag = "1")]
    relative_workspace_path: String,
    #[prost(string, tag = "2")]
    contents: String,
    #[prost(message, optional, tag = "3")]
    cursor_position: Option<CursorPosition>,
    #[prost(int32, tag = "9")]
    contents_start_at_line: i32,
}

#[derive(Clone, PartialEq, Message)]
struct StreamCppRequest {
    #[prost(message, optional, tag = "1")]
    current_file: Option<CurrentFileInfo>,
}

#[derive(Clone, PartialEq, Message)]
struct LineRange {
    #[prost(int32, tag = "1")]
    start_line_number: i32,
    #[prost(int32, tag = "2")]
    end_line_number_inclusive: i32,
}

#[derive(Clone, PartialEq, Message)]
struct StreamCppResponse {
    #[prost(string, tag = "1")]
    text: String,
    #[prost(int32, optional, tag = "2")]
    suggestion_start_line: Option<i32>,
    #[prost(bool, optional, tag = "4")]
    done_stream: Option<bool>,
    #[prost(message, optional, tag = "11")]
    range_to_replace: Option<LineRange>,
    #[prost(message, optional, tag = "14")]
    model_info: Option<ModelInfo>,
}

#[derive(Clone, PartialEq, Message)]
struct ModelInfo {
    #[prost(bool, tag = "1")]
    is_fused_cursor_prediction_model: bool,
    #[prost(bool, tag = "2")]
    is_multidiff_model: bool,
}

#[derive(Clone, PartialEq, Message)]
struct AvailableCppModelsResponse {
    #[prost(string, repeated, tag = "1")]
    models: Vec<String>,
    #[prost(string, optional, tag = "2")]
    default_model: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
struct CppConfigResponse {
    #[prost(int32, optional, tag = "1")]
    above_radius: Option<i32>,
    #[prost(int32, optional, tag = "2")]
    below_radius: Option<i32>,
    #[prost(bool, optional, tag = "5")]
    is_on: Option<bool>,
    #[prost(bool, optional, tag = "6")]
    is_ghost_text: Option<bool>,
    #[prost(bool, optional, tag = "7")]
    should_let_user_enable_cpp_even_if_not_pro: Option<bool>,
    #[prost(int32, tag = "11")]
    global_debounce_duration_millis: i32,
    #[prost(int32, tag = "12")]
    client_debounce_duration_millis: i32,
    #[prost(bool, tag = "25")]
    allows_tab_chunks: bool,
}

pub async fn handle(registry: TransportRegistry, request: Request<Body>) -> Result<Response<Body>> {
    match request.uri().path() {
        "/aiserver.v1.AiService/StreamCpp" => stream_cpp(registry, request).await,
        "/aiserver.v1.CppService/AvailableModels" => available_models(&registry).await,
        "/aiserver.v1.AiService/CppConfig" => cpp_config().await,
        _ => Ok(empty_ok()),
    }
}

async fn available_models(registry: &TransportRegistry) -> Result<Response<Body>> {
    let settings = registry.store().tab_settings().await?;
    let model = model_name(&settings);
    message_response(AvailableCppModelsResponse {
        models: vec![model.clone()],
        default_model: Some(model),
    })
}

async fn cpp_config() -> Result<Response<Body>> {
    message_response(CppConfigResponse {
        above_radius: Some(6),
        below_radius: Some(6),
        is_on: Some(true),
        is_ghost_text: Some(true),
        should_let_user_enable_cpp_even_if_not_pro: Some(true),
        global_debounce_duration_millis: 150,
        client_debounce_duration_millis: 50,
        allows_tab_chunks: false,
    })
}

async fn stream_cpp(registry: TransportRegistry, request: Request<Body>) -> Result<Response<Body>> {
    let settings = registry.store().tab_settings().await?;
    let body = to_bytes(request.into_body(), MAX_REQUEST_BYTES)
        .await
        .map_err(|error| Error::Protocol(format!("cannot read StreamCpp body: {error}")))?;
    let request = connect::decode_unary::<StreamCppRequest>(&body)?;
    let Some(file) = request.current_file else {
        return Ok(empty_stream());
    };
    let (prefix, suffix) = split_at_cursor(
        &file.contents,
        file.cursor_position.as_ref(),
        file.contents_start_at_line,
    );
    tracing::info!(
        path = file.relative_workspace_path,
        contents_len = file.contents.len(),
        prefix_len = prefix.len(),
        suffix_len = suffix.len(),
        start_line = file.contents_start_at_line,
        cursor_line = file.cursor_position.as_ref().map(|position| position.line),
        cursor_column = file
            .cursor_position
            .as_ref()
            .map(|position| position.column),
        "FIM StreamCpp request"
    );
    if prefix.trim().is_empty() && suffix.trim().is_empty() {
        tracing::warn!("FIM StreamCpp request carried no file contents");
        return Ok(empty_stream());
    }
    let anchor = suggestion_anchor(
        &file.contents,
        file.cursor_position.as_ref(),
        file.contents_start_at_line,
    );
    let response = call_fim(&registry, &settings, &prefix, &suffix).await?;
    Ok(completion_stream(response, &model_name(&settings), anchor))
}

async fn call_fim(
    registry: &TransportRegistry,
    settings: &TabSettings,
    prefix: &str,
    suffix: &str,
) -> Result<reqwest::Response> {
    let url = format!(
        "{}/completions",
        settings.fim_base_url.trim_end_matches('/')
    );
    tracing::info!(base = %settings.fim_base_url, url = %url, "FIM outbound request");
    let client = registry.network().provider_client(FIM_TIMEOUT).await?;
    let payload = json!({
        "model": model_name(settings),
        "prompt": prefix,
        "suffix": suffix,
        "max_tokens": settings.fim_max_tokens,
        "temperature": settings.fim_temperature,
        "stream": true,
    });
    let mut request = client.post(&url).json(&payload);
    if !settings.fim_api_key.is_empty() {
        request = request.bearer_auth(&settings.fim_api_key);
    }
    let started = std::time::Instant::now();
    let response = request
        .send()
        .await
        .map_err(|error| Error::Provider(format!("FIM request failed: {error}")))?;
    let status = response.status();
    record_fim_call(
        registry,
        settings,
        prefix.len() + suffix.len(),
        status,
        started,
    )
    .await;
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        let body = truncate_chars(body.trim(), ERROR_BODY_LIMIT);
        return Err(Error::Provider(format!("FIM {status}: {body}")));
    }
    Ok(response)
}

/// Persists one `llm_calls` row per outbound FIM request so TAB completions
/// show up in the call list next to title-generation calls. The call id
/// prefix mirrors `conversation-title-` and is labeled by the UI.
async fn record_fim_call(
    registry: &TransportRegistry,
    settings: &TabSettings,
    input_chars: usize,
    status: axum::http::StatusCode,
    started: std::time::Instant,
) {
    let call_id = format!("tab-fim-{}", uuid::Uuid::new_v4());
    let call = crate::model::NewLlmCall {
        call_id: call_id.clone(),
        run_id: call_id.clone(),
        conversation_id: call_id.clone(),
        provider_call_index: 0,
        model_hash: String::new(),
        provider_type: crate::model::ProviderType::OpenAiChat,
        provider_url: settings.fim_base_url.clone(),
        request_type: crate::model::ProviderType::OpenAiChat,
        request_url: format!(
            "{}/completions",
            settings.fim_base_url.trim_end_matches('/')
        ),
        model_id: model_name(settings),
        display_name: model_name(settings),
        reasoning_effort: None,
        fast: false,
        message_count: 1,
        tool_count: 0,
        detailed: false,
    };
    let store = registry.store().clone();
    let elapsed = started.elapsed().as_millis() as i64;
    let http_status = status.as_u16() as i64;
    let ok = status.is_success();
    tokio::spawn(async move {
        if let Err(error) = store.start_llm_call(&call).await {
            tracing::warn!(%error, "failed to record FIM call");
            return;
        }
        let _ = store
            .record_llm_response_headers(&call_id, elapsed, http_status as u16)
            .await;
        let _ = store
            .finish_llm_call(
                &call_id,
                if ok { "completed" } else { "failed" },
                None,
                elapsed,
                (!ok).then_some("http_error"),
                (!ok).then(|| format!("FIM {http_status}")).as_deref(),
            )
            .await;
        let _ = store
            .record_llm_usage(
                &call_id,
                crate::model::Usage {
                    input_tokens: Some(input_chars as u64),
                    ..crate::model::Usage::default()
                },
            )
            .await;
    });
}

fn completion_stream(
    response: reqwest::Response,
    model: &str,
    anchor: SuggestionAnchor,
) -> Response<Body> {
    let model = model.to_owned();
    let mut chunks = response.bytes_stream();
    let stream = async_stream::stream! {
        let mut buffer = String::new();
        let mut emitted = false;
        let mut leading_trimmed = false;
        let mut line_prefix = anchor.line_prefix;
        if let Ok(frame) = connect::encode_message(&StreamCppResponse {
            model_info: Some(ModelInfo {
                is_fused_cursor_prediction_model: false,
                is_multidiff_model: false,
            }),
            ..StreamCppResponse::default()
        }) {
            yield Ok::<Bytes, std::convert::Infallible>(frame);
        }
        // The Cursor renderer reads until it finds `rangeToReplace` and shows
        // nothing when the stream ends first, so the range must precede any
        // text. The suggestion replaces the cursor line with the line prefix
        // plus the completion.
        if let Ok(frame) = connect::encode_message(&StreamCppResponse {
            range_to_replace: Some(LineRange {
                start_line_number: anchor.line_number_one_indexed,
                end_line_number_inclusive: anchor.line_number_one_indexed,
            }),
            ..StreamCppResponse::default()
        }) {
            yield Ok::<Bytes, std::convert::Infallible>(frame);
        }
        while let Some(chunk) = chunks.next().await {
            match chunk {
                Ok(bytes) => {
                    buffer.push_str(&String::from_utf8_lossy(&bytes));
                    while let Some(end) = buffer.find('\n') {
                        let line = buffer[..end].trim_end_matches('\r').to_owned();
                        buffer.drain(..=end);
                        if let Some(text) = sse_text(&line) {
                            let text = if leading_trimmed { text } else { trim_leading_eol(text) };
                            leading_trimmed = true;
                            if text.is_empty() {
                                continue;
                            }
                            if !emitted {
                                tracing::info!(model = %model, chars = text.chars().count(), "FIM completion started");
                            }
                            emitted = true;
                            let text = format!("{}{}", std::mem::take(&mut line_prefix), text);
                            if let Ok(frame) = connect::encode_message(&StreamCppResponse {
                                text,
                                ..StreamCppResponse::default()
                            }) {
                                yield Ok::<Bytes, std::convert::Infallible>(frame);
                            }
                        }
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "FIM completion stream failed");
                    break;
                }
            }
        }
        if !emitted {
            let fallback = sse_text(&buffer).or_else(|| {
                serde_json::from_str::<Value>(buffer.trim())
                    .ok()
                    .and_then(|value| completion_text(&value))
            });
            if let Some(text) = fallback {
                let text = trim_leading_eol(text);
                if !text.is_empty() {
                    tracing::info!(model = %model, chars = text.chars().count(), "FIM completion started (buffered)");
                    let text = format!("{}{}", std::mem::take(&mut line_prefix), text);
                    if let Ok(frame) = connect::encode_message(&StreamCppResponse {
                        text,
                        ..StreamCppResponse::default()
                    }) {
                        yield Ok::<Bytes, std::convert::Infallible>(frame);
                    }
                    emitted = true;
                }
            }
        }
        if !emitted {
            tracing::warn!(model = %model, "FIM completion returned no text");
        }
        if let Ok(frame) = connect::encode_message(&StreamCppResponse {
            done_stream: Some(true),
            ..StreamCppResponse::default()
        }) {
            yield Ok::<Bytes, std::convert::Infallible>(frame);
        }
        yield Ok::<Bytes, std::convert::Infallible>(connect::encode_end_stream());
    };
    let mut response = Response::new(Body::from_stream(stream));
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/connect+proto"),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn sse_text(line: &str) -> Option<String> {
    let data = line.strip_prefix("data:")?.trim();
    if data == "[DONE]" {
        return None;
    }
    let value = serde_json::from_str::<Value>(data).ok()?;
    completion_text(&value)
}

fn completion_text(value: &Value) -> Option<String> {
    let choice = &value["choices"][0];
    choice["text"]
        .as_str()
        .or_else(|| choice["delta"]["content"].as_str())
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn trim_leading_eol(text: String) -> String {
    text.strip_prefix("\r\n")
        .or_else(|| text.strip_prefix('\n'))
        .map(str::to_owned)
        .unwrap_or(text)
}

fn empty_stream() -> Response<Body> {
    let mut response = Response::new(Body::from(connect::encode_end_stream()));
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/connect+proto"),
    );
    response
}

fn empty_ok() -> Response<Body> {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/proto"),
    );
    response
}

fn message_response<M: Message>(message: M) -> Result<Response<Body>> {
    // The Cursor renderer parses these two unary responses with
    // `fromBinary` directly, so they must not carry a Connect frame header.
    let payload = message.encode_to_vec();
    let mut response = Response::new(Body::from(payload));
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/proto"),
    );
    Ok(response)
}

fn model_name(settings: &TabSettings) -> String {
    if settings.fim_model.trim().is_empty() {
        "deepseek-flash".into()
    } else {
        settings.fim_model.clone()
    }
}

struct SuggestionAnchor {
    line_number_one_indexed: i32,
    line_prefix: String,
}

/// Describes the line the suggestion replaces: Cursor's `range_to_replace`
/// uses one-indexed lines, and the streamed text must start with the part of
/// the line that precedes the cursor so the renderer can diff it.
fn suggestion_anchor(
    contents: &str,
    position: Option<&CursorPosition>,
    contents_start_at_line: i32,
) -> SuggestionAnchor {
    let Some(position) = position else {
        return SuggestionAnchor {
            line_number_one_indexed: contents_start_at_line.max(0) + 1,
            line_prefix: String::new(),
        };
    };
    let line = position.line.max(0) as usize;
    let column = position.column.max(0) as usize;
    let start_line = contents_start_at_line.max(0) as usize;
    let relative_line = line.saturating_sub(start_line);
    let mut line_prefix = String::new();
    for (index, text) in contents.split_inclusive('\n').enumerate() {
        if index != relative_line {
            continue;
        }
        let line_text = text.trim_end_matches('\n').trim_end_matches('\r');
        let end = line_text
            .char_indices()
            .nth(column)
            .map(|(byte, _)| byte)
            .unwrap_or(line_text.len());
        line_prefix.push_str(&line_text[..end]);
        break;
    }
    SuggestionAnchor {
        line_number_one_indexed: line as i32 + 1,
        line_prefix,
    }
}

/// Splits the file so that the part before the cursor becomes `prompt` and the
/// part after becomes `suffix`. Cursor's position is zero-based; files can be
/// sent starting at `contents_start_at_line`.
fn split_at_cursor(
    contents: &str,
    position: Option<&CursorPosition>,
    contents_start_at_line: i32,
) -> (String, String) {
    let Some(position) = position else {
        return (tail_chars(contents, PREFIX_CHARS), String::new());
    };
    let line = position.line.max(0) as usize;
    let column = position.column.max(0) as usize;
    let start_line = contents_start_at_line.max(0) as usize;
    let relative_line = line.saturating_sub(start_line);

    let mut offset = 0usize;
    let mut found = false;
    for (index, text) in contents.split_inclusive('\n').enumerate() {
        if index == relative_line {
            let line_text = text.trim_end_matches('\n').trim_end_matches('\r');
            let byte_in_line = line_text
                .char_indices()
                .nth(column)
                .map(|(byte, _)| byte)
                .unwrap_or(line_text.len());
            offset += byte_in_line;
            found = true;
            break;
        }
        offset += text.len();
    }
    if !found {
        offset = contents.len();
    }
    (
        tail_chars(&contents[..offset], PREFIX_CHARS),
        head_chars(&contents[offset..], SUFFIX_CHARS),
    )
}

fn tail_chars(value: &str, limit: usize) -> String {
    let count = value.chars().count();
    if count <= limit {
        return value.to_owned();
    }
    value
        .char_indices()
        .nth(count - limit)
        .map(|(byte, _)| value[byte..].to_owned())
        .unwrap_or_default()
}

fn head_chars(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}

fn truncate_chars(value: &str, limit: usize) -> String {
    if value.chars().count() <= limit {
        return value.to_owned();
    }
    value.chars().take(limit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn position(line: i32, column: i32) -> CursorPosition {
        CursorPosition { line, column }
    }

    #[test]
    fn parses_completion_sse_with_and_without_a_space() {
        assert_eq!(
            sse_text("data: {\"choices\":[{\"text\":\"hi\"}]}").as_deref(),
            Some("hi")
        );
        assert_eq!(
            sse_text("data:{\"choices\":[{\"delta\":{\"content\":\"yo\"}}]}").as_deref(),
            Some("yo")
        );
        assert_eq!(sse_text("data: [DONE]"), None);
    }

    #[test]
    fn strips_one_leading_newline_only() {
        assert_eq!(trim_leading_eol("\ncode".into()), "code");
        assert_eq!(trim_leading_eol("\r\ncode".into()), "code");
        assert_eq!(trim_leading_eol("\n\ncode".into()), "\ncode");
    }

    #[test]
    fn splits_at_a_zero_based_cursor() {
        let contents = "let a = 1;\nlet b = 2;\nlet c = 3;\n";
        let (prefix, suffix) = split_at_cursor(contents, Some(&position(1, 4)), 0);
        assert_eq!(prefix, "let a = 1;\nlet ");
        assert_eq!(suffix, "b = 2;\nlet c = 3;\n");
    }

    #[test]
    fn accounts_for_a_partial_file_start_line() {
        let contents = "line three\nline four\n";
        let (prefix, suffix) = split_at_cursor(contents, Some(&position(3, 5)), 2);
        assert_eq!(prefix, "line three\nline ");
        assert_eq!(suffix, "four\n");
    }

    #[test]
    fn cursor_past_the_end_uses_the_whole_file() {
        let contents = "short";
        let (prefix, suffix) = split_at_cursor(contents, Some(&position(99, 0)), 0);
        assert_eq!(prefix, "short");
        assert!(suffix.is_empty());
    }

    #[test]
    fn long_context_is_trimmed_from_the_far_side() {
        let contents = format!("{}{}", "a".repeat(PREFIX_CHARS + 10), "b".repeat(10));
        let (prefix, suffix) =
            split_at_cursor(&contents, Some(&position(0, (PREFIX_CHARS + 10) as i32)), 0);
        assert_eq!(prefix.chars().count(), PREFIX_CHARS);
        assert_eq!(suffix, "bbbbbbbbbb");
    }
}
