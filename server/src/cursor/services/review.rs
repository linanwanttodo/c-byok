//! Generates Agent Review (BugBot) locally through a configured BYOK model.
//!
//! Cursor drives review over three RPCs sharing one request ID:
//! `StreamBugBotAgenticSSE` (the review stream), `BidiAppend` (review start +
//! client tool results) and `StreamBugBotAgenticPoll` (unsupported for BYOK).
//! The server runs a bounded agentic loop: every round streams the model with
//! the review tool set, and tool calls are translated into
//! `ExecServerMessage` frames so Cursor's IDE client executes them and posts
//! `ExecClientMessage` results back through BidiAppend. A final answer is
//! `NO_ISSUES` or a JSON issue array.
//!
//! Review settings pick the destination: `byok` generates locally through the
//! configured model, `native` forwards the RPC to Cursor so native Bugbot
//! billing applies. A BYOK selection whose model disappeared fails visibly —
//! it never falls back to native billing (fork 106f7d9/ad2b597 semantics).
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, OnceLock,
    },
    time::{Duration, Instant},
};

use axum::{
    body::{to_bytes, Body},
    http::{header, HeaderValue, Request, Response, StatusCode},
};
use bytes::Bytes;
use parking_lot::Mutex;
use prost::Message as _;
use tokio::{
    sync::{mpsc, oneshot, Notify},
    task::JoinHandle,
};

use futures_util::StreamExt;

use crate::{
    api::cursor::proxy::{self, CursorProxy},
    cursor::{
        protocol::{
            connect,
            proto::{agent::v1 as agent, aiserver::v1 as ai},
        },
        transport::{OutputHub, TransportRegistry},
    },
    model::{
        ContentPart, ModelInvocation, ModelRequest, ModelSpec, ProjectedContent, ProjectedMessage,
        PromptSpec, Role, ToolCallContent, ToolResultContent,
    },
    provider::ModelEvent,
    Error, Result,
};

const REVIEW_MAX_ROUNDS: u32 = 20;
const REVIEW_GENERATION_TIMEOUT: Duration = Duration::from_secs(300);
const TOOL_RESULT_TIMEOUT: Duration = Duration::from_secs(600);
const START_PAYLOAD_TIMEOUT: Duration = Duration::from_secs(30);
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(10);
const MAX_REQUEST_BODY_BYTES: usize = 64 << 20;
/// Retried appends stay idempotent after the stream finishes for this long.
const APPEND_DEDUP_TTL: Duration = Duration::from_secs(300);
/// Claimed review sessions survive this long after their last append so late
/// exec results keep their route (fork bidi-route retention semantics).
const SESSION_TTL: Duration = Duration::from_secs(120);
const MAX_SESSIONS: usize = 256;
const TOOL_RESULT_LIMIT: usize = 24 * 1024;

pub const REVIEW_PATHS: [&str; 3] = [
    "/aiserver.v1.AiService/StreamBugBotAgentic",
    "/aiserver.v1.AiService/StreamBugBotAgenticSSE",
    "/aiserver.v1.AiService/StreamBugBotAgenticPoll",
];

pub fn is_review_path(path: &str) -> bool {
    REVIEW_PATHS.contains(&path)
}

const REVIEW_SYSTEM_PROMPT: &str = "You are a strict code reviewer. Find only real bugs or meaningful regressions in the provided diff. Use tools when needed. Return either 'NO_ISSUES' or a JSON array. Each array item must contain: title, description, severity, confidence, rationale, file, start_line, end_line. Use a numeric confidence between 0 and 1, integer line numbers, and strings for the other fields. Return no prose outside the JSON array.";

const REVIEW_TOOLS: [&str; 7] = [
    "Shell",
    "Read",
    "Write",
    "Grep",
    "Glob",
    "Delete",
    "StrReplace",
];

fn review_tools() -> Vec<crate::model::ToolDefinition> {
    let Ok(assets) = crate::cursor::prompting::PromptAssets::embedded() else {
        return Vec::new();
    };
    let definitions = assets
        .mode(crate::cursor::prompting::Mode::Agent)
        .tools
        .clone();
    REVIEW_TOOLS
        .iter()
        .filter_map(|name| {
            definitions
                .iter()
                .find(|tool| tool.name.eq_ignore_ascii_case(name))
                .cloned()
        })
        .collect()
}

fn normalized_tool_name(name: &str) -> String {
    name.chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

// ---------------------------------------------------------------------------
// Session registry: review start payloads and client tool results arrive
// through BidiAppend, so the append handler and the SSE stream task share
// per-request state here. The first review Start claims the request ID; once
// claimed, its appends keep the review route until the TTL expires (fork
// 1ba6587 destination-retention semantics).
// ---------------------------------------------------------------------------

struct PendingReview {
    start: Mutex<Option<Vec<u8>>>,
    start_signal: Notify,
    waits: Mutex<HashMap<String, ToolWait>>,
    touched: Mutex<Instant>,
}

struct ToolWait {
    shell: Option<ShellAccum>,
    result: oneshot::Sender<String>,
}

#[derive(Default)]
struct ShellAccum {
    stdout: String,
    stderr: String,
    exit_code: Option<u32>,
    cwd: String,
}

struct SessionTable {
    sessions: Mutex<HashMap<String, Arc<PendingReview>>>,
    consumed: Mutex<HashMap<String, (i64, Instant)>>,
    seq: AtomicU64,
}

fn sessions() -> &'static SessionTable {
    static TABLE: OnceLock<SessionTable> = OnceLock::new();
    TABLE.get_or_init(|| SessionTable {
        sessions: Mutex::new(HashMap::new()),
        consumed: Mutex::new(HashMap::new()),
        seq: AtomicU64::new(0),
    })
}

impl SessionTable {
    fn get_or_create(&self, request_id: &str) -> Arc<PendingReview> {
        let now = Instant::now();
        let mut table = self.sessions.lock();
        table.retain(|_, session| now.duration_since(*session.touched.lock()) < SESSION_TTL);
        while table.len() >= MAX_SESSIONS {
            let Some(oldest) = table
                .iter()
                .min_by_key(|(_, session)| *session.touched.lock())
                .map(|(id, _)| id.clone())
            else {
                break;
            };
            table.remove(&oldest);
        }
        table
            .entry(request_id.to_owned())
            .or_insert_with(|| {
                Arc::new(PendingReview {
                    start: Mutex::new(None),
                    start_signal: Notify::new(),
                    waits: Mutex::new(HashMap::new()),
                    touched: Mutex::new(now),
                })
            })
            .clone()
    }

    fn claimed(&self, request_id: &str) -> Option<Arc<PendingReview>> {
        let session = self.sessions.lock().get(request_id).cloned()?;
        *session.touched.lock() = Instant::now();
        Some(session)
    }

    fn next_seq(&self) -> u32 {
        u32::try_from(self.seq.fetch_add(1, Ordering::Relaxed) + 1).unwrap_or(1)
    }

    /// Returns true when this seqno is seen for the first time.
    fn mark_consumed(&self, request_id: &str, seqno: i64) -> bool {
        let now = Instant::now();
        let mut consumed = self.consumed.lock();
        consumed.retain(|_, (_, touched)| now.duration_since(*touched) < APPEND_DEDUP_TTL);
        let entry = consumed
            .entry(request_id.to_owned())
            .or_insert((i64::MIN, now));
        if seqno <= entry.0 {
            return false;
        }
        entry.0 = seqno;
        entry.1 = now;
        true
    }
}

fn store_start(session: &PendingReview, payload: Vec<u8>) {
    let mut start = session.start.lock();
    if start.is_none() {
        *start = Some(payload);
    }
    session.start_signal.notify_waiters();
}

async fn wait_for_start(session: &PendingReview) -> Result<Vec<u8>> {
    let wait = async {
        loop {
            let notified = session.start_signal.notified();
            if let Some(payload) = session.start.lock().clone() {
                return payload;
            }
            notified.await;
        }
    };
    tokio::time::timeout(START_PAYLOAD_TIMEOUT, wait)
        .await
        .map_err(|_| Error::Protocol("review start request never arrived via BidiAppend".into()))
}

async fn deliver_exec_result(session: &PendingReview, result: agent::ExecClientMessage) {
    let exec_id = result.exec_id.clone();
    let summary = {
        let mut waits = session.waits.lock();
        let Some(wait) = waits.get_mut(&exec_id) else {
            return;
        };
        match result.message.as_ref() {
            Some(agent::exec_client_message::Message::ShellStream(stream)) => {
                accumulate_shell_stream(wait, stream)
            }
            _ => Some(summarize_exec_result(&result)),
        }
    };
    if let Some(summary) = summary {
        if let Some(wait) = session.waits.lock().remove(&exec_id) {
            let _ = wait.result.send(summary);
        }
    }
}

/// Accumulates streaming shell events; returns the completed summary once a
/// terminal event lands (fork `routeExecClientResult` semantics).
fn accumulate_shell_stream(wait: &mut ToolWait, stream: &agent::ShellStream) -> Option<String> {
    let Some(event) = stream.event.as_ref() else {
        return None;
    };
    let accum = wait.shell.get_or_insert_with(ShellAccum::default);
    match event {
        agent::shell_stream::Event::Stdout(stdout) => {
            accum.stdout.push_str(&stdout.data);
            None
        }
        agent::shell_stream::Event::Stderr(stderr) => {
            accum.stderr.push_str(&stderr.data);
            None
        }
        agent::shell_stream::Event::Exit(exit) => {
            accum.exit_code = Some(exit.code);
            accum.cwd = exit.cwd.clone();
            Some(
                serde_json::json!({
                    "exit_code": accum.exit_code.unwrap_or_default(),
                    "cwd": accum.cwd,
                    "stdout": accum.stdout,
                    "stderr": accum.stderr,
                })
                .to_string(),
            )
        }
        agent::shell_stream::Event::Rejected(_)
        | agent::shell_stream::Event::PermissionDenied(_) => {
            Some(r#"{"error":"command rejected"}"#.to_owned())
        }
        agent::shell_stream::Event::Backgrounded(_) => Some(r#"{"backgrounded":true}"#.to_owned()),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// BidiAppend integration
// ---------------------------------------------------------------------------

/// Classifies a BidiAppend payload for the review protocol.
///
/// A payload is review Start when it decodes as `StreamBugBotAgenticClientMessage`
/// carrying a Start and does NOT decode as an Agent run request with an explicit
/// model (the agent marker Cursor always sends; review Start has no
/// requested_model field, and the Start fields never produce one).
enum ReviewAppend {
    Start(ai::StreamBugBotRequest),
    ExecResult(agent::ExecClientMessage),
    NotReview,
}

fn classify_append(payload: &[u8]) -> ReviewAppend {
    if let Ok(client) = ai::StreamBugBotAgenticClientMessage::decode(payload) {
        match client.message {
            Some(ai::stream_bug_bot_agentic_client_message::Message::Start(start)) => {
                if !is_agent_run_request(payload) {
                    return ReviewAppend::Start(start);
                }
            }
            Some(ai::stream_bug_bot_agentic_client_message::Message::ExecClientMessage(result)) => {
                return ReviewAppend::ExecResult(result)
            }
            Some(ai::stream_bug_bot_agentic_client_message::Message::ExecClientControlMessage(
                _,
            )) => {
                return ReviewAppend::NotReview;
            }
            None => return ReviewAppend::NotReview,
        }
    }
    ReviewAppend::NotReview
}

/// Agent run requests always carry an explicit model; review Start payloads
/// never set `requested_model` (field 9 is `has_telemetry`, a bool).
fn is_agent_run_request(payload: &[u8]) -> bool {
    agent::AgentClientMessage::decode(payload)
        .ok()
        .and_then(|message| message.message)
        .is_some_and(|message| match message {
            agent::agent_client_message::Message::RunRequest(request) => request
                .requested_model
                .as_ref()
                .is_some_and(|model| !model.model_id.is_empty()),
            _ => false,
        })
}

/// Handles one BidiAppend payload for the review protocol.
///
/// Returns `Ok(true)` when the payload was consumed by the review route;
/// `Ok(false)` leaves it to the shared Agent/Inference append path.
pub(crate) async fn review_bidi_append(
    request_id: &str,
    seqno: i64,
    payload: &[u8],
) -> Result<bool> {
    match classify_append(payload) {
        ReviewAppend::NotReview => Ok(false),
        ReviewAppend::Start(start) => {
            if !sessions().mark_consumed(request_id, seqno) {
                return Ok(true);
            }
            let session = sessions().get_or_create(request_id);
            store_start(&session, start.encode_to_vec());
            tracing::info!(request_id, "review start claimed the BidiAppend route");
            Ok(true)
        }
        ReviewAppend::ExecResult(result) => {
            if !sessions().mark_consumed(request_id, seqno) {
                return Ok(true);
            }
            let Some(session) = sessions().claimed(request_id) else {
                // Not a claimed review stream; the agent path owns this exec
                // result.
                return Ok(false);
            };
            deliver_exec_result(&session, result).await;
            Ok(true)
        }
    }
}

// ---------------------------------------------------------------------------
// RPC handlers
// ---------------------------------------------------------------------------

use axum::extract::{Extension, State};

/// `StreamBugBotAgenticSSE`: BYOK review stream or native forwarding.
pub async fn stream_bug_bot_agentic_sse_handler(
    State(registry): State<TransportRegistry>,
    Extension(upstream): Extension<CursorProxy>,
    request: Request<Body>,
) -> Result<Response<Body>> {
    stream_bug_bot_agentic_sse(&registry, &upstream, request).await
}

/// `StreamBugBotAgentic` (unary): BYOK requires SSE; native passes through.
pub async fn stream_bug_bot_agentic_handler(
    State(registry): State<TransportRegistry>,
    Extension(upstream): Extension<CursorProxy>,
    request: Request<Body>,
) -> Result<Response<Body>> {
    stream_bug_bot_agentic(&registry, &upstream, request).await
}

/// `StreamBugBotAgenticPoll`: BYOK polling is unsupported; native passes
/// through so native review keeps its polling transport.
pub async fn stream_bug_bot_agentic_poll_handler(
    State(registry): State<TransportRegistry>,
    Extension(upstream): Extension<CursorProxy>,
    request: Request<Body>,
) -> Result<Response<Body>> {
    stream_bug_bot_agentic_poll(&registry, &upstream, request).await
}

/// `StreamBugBotAgenticSSE`: BYOK review stream or native forwarding.
pub async fn stream_bug_bot_agentic_sse(
    registry: &TransportRegistry,
    upstream: &CursorProxy,
    request: Request<Body>,
) -> Result<Response<Body>> {
    let (parts, body) = buffered(request).await?;
    let request_id = decode_request_id(&body)?;
    let settings = registry.store().review_settings().await?;
    if settings.is_native() {
        tracing::info!("routing Agent Review to Cursor upstream (native billing)");
        return forward_native(upstream, parts, body).await;
    }
    let model_id = settings.model_id.trim().to_owned();
    // A BYOK selection whose model disappeared fails visibly instead of
    // silently billing native or another model (fork ad2b597).
    ensure_configured_review_model(registry, &model_id).await?;

    let session = sessions().get_or_create(&request_id);
    let start_payload = wait_for_start(&session).await?;
    let start = ai::StreamBugBotRequest::decode(start_payload.as_slice())
        .map_err(|error| Error::Protocol(format!("decode review start: {error}")))?;
    tracing::info!(
        request_id,
        model_id,
        "routing Agent Review to BYOK provider"
    );

    let output = Arc::new(OutputHub::default());
    let subscriber = output.subscribe();
    let prompt = build_review_prompt(&start);
    let registry_for_task = registry.clone();
    let request_id_for_task = request_id.clone();
    let model_for_task = model_id.clone();
    let session_for_task = session.clone();
    let output_for_task = output.clone();
    // The loop task ends by closing the output hub, which ends the response
    // body stream and aborts the keepalive.
    tokio::spawn(async move {
        let result = run_review_loop(
            &registry_for_task,
            &request_id_for_task,
            &model_for_task,
            prompt,
            &session_for_task,
            &output_for_task,
        )
        .await;
        if let Err(error) = result {
            emit_error(&output_for_task, &error.to_string());
        }
        output_for_task.close();
    });
    let keepalive = spawn_keepalive(output.clone());

    let body_stream = subscriber_stream(subscriber, output.clone(), keepalive);
    let mut response = Response::new(Body::from_stream(body_stream));
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response
        .headers_mut()
        .insert("connect-protocol-version", HeaderValue::from_static("1"));
    Ok(response)
}

/// `StreamBugBotAgentic` (unary): BYOK review requires the SSE transport.
pub async fn stream_bug_bot_agentic(
    registry: &TransportRegistry,
    upstream: &CursorProxy,
    request: Request<Body>,
) -> Result<Response<Body>> {
    let settings = registry.store().review_settings().await?;
    if settings.is_native() {
        let (parts, body) = buffered(request).await?;
        return forward_native(upstream, parts, body).await;
    }
    Ok(unimplemented_response(
        "BYOK Agent Review requires the SSE transport; native billing fallback is disabled",
    ))
}

/// `StreamBugBotAgenticPoll`: BYOK polling is unsupported; native passes
/// through so native review keeps its polling transport.
pub async fn stream_bug_bot_agentic_poll(
    registry: &TransportRegistry,
    upstream: &CursorProxy,
    request: Request<Body>,
) -> Result<Response<Body>> {
    let settings = registry.store().review_settings().await?;
    if settings.is_native() {
        let (parts, body) = buffered(request).await?;
        return forward_native(upstream, parts, body).await;
    }
    Ok(unimplemented_response(
        "BYOK Agent Review polling is not supported; use SSE",
    ))
}

fn unimplemented_response(message: &str) -> Response<Body> {
    let mut response = Response::new(Body::from(format!(
        r#"{{"code":"unimplemented","message":"{message}"}}"#
    )));
    *response.status_mut() = StatusCode::NOT_IMPLEMENTED;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}

pub(crate) async fn ensure_configured_review_model(
    registry: &TransportRegistry,
    model_id: &str,
) -> Result<()> {
    if model_id.is_empty() {
        return Err(Error::Provider(
            "review model is not configured; select a model in the review settings".into(),
        ));
    }
    if model_id.starts_with(crate::plugin::ADAPTER_ID_PREFIX) {
        let plugins = registry.plugins().ok_or_else(|| {
            Error::Provider(format!("review plugin model {model_id} is unavailable"))
        })?;
        plugins.model_descriptor(model_id).await?;
        return Ok(());
    }
    if registry.store().model(model_id).await?.is_some() {
        return Ok(());
    }
    Err(Error::Provider(format!(
        "review model {model_id} is not configured; select a configured model in the review settings"
    )))
}

async fn forward_native(
    upstream: &CursorProxy,
    parts: axum::http::request::Parts,
    body: Vec<u8>,
) -> Result<Response<Body>> {
    proxy::forward_to_service(
        upstream,
        Request::from_parts(parts, Body::from(body)),
        "https://api2.cursor.sh",
    )
    .await
}

async fn buffered(request: Request<Body>) -> Result<(axum::http::request::Parts, Vec<u8>)> {
    let (parts, body) = request.into_parts();
    let body = to_bytes(body, MAX_REQUEST_BODY_BYTES)
        .await
        .map_err(|error| Error::Protocol(format!("cannot read request body: {error}")))?;
    Ok((parts, body.to_vec()))
}

fn decode_request_id(body: &[u8]) -> Result<String> {
    let request: ai::BidiRequestId = connect::decode_unary(body)?;
    if request.request_id.is_empty() {
        return Err(Error::Protocol("SSE request_id is required".into()));
    }
    Ok(request.request_id)
}

fn subscriber_stream(
    mut receiver: mpsc::UnboundedReceiver<Bytes>,
    hub: Arc<OutputHub>,
    keepalive: JoinHandle<()>,
) -> impl futures_util::Stream<Item = std::result::Result<Bytes, std::convert::Infallible>> {
    async_stream::stream! {
        while let Some(frame) = receiver.recv().await {
            let complete = frame
                .first()
                .is_some_and(|flag| flag & connect::END_STREAM_FLAG != 0);
            yield Ok::<Bytes, std::convert::Infallible>(frame);
            if complete {
                hub.close();
                keepalive.abort();
                return;
            }
        }
        hub.close();
        keepalive.abort();
    }
}

// ---------------------------------------------------------------------------
// Frame emitters
// ---------------------------------------------------------------------------

fn emit_error(output: &OutputHub, message: &str) {
    emit_bugbot_response(
        output,
        ai::StreamBugBotResponse {
            status: Some(ai::BugBotStatus {
                status: ai::bug_bot_status::Status::Error as i32,
                message: message.to_owned(),
                ..Default::default()
            }),
            summary: Some(message.to_owned()),
            ..Default::default()
        },
    );
}

fn emit_bugbot_response(output: &OutputHub, response: ai::StreamBugBotResponse) {
    let message = ai::StreamBugBotAgenticServerMessage {
        message: Some(ai::stream_bug_bot_agentic_server_message::Message::BugbotResponse(response)),
    };
    if let Ok(frame) = connect::encode_message(&message) {
        output.emit(frame);
    }
}

fn emit_exec_request(output: &OutputHub, request: agent::ExecServerMessage) -> Result<()> {
    let message = ai::StreamBugBotAgenticServerMessage {
        message: Some(
            ai::stream_bug_bot_agentic_server_message::Message::ExecServerMessage(request),
        ),
    };
    let frame = connect::encode_message(&message)?;
    output.emit(frame);
    Ok(())
}

fn spawn_keepalive(output: Arc<OutputHub>) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(KEEPALIVE_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        ticker.tick().await;
        loop {
            ticker.tick().await;
            emit_bugbot_response(
                &output,
                ai::StreamBugBotResponse {
                    status: Some(ai::BugBotStatus {
                        status: ai::bug_bot_status::Status::InProgress as i32,
                        message: "Review in progress".into(),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            );
        }
    })
}

// ---------------------------------------------------------------------------
// Review loop
// ---------------------------------------------------------------------------

async fn run_review_loop(
    registry: &TransportRegistry,
    request_id: &str,
    model_id: &str,
    prompt: String,
    session: &Arc<PendingReview>,
    output: &Arc<OutputHub>,
) -> Result<()> {
    let mut history = vec![ProjectedMessage {
        message_id: "review-user".into(),
        role: Role::User,
        content: ProjectedContent::Parts(vec![ContentPart::Text { text: prompt }]),
    }];
    let mut finished = false;
    let mut answer = String::new();

    for round in 0..REVIEW_MAX_ROUNDS {
        let completed = (round + 1) as i32;
        let outcome =
            stream_model_round(registry, request_id, model_id, round, history.clone()).await?;
        if outcome.finish == crate::provider::FinishReason::Length {
            return Err(Error::Provider(
                "review reached the output limit before finishing".into(),
            ));
        }
        answer = outcome.answer.clone();
        if outcome.tool_calls.is_empty() {
            finished = true;
            break;
        }
        emit_bugbot_response(output, iteration_status(completed, REVIEW_MAX_ROUNDS, true));
        history = history_with_assistant_round(history, &outcome.answer, &outcome.tool_calls);
        for call in &outcome.tool_calls {
            let content = execute_client_tool(session, output, call).await;
            history.push(tool_result_message(&call.call_id, &call.name, &content));
        }
    }
    if !finished {
        return Err(Error::Provider(
            "review exceeded the tool iteration limit without a final result".into(),
        ));
    }
    emit_bugbot_response(
        output,
        iteration_status(REVIEW_MAX_ROUNDS as i32, REVIEW_MAX_ROUNDS, false),
    );
    let (reports, summary) = parse_review_answer(&answer)?;
    emit_bugbot_response(
        output,
        ai::StreamBugBotResponse {
            bug_reports: Some(ai::BugReports {
                bug_reports: reports,
            }),
            status: Some(ai::BugBotStatus {
                status: ai::bug_bot_status::Status::Done as i32,
                message: summary.clone(),
                iterations_completed: Some(REVIEW_MAX_ROUNDS as i32),
                total_iterations: Some(REVIEW_MAX_ROUNDS as i32),
            }),
            summary: Some(summary),
            num_turns: Some(REVIEW_MAX_ROUNDS as i32),
        },
    );
    Ok(())
}

fn iteration_status(completed: i32, total: u32, iterating: bool) -> ai::StreamBugBotResponse {
    ai::StreamBugBotResponse {
        status: Some(ai::BugBotStatus {
            status: if iterating {
                ai::bug_bot_status::Status::InProgressIterations as i32
            } else {
                ai::bug_bot_status::Status::InProgress as i32
            },
            message: format!("Review iteration {completed}"),
            iterations_completed: Some(completed),
            total_iterations: Some(total as i32),
        }),
        num_turns: Some(completed),
        ..Default::default()
    }
}

struct RoundOutcome {
    answer: String,
    finish: crate::provider::FinishReason,
    tool_calls: Vec<crate::model::ToolCall>,
}

async fn stream_model_round(
    registry: &TransportRegistry,
    request_id: &str,
    model_id: &str,
    round: u32,
    history: Vec<ProjectedMessage>,
) -> Result<RoundOutcome> {
    let call_id = format!("review-{request_id}-{round}");
    let invocation = ModelInvocation {
        call_id: call_id.clone(),
        run_id: call_id.clone(),
        conversation_id: call_id,
        prompt_cache_enabled: true,
        provider_call_index: round as u64,
        request: ModelRequest {
            prompt: PromptSpec {
                instructions: REVIEW_SYSTEM_PROMPT.to_owned(),
                tools: review_tools(),
            },
            model: ModelSpec::new(model_id.to_owned()),
            history,
        },
    };
    let provider = registry.provider();
    let cancellation = tokio_util::sync::CancellationToken::new();
    let mut stream = provider.stream(invocation, cancellation.clone());
    let mut answer = String::new();
    let mut finish = None;
    let mut calls: Vec<crate::model::ToolCall> = Vec::new();
    let mut pending_args: HashMap<usize, (String, String, String)> = HashMap::new();
    let deadline = tokio::time::sleep(REVIEW_GENERATION_TIMEOUT);
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            _ = &mut deadline => {
                cancellation.cancel();
                return Err(Error::Provider("review generation timed out".into()));
            }
            next = stream.next() => {
                let Some(event) = next else { break };
                let event = event?;
                match event {
                    ModelEvent::TextDelta(delta) => answer.push_str(&delta),
                    ModelEvent::ToolCallStart { index, call_id, name } => {
                        pending_args.insert(index, (call_id, name, String::new()));
                    }
                    ModelEvent::ToolCallArgumentsDelta { index, delta } => {
                        if let Some((_, _, arguments)) = pending_args.get_mut(&index) {
                            arguments.push_str(&delta);
                        }
                    }
                    ModelEvent::ToolCallEnd { index } => {
                        if let Some((call_id, name, arguments_text)) = pending_args.remove(&index) {
                            let (arguments, argument_error) =
                                match serde_json::from_str::<serde_json::Value>(&arguments_text) {
                                    Ok(value) => (value, None),
                                    Err(error) => (serde_json::Value::Null, Some(error.to_string())),
                                };
                            calls.push(crate::model::ToolCall {
                                index,
                                call_id,
                                model_call_id: String::new(),
                                name,
                                arguments_text,
                                arguments,
                                argument_error,
                            });
                        }
                    }
                    ModelEvent::Done(reason) => finish = Some(reason),
                    _ => {}
                }
            }
        }
    }
    let Some(finish) = finish else {
        return Err(Error::Provider(
            "provider stream ended without Done during review".into(),
        ));
    };
    Ok(RoundOutcome {
        answer,
        finish,
        tool_calls: calls,
    })
}

fn history_with_assistant_round(
    history: Vec<ProjectedMessage>,
    answer: &str,
    calls: &[crate::model::ToolCall],
) -> Vec<ProjectedMessage> {
    let mut history = history;
    history.push(ProjectedMessage {
        message_id: format!("review-assistant-{}", history.len()),
        role: Role::Assistant,
        content: ProjectedContent::Assistant {
            text: answer.to_owned(),
            thinking: String::new(),
            replay_state: None,
            calls: calls
                .iter()
                .map(|call| ToolCallContent {
                    index: call.index,
                    call_id: call.call_id.clone(),
                    name: call.name.clone(),
                    arguments: call.arguments.clone(),
                })
                .collect(),
        },
    });
    history
}

fn tool_result_message(call_id: &str, name: &str, content: &str) -> ProjectedMessage {
    ProjectedMessage {
        message_id: format!("review-tool-{call_id}"),
        role: Role::Tool,
        content: ProjectedContent::ToolResult(ToolResultContent {
            call_id: call_id.to_owned(),
            name: name.to_owned(),
            content: content.to_owned(),
            is_error: false,
            image: None,
            provider_parts: Vec::new(),
        }),
    }
}

/// Sends one tool call to the Cursor client through `ExecServerMessage` and
/// waits for the matching `ExecClientMessage` on the review session.
async fn execute_client_tool(
    session: &Arc<PendingReview>,
    output: &Arc<OutputHub>,
    call: &crate::model::ToolCall,
) -> String {
    let tool_call = match build_tool_call_proto(call) {
        Ok(Some(tool_call)) => tool_call,
        Ok(None) => {
            return format!(
                r#"{{"error":{}}}"#,
                json_string(&format!("tool {} not implemented", call.name))
            );
        }
        Err(message) => return format!(r#"{{"error":{}}}"#, json_string(&message.to_string())),
    };
    let exec_id = format!(
        "exec-{}-{}-{}",
        normalized_tool_name(&call.name),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or_default(),
        sessions().next_seq(),
    );
    let exec = match exec_request_for(&tool_call, sessions().next_seq(), &exec_id) {
        Ok(exec) => exec,
        Err(message) => return format!(r#"{{"error":{}}}"#, json_string(&message)),
    };
    let (result_sender, result_receiver) = oneshot::channel();
    session.waits.lock().insert(
        exec_id.clone(),
        ToolWait {
            shell: None,
            result: result_sender,
        },
    );
    if let Err(error) = emit_exec_request(output, exec) {
        session.waits.lock().remove(&exec_id);
        return format!(r#"{{"error":{}}}"#, json_string(&error.to_string()));
    }
    // Cursor owns execution timeouts and approvals; a pending permission
    // dialog is not a failed tool. Wait for its terminal event.
    match tokio::time::timeout(TOOL_RESULT_TIMEOUT, result_receiver).await {
        Ok(Ok(content)) => truncate_tool_result(&content),
        _ => {
            session.waits.lock().remove(&exec_id);
            r#"{"error":"tool execution timed out"}"#.to_owned()
        }
    }
}

fn truncate_tool_result(content: &str) -> String {
    if content.len() <= TOOL_RESULT_LIMIT {
        return content.to_owned();
    }
    let mut truncated = content[..TOOL_RESULT_LIMIT].to_owned();
    truncated.push_str("\n...[review tool output truncated]");
    truncated
}

fn exec_request_for(
    tool_call: &agent::ToolCall,
    seq: u32,
    exec_id: &str,
) -> std::result::Result<agent::ExecServerMessage, String> {
    use agent::exec_server_message::Message as Exec;
    use agent::tool_call::Tool;
    let mut request = agent::ExecServerMessage {
        id: seq,
        exec_id: exec_id.to_owned(),
        ..Default::default()
    };
    match tool_call.tool.as_ref() {
        Some(Tool::ShellToolCall(inner)) => {
            request.message = Some(Exec::ShellStreamArgs(
                inner.args.clone().unwrap_or_default(),
            ));
        }
        Some(Tool::ReadToolCall(inner)) => {
            let args = inner.args.clone().unwrap_or_default();
            request.message = Some(Exec::ReadArgs(agent::ReadArgs {
                path: args.path,
                tool_call_id: tool_call.tool_call_id.clone().unwrap_or_default(),
                offset: args.offset,
                limit: args.limit.map(|value| value.max(0) as u32),
                encoding_hint: None,
            }));
        }
        Some(Tool::DeleteToolCall(inner)) => {
            request.message = Some(Exec::DeleteArgs(inner.args.clone().unwrap_or_default()));
        }
        Some(Tool::EditToolCall(inner)) => {
            let args = inner.args.clone().unwrap_or_default();
            request.message = Some(Exec::WriteArgs(agent::WriteArgs {
                path: args.path,
                file_text: args.stream_content.unwrap_or_default(),
                tool_call_id: tool_call.tool_call_id.clone().unwrap_or_default(),
                return_file_content_after_write: true,
                ..Default::default()
            }));
        }
        Some(Tool::GlobToolCall(inner)) => {
            let args = inner.args.clone().unwrap_or_default();
            let directory = args
                .target_directory
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| ".".to_owned());
            request.message = Some(Exec::LsArgs(agent::LsArgs {
                path: directory,
                ..Default::default()
            }));
        }
        Some(Tool::GrepToolCall(inner)) => {
            request.message = Some(Exec::GrepArgs(inner.args.clone().unwrap_or_default()));
        }
        _ => return Err("unsupported exec tool".to_owned()),
    }
    Ok(request)
}

/// Translates a normalized model tool call into the agent.v1 ToolCall the
/// Cursor client recognizes. Write and StrReplace both map onto EditToolCall
/// (stream_content carries the final file body), matching the working app.
fn build_tool_call_proto(call: &crate::model::ToolCall) -> Result<Option<agent::ToolCall>> {
    if let Some(error) = &call.argument_error {
        return Err(Error::Protocol(format!(
            "{} arguments are invalid: {error}",
            call.name
        )));
    }
    let tool_call_id = call.call_id.clone();
    let arguments = &call.arguments;
    let text = |key: &str| {
        arguments
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    };
    let number = |key: &str| {
        arguments.get(key).and_then(|value| {
            value
                .as_i64()
                .map(|value| value as i32)
                .or_else(|| value.as_f64().map(|value| value as i32))
        })
    };
    let tool = match normalized_tool_name(&call.name).as_str() {
        "shell" | "bash" => {
            let command = text("command")
                .filter(|value| !value.is_empty())
                .ok_or_else(|| Error::Protocol("Shell: command is required".into()))?;
            let timeout = number("block_until_ms").unwrap_or(30_000).max(0);
            agent::tool_call::Tool::ShellToolCall(agent::ShellToolCall {
                args: Some(agent::ShellArgs {
                    command: command.clone(),
                    working_directory: text("working_directory").unwrap_or_default(),
                    timeout,
                    tool_call_id,
                    simple_commands: vec![command],
                    parsing_result: Some(agent::ShellCommandParsingResult::default()),
                    timeout_behavior: agent::TimeoutBehavior::Background as i32,
                    hard_timeout: Some(86_400_000),
                    description: text("description"),
                    ..Default::default()
                }),
                result: None,
                description: None,
            })
        }
        "read" => agent::tool_call::Tool::ReadToolCall(agent::ReadToolCall {
            args: Some(agent::ReadToolArgs {
                path: text("path").unwrap_or_default(),
                offset: number("offset"),
                limit: number("limit"),
                include_line_numbers: arguments
                    .get("include_line_numbers")
                    .and_then(serde_json::Value::as_bool),
            }),
            result: None,
        }),
        "write" => {
            let path = text("path")
                .filter(|value| !value.is_empty())
                .ok_or_else(|| Error::Protocol("Write: path is required".into()))?;
            let body = text("contents")
                .or_else(|| text("content"))
                .unwrap_or_default();
            agent::tool_call::Tool::EditToolCall(agent::EditToolCall {
                args: Some(agent::EditArgs {
                    path,
                    stream_content: Some(body),
                }),
                result: None,
            })
        }
        "strreplace" => {
            let path = text("path")
                .filter(|value| !value.is_empty())
                .ok_or_else(|| Error::Protocol("StrReplace: path is required".into()))?;
            let old_string = text("old_string")
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    Error::Protocol("StrReplace: old_string must not be empty".into())
                })?;
            let new_string = text("new_string").unwrap_or_default();
            let replace_all = arguments
                .get("replace_all")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            let before = std::fs::read_to_string(&path)
                .map_err(|error| Error::Protocol(format!("StrReplace read file: {error}")))?;
            let after = apply_string_replace(&before, &old_string, &new_string, replace_all)?;
            agent::tool_call::Tool::EditToolCall(agent::EditToolCall {
                args: Some(agent::EditArgs {
                    path,
                    stream_content: Some(after),
                }),
                result: None,
            })
        }
        "delete" => agent::tool_call::Tool::DeleteToolCall(agent::DeleteToolCall {
            args: Some(agent::DeleteArgs {
                path: text("path").unwrap_or_default(),
                tool_call_id,
            }),
            result: None,
        }),
        "glob" => agent::tool_call::Tool::GlobToolCall(agent::GlobToolCall {
            args: Some(agent::GlobToolArgs {
                glob_pattern: text("glob_pattern").unwrap_or_default(),
                target_directory: text("target_directory"),
            }),
            result: None,
        }),
        "grep" => agent::tool_call::Tool::GrepToolCall(agent::GrepToolCall {
            args: Some(agent::GrepArgs {
                pattern: text("pattern").unwrap_or_default(),
                path: text("path"),
                glob: text("glob"),
                output_mode: text("output_mode"),
                context_before: number("-B"),
                context_after: number("-A"),
                context: number("-C"),
                case_insensitive: arguments.get("-i").and_then(serde_json::Value::as_bool),
                head_limit: number("head_limit"),
                multiline: arguments
                    .get("multiline")
                    .and_then(serde_json::Value::as_bool),
                tool_call_id,
                ..Default::default()
            }),
            result: None,
        }),
        _ => return Ok(None),
    };
    Ok(Some(agent::ToolCall {
        tool: Some(tool),
        ..Default::default()
    }))
}

fn apply_string_replace(
    before: &str,
    old_string: &str,
    new_string: &str,
    replace_all: bool,
) -> Result<String> {
    if before.contains(old_string) {
        if !replace_all && before.matches(old_string).count() > 1 {
            return Err(Error::Protocol(
                "StrReplace: old_string matches multiple locations — use replace_all or provide more context".into(),
            ));
        }
        return Ok(if replace_all {
            before.replace(old_string, new_string)
        } else {
            before.replacen(old_string, new_string, 1)
        });
    }
    let normalized_before = before.replace("\r\n", "\n");
    let normalized_old = old_string.replace("\r\n", "\n");
    if !normalized_before.contains(&normalized_old) {
        return Err(Error::Protocol("StrReplace: old_string not found".into()));
    }
    if !replace_all && normalized_before.matches(&normalized_old).count() > 1 {
        return Err(Error::Protocol(
            "StrReplace: old_string matches multiple locations — use replace_all or provide more context".into(),
        ));
    }
    let normalized_new = new_string.replace("\r\n", "\n");
    let mut after = if replace_all {
        normalized_before.replace(&normalized_old, &normalized_new)
    } else {
        normalized_before.replacen(&normalized_old, &normalized_new, 1)
    };
    if before.contains("\r\n") {
        after = after.replace('\n', "\r\n");
    }
    Ok(after)
}

fn json_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned())
}

// ---------------------------------------------------------------------------
// Exec result projection
// ---------------------------------------------------------------------------

/// Projects an `ExecClientMessage` into the text the model sees as the tool
/// result (fork `routeExecClientResult` semantics for unary results).
fn summarize_exec_result(result: &agent::ExecClientMessage) -> String {
    use agent::exec_client_message::Message;
    let Some(result) = result.message.as_ref() else {
        return r#"{"error":"empty tool result"}"#.to_owned();
    };
    match result {
        Message::ShellResult(shell) => summarize_shell_result(shell),
        Message::ShellStream(stream) => summarize_shell_stream(stream),
        Message::ReadResult(read) => match read.result.as_ref() {
            Some(agent::read_result::Result::Success(success)) => {
                let content = match success.output.as_ref() {
                    Some(agent::read_success::Output::Content(content)) => content.clone(),
                    Some(agent::read_success::Output::Data(data)) => {
                        String::from_utf8_lossy(data).to_string()
                    }
                    None => String::new(),
                };
                serde_json::json!({
                    "path": success.path,
                    "total_lines": success.total_lines,
                    "truncated": success.truncated,
                    "content": content,
                })
                .to_string()
            }
            Some(agent::read_result::Result::Error(error)) => {
                serde_json::json!({"error": error.error}).to_string()
            }
            _ => r#"{"error":"read rejected"}"#.to_owned(),
        },
        Message::WriteResult(write) => match write.result.as_ref() {
            Some(agent::write_result::Result::Success(success)) => serde_json::json!({
                "path": success.path,
                "lines_created": success.lines_created,
                "file_size": success.file_size,
            })
            .to_string(),
            Some(agent::write_result::Result::Error(error)) => {
                serde_json::json!({"error": error.error}).to_string()
            }
            _ => r#"{"error":"write rejected"}"#.to_owned(),
        },
        Message::DeleteResult(delete) => match delete.result.as_ref() {
            Some(agent::delete_result::Result::Success(success)) => {
                serde_json::json!({"deleted": success.deleted_file}).to_string()
            }
            Some(agent::delete_result::Result::Error(error)) => {
                serde_json::json!({"error": error.error}).to_string()
            }
            _ => r#"{"error":"delete rejected"}"#.to_owned(),
        },
        Message::GrepResult(grep) => match grep.result.as_ref() {
            Some(agent::grep_result::Result::Success(success)) => summarize_grep_success(success),
            Some(agent::grep_result::Result::Error(error)) => {
                serde_json::json!({"error": error.error}).to_string()
            }
            None => r#"{"error":"empty grep result"}"#.to_owned(),
        },
        Message::LsResult(ls) => match ls.result.as_ref() {
            Some(agent::ls_result::Result::Success(success)) => {
                summarize_ls_tree(success.directory_tree_root.as_ref())
            }
            Some(agent::ls_result::Result::Error(error)) => {
                serde_json::json!({"error": error.error}).to_string()
            }
            _ => r#"{"error":"ls rejected"}"#.to_owned(),
        },
        Message::McpResult(mcp) => match mcp.result.as_ref() {
            Some(agent::mcp_result::Result::Success(success)) => {
                let content = success
                    .content
                    .iter()
                    .filter_map(|item| {
                        item.content.as_ref().and_then(|content| match content {
                            agent::mcp_tool_result_content_item::Content::Text(text) => {
                                Some(text.text.clone())
                            }
                            _ => None,
                        })
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                serde_json::json!({"content": content, "is_error": success.is_error}).to_string()
            }
            Some(agent::mcp_result::Result::Error(error)) => {
                serde_json::json!({"error": error.error}).to_string()
            }
            _ => r#"{"error":"mcp rejected"}"#.to_owned(),
        },
        _ => r#"{"error":"unsupported tool result"}"#.to_owned(),
    }
}

fn summarize_shell_result(shell: &agent::ShellResult) -> String {
    match shell.result.as_ref() {
        Some(agent::shell_result::Result::Success(success)) => serde_json::json!({
            "exit_code": success.exit_code,
            "stdout": success.stdout,
            "stderr": success.stderr,
        })
        .to_string(),
        Some(agent::shell_result::Result::Failure(failure)) => serde_json::json!({
            "exit_code": failure.exit_code,
            "stdout": failure.stdout,
            "stderr": failure.stderr,
        })
        .to_string(),
        Some(agent::shell_result::Result::Timeout(timeout)) => serde_json::json!({
            "timeout": true,
            "timeout_ms": timeout.timeout_ms,
            "command": timeout.command,
        })
        .to_string(),
        Some(agent::shell_result::Result::Rejected(_))
        | Some(agent::shell_result::Result::PermissionDenied(_)) => {
            r#"{"error":"command rejected"}"#.to_owned()
        }
        Some(agent::shell_result::Result::SpawnError(error)) => {
            serde_json::json!({"error": error.error}).to_string()
        }
        None => r#"{"error":"empty shell result"}"#.to_owned(),
    }
}

fn summarize_shell_stream(stream: &agent::ShellStream) -> String {
    match stream.event.as_ref() {
        Some(agent::shell_stream::Event::Exit(exit)) => serde_json::json!({
            "exit_code": exit.code,
            "cwd": exit.cwd,
        })
        .to_string(),
        Some(agent::shell_stream::Event::Rejected(_))
        | Some(agent::shell_stream::Event::PermissionDenied(_)) => {
            r#"{"error":"command rejected"}"#.to_owned()
        }
        Some(agent::shell_stream::Event::Backgrounded(_)) => r#"{"backgrounded":true}"#.to_owned(),
        Some(agent::shell_stream::Event::Stdout(stdout)) => {
            serde_json::json!({"stdout": stdout.data}).to_string()
        }
        Some(agent::shell_stream::Event::Stderr(stderr)) => {
            serde_json::json!({"stderr": stderr.data}).to_string()
        }
        _ => r#"{"result":"ok"}"#.to_owned(),
    }
}

fn summarize_grep_success(success: &agent::GrepSuccess) -> String {
    let mut files = serde_json::Map::new();
    for (path, result) in &success.workspace_results {
        let value = match result.result.as_ref() {
            Some(agent::grep_union_result::Result::Content(content)) => serde_json::json!({
                "matches": content
                    .matches
                    .iter()
                    .flat_map(|file_match| {
                        file_match.matches.iter().map(|match_item| {
                            serde_json::json!({
                                "file": file_match.file,
                                "line": match_item.line_number,
                                "content": match_item.content,
                            })
                        })
                    })
                    .collect::<Vec<_>>(),
            }),
            Some(agent::grep_union_result::Result::Files(files)) => serde_json::json!(files.files),
            Some(agent::grep_union_result::Result::Count(counts)) => {
                serde_json::json!({"total_matches": counts.total_matches})
            }
            None => serde_json::json!({}),
        };
        files.insert(path.clone(), value);
    }
    serde_json::json!({
        "pattern": success.pattern,
        "output_mode": success.output_mode,
        "results": files,
    })
    .to_string()
}

fn summarize_ls_tree(node: Option<&agent::LsDirectoryTreeNode>) -> String {
    fn collect(node: &agent::LsDirectoryTreeNode, depth: usize, out: &mut Vec<String>) {
        if depth > 4 {
            return;
        }
        out.push(node.abs_path.clone());
        for file in &node.children_files {
            out.push(file.name.clone());
        }
        for child in &node.children_dirs {
            collect(child, depth + 1, out);
        }
    }
    let mut entries = Vec::new();
    if let Some(node) = node {
        collect(node, 0, &mut entries);
    }
    serde_json::json!({ "paths": entries }).to_string()
}

// ---------------------------------------------------------------------------
// Prompt rendering and answer parsing
// ---------------------------------------------------------------------------

fn build_review_prompt(request: &ai::StreamBugBotRequest) -> String {
    let mut sections = Vec::new();
    sections.push(
        "Review the provided git diff and find concrete bugs, regressions, or correctness issues. \
         Focus on actionable findings with file and line references."
            .to_owned(),
    );
    if let Some(instructions) = request
        .user_instructions
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        sections.push(format!("User instructions:\n{instructions}"));
    }
    if let Some(guidelines) = request
        .bug_detection_guidelines
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        sections.push(format!("Bug detection guidelines:\n{guidelines}"));
    }
    sections.push(format!("Git diff:\n{}", render_git_diff(&request.git_diff)));
    if !request.context_files.is_empty() {
        let mut context = String::new();
        for file in &request.context_files {
            if file.relative_workspace_path.trim().is_empty() {
                continue;
            }
            context.push_str(&format!("\n\nFile: {}\n", file.relative_workspace_path));
            if !file.contents.trim().is_empty() {
                context.push_str(&file.contents);
                context.push('\n');
            }
        }
        if !context.is_empty() {
            sections.push(format!("Context files:{context}"));
        }
    }
    sections.join("\n\n")
}

fn render_git_diff(diff: &Option<ai::GitDiff>) -> String {
    let Some(diff) = diff else {
        return "<empty diff>".to_owned();
    };
    if diff.diffs.is_empty() {
        return "<empty diff>".to_owned();
    }
    let mut rendered = String::new();
    for (index, file) in diff.diffs.iter().enumerate() {
        if index > 0 {
            rendered.push_str("\n\n");
        }
        let from = if file.from.is_empty() {
            "/dev/null"
        } else {
            file.from.as_str()
        };
        let to = if file.to.is_empty() {
            "/dev/null"
        } else {
            file.to.as_str()
        };
        rendered.push_str(&format!("diff --git a/{from} b/{to}"));
        for chunk in &file.chunks {
            rendered.push('\n');
            rendered.push_str(&chunk.content);
        }
    }
    if rendered.is_empty() {
        "<empty diff>".to_owned()
    } else {
        rendered
    }
}

/// Parses the model's final review answer into bug reports and a summary
/// (fork `parseBugBotResponse` semantics, including the confidence rules:
/// qualitative labels keep the optional native score unset).
fn parse_review_answer(answer: &str) -> Result<(Vec<ai::BugReport>, String)> {
    let trimmed = &strip_code_fence(answer.trim());
    if trimmed.eq_ignore_ascii_case("NO_ISSUES") || trimmed == "[]" {
        return Ok((Vec::new(), "No issues found".to_owned()));
    }
    let mut array_text = trimmed.to_owned();
    let mut wrapped_summary = String::new();
    if trimmed.starts_with('{') {
        let wrap: serde_json::Value = serde_json::from_str(trimmed.as_str())
            .map_err(|_| Error::Provider("provider returned malformed review JSON".into()))?;
        array_text = ["bugs", "issues", "reports"]
            .iter()
            .find_map(|key| wrap.get(key).map(serde_json::Value::to_string))
            .ok_or_else(|| {
                Error::Provider(
                    "provider returned no valid review result; expected an issue array or NO_ISSUES"
                        .into(),
                )
            })?;
        if let Some(value) = wrap.get("summary").and_then(serde_json::Value::as_str) {
            wrapped_summary = value.to_owned();
        }
    }
    let parsed: Vec<serde_json::Value> = serde_json::from_str(&array_text).map_err(|_| {
        Error::Provider(
            "provider returned no valid review result; expected an issue array or NO_ISSUES".into(),
        )
    })?;
    let mut reports = Vec::with_capacity(parsed.len());
    for (index, item) in parsed.iter().enumerate() {
        let description = item
            .get("description")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                Error::Provider("provider returned an issue without a description".into())
            })?;
        let confidence = parse_confidence(item.get("confidence"))?;
        let file = item
            .get("file")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned();
        let start_line = item
            .get("start_line")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(1)
            .max(1) as i32;
        let end_line = item
            .get("end_line")
            .and_then(serde_json::Value::as_i64)
            .map(|value| value.max(i64::from(start_line)) as i32)
            .unwrap_or(start_line);
        let title = item
            .get("title")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(description)
            .to_owned();
        let severity = item
            .get("severity")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("medium")
            .to_owned();
        reports.push(ai::BugReport {
            id: format!("bug-{}", index + 1),
            description: description.to_owned(),
            title: Some(title),
            severity: Some(severity),
            rationale: item
                .get("rationale")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned),
            confidence,
            locations: (!file.is_empty())
                .then(|| {
                    vec![ai::BugLocation {
                        file: file.clone(),
                        start_line,
                        end_line,
                        code_lines: Vec::new(),
                    }]
                })
                .unwrap_or_default(),
            category: None,
        });
    }
    if reports.is_empty() {
        return Ok((Vec::new(), "No issues found".to_owned()));
    }
    let summary = if wrapped_summary.trim().is_empty() {
        format!("Found {} issue(s)", reports.len())
    } else {
        wrapped_summary
    };
    Ok((reports, summary))
}

fn parse_confidence(value: Option<&serde_json::Value>) -> Result<Option<f32>> {
    match value {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::Number(score)) => {
            let score = score.as_f64().unwrap_or_default();
            if !(0.0..=1.0).contains(&score) {
                return Err(Error::Provider(
                    "review confidence must be between 0 and 1".into(),
                ));
            }
            Ok(Some(score as f32))
        }
        Some(serde_json::Value::String(label)) => {
            let label = label.trim().to_ascii_lowercase();
            if !matches!(label.as_str(), "low" | "medium" | "high") {
                return Err(Error::Provider("unknown review confidence label".into()));
            }
            Ok(None)
        }
        Some(_) => Err(Error::Provider(
            "review confidence must be a number or confidence label".into(),
        )),
    }
}

fn strip_code_fence(value: &str) -> String {
    let trimmed = value.trim();
    if !trimmed.starts_with("```") {
        return trimmed.to_owned();
    }
    let mut lines: Vec<&str> = trimmed.lines().collect();
    if let Some(first) = lines.first() {
        if first.starts_with("```") {
            lines.remove(0);
        }
    }
    if lines
        .last()
        .is_some_and(|line| line.trim_start().starts_with("```"))
    {
        lines.pop();
    }
    lines.join("\n").trim().to_owned()
}

#[cfg(test)]
pub(crate) fn session_table_for_tests() -> &'static SessionTable {
    sessions()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::ReviewBilling;
    use crate::store::ReviewSettings;

    fn byok(model_id: &str) -> ReviewSettings {
        ReviewSettings {
            billing: ReviewBilling::Byok,
            model_id: model_id.to_owned(),
        }
    }

    #[test]
    fn default_review_settings_are_byok_without_a_model() {
        assert!(ReviewSettings::default().is_byok());
        assert!(!ReviewSettings::default().is_native());
        assert!(byok("model-hash").is_byok());
        assert!(ReviewSettings {
            billing: ReviewBilling::Native,
            ..byok("model-hash")
        }
        .is_native());
    }

    #[test]
    fn empty_answers_are_no_issues_and_invalid_output_fails() {
        for answer in [
            "NO_ISSUES",
            "[]",
            "```json\n[]\n```",
            r#"{"bugs":[],"summary":"No defects"}"#,
        ] {
            let (reports, summary) = parse_review_answer(answer).unwrap();
            assert!(reports.is_empty(), "{answer}");
            assert_eq!(summary, "No issues found");
        }
        for answer in [
            "",
            "I could not review this code",
            "{",
            "null",
            "{}",
            "[{}]",
            r#"{"bugs":null}"#,
        ] {
            assert!(parse_review_answer(answer).is_err(), "{answer}");
        }
    }

    #[test]
    fn valid_finding_keeps_file_lines_and_defaults() {
        let (reports, summary) = parse_review_answer(
            r#"[{"title":"Wrong sum","description":"add subtracts b","file":"calc.py","start_line":2,"end_line":2,"severity":"high"}]"#,
        )
        .unwrap();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].locations[0].file, "calc.py");
        assert_eq!(reports[0].locations[0].start_line, 2);
        assert_eq!(reports[0].title.as_deref(), Some("Wrong sum"));
        assert_eq!(summary, "Found 1 issue(s)");

        let (reports, _) =
            parse_review_answer(r#"[{"description":"Wrong subtotal","confidence":0.85}]"#).unwrap();
        assert_eq!(reports[0].confidence, Some(0.85));
        assert_eq!(reports[0].severity.as_deref(), Some("medium"));
        assert!(reports[0].locations.is_empty());
    }

    #[test]
    fn qualitative_confidence_never_invents_a_score() {
        for confidence in [
            r#""high""#,
            r#""medium""#,
            r#""low""#,
            r#"" HIGH ""#,
            "null",
        ] {
            let answer = format!(
                r#"[{{"description":"subtotal subtracts quantity","file":"pricing.py","start_line":11,"confidence":{confidence}}}]"#
            );
            let (reports, _) = parse_review_answer(&answer).unwrap();
            assert!(reports[0].confidence.is_none(), "{confidence}");
        }
        for confidence in ["true", "2", "-0.1", r#""unknown""#, "{}"] {
            let answer = format!(r#"[{{"description":"x","confidence":{confidence}}}]"#);
            assert!(parse_review_answer(&answer).is_err(), "{confidence}");
        }
    }

    #[test]
    fn review_tool_schemas_resolve_from_the_cursor_catalog() {
        let tools = review_tools();
        let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
        assert_eq!(names, REVIEW_TOOLS);
        for tool in &tools {
            assert!(tool.parameters.is_object(), "{} schema", tool.name);
        }
    }

    #[test]
    fn tool_translation_maps_native_shapes() {
        let shell = crate::model::ToolCall {
            index: 0,
            call_id: "call-1".into(),
            model_call_id: String::new(),
            name: "Shell".into(),
            arguments_text: String::new(),
            arguments: serde_json::json!({
                "command": "cargo test",
                "working_directory": "server",
                "block_until_ms": 5000,
                "description": "run tests",
            }),
            argument_error: None,
        };
        let tool_call = build_tool_call_proto(&shell).unwrap().unwrap();
        let agent::tool_call::Tool::ShellToolCall(shell) = tool_call.tool.unwrap() else {
            panic!("expected shell tool call");
        };
        let args = shell.args.unwrap();
        assert_eq!(args.command, "cargo test");
        assert_eq!(args.timeout, 5000);
        assert_eq!(
            args.timeout_behavior,
            agent::TimeoutBehavior::Background as i32
        );
        assert_eq!(args.hard_timeout, Some(86_400_000));
    }

    #[test]
    fn tool_translation_reports_missing_command_and_unsupported_tools() {
        let shell = crate::model::ToolCall {
            index: 0,
            call_id: "call-1".into(),
            model_call_id: String::new(),
            name: "Shell".into(),
            arguments_text: String::new(),
            arguments: serde_json::json!({}),
            argument_error: None,
        };
        assert!(build_tool_call_proto(&shell).is_err());
        let call = crate::model::ToolCall {
            index: 0,
            call_id: "call-1".into(),
            model_call_id: String::new(),
            name: "WebSearch".into(),
            arguments_text: String::new(),
            arguments: serde_json::json!({}),
            argument_error: None,
        };
        assert!(build_tool_call_proto(&call).unwrap().is_none());
    }

    #[test]
    fn tool_translation_argument_error_fails_closed() {
        let call = crate::model::ToolCall {
            index: 0,
            call_id: "call-1".into(),
            model_call_id: String::new(),
            name: "Read".into(),
            arguments_text: String::new(),
            arguments: serde_json::Value::Null,
            argument_error: Some("broken json".into()),
        };
        assert!(build_tool_call_proto(&call).is_err());
    }

    #[test]
    fn exec_request_covers_every_exec_variant() {
        use agent::tool_call::Tool;
        let cases: Vec<(agent::ToolCall, agent::exec_server_message::Message)> = vec![
            (
                agent::ToolCall {
                    tool: Some(Tool::ShellToolCall(agent::ShellToolCall {
                        args: Some(agent::ShellArgs {
                            command: "ls".into(),
                            tool_call_id: "c1".into(),
                            ..Default::default()
                        }),
                        ..Default::default()
                    })),
                    ..Default::default()
                },
                agent::exec_server_message::Message::ShellStreamArgs(agent::ShellArgs {
                    command: "ls".into(),
                    tool_call_id: "c1".into(),
                    ..Default::default()
                }),
            ),
            (
                agent::ToolCall {
                    tool: Some(Tool::ReadToolCall(agent::ReadToolCall {
                        args: Some(agent::ReadToolArgs {
                            path: "a.rs".into(),
                            offset: Some(4),
                            limit: Some(20),
                            ..Default::default()
                        }),
                        ..Default::default()
                    })),
                    tool_call_id: Some("c2".into()),
                    ..Default::default()
                },
                agent::exec_server_message::Message::ReadArgs(agent::ReadArgs {
                    path: "a.rs".into(),
                    tool_call_id: "c2".into(),
                    offset: Some(4),
                    limit: Some(20),
                    encoding_hint: None,
                }),
            ),
            (
                agent::ToolCall {
                    tool: Some(Tool::EditToolCall(agent::EditToolCall {
                        args: Some(agent::EditArgs {
                            path: "a.rs".into(),
                            stream_content: Some("body".into()),
                        }),
                        ..Default::default()
                    })),
                    ..Default::default()
                },
                agent::exec_server_message::Message::WriteArgs(agent::WriteArgs {
                    path: "a.rs".into(),
                    file_text: "body".into(),
                    return_file_content_after_write: true,
                    ..Default::default()
                }),
            ),
            (
                agent::ToolCall {
                    tool: Some(Tool::GlobToolCall(agent::GlobToolCall {
                        args: Some(agent::GlobToolArgs {
                            glob_pattern: "*.rs".into(),
                            target_directory: Some("src".into()),
                        }),
                        ..Default::default()
                    })),
                    ..Default::default()
                },
                agent::exec_server_message::Message::LsArgs(agent::LsArgs {
                    path: "src".into(),
                    ..Default::default()
                }),
            ),
            (
                agent::ToolCall {
                    tool: Some(Tool::GlobToolCall(agent::GlobToolCall {
                        args: Some(agent::GlobToolArgs {
                            glob_pattern: "*.rs".into(),
                            target_directory: None,
                        }),
                        ..Default::default()
                    })),
                    ..Default::default()
                },
                agent::exec_server_message::Message::LsArgs(agent::LsArgs {
                    path: ".".into(),
                    ..Default::default()
                }),
            ),
        ];
        for (tool_call, expected) in cases {
            let request = exec_request_for(&tool_call, 1, "exec-x-1").unwrap();
            assert_eq!(request.id, 1);
            assert_eq!(request.exec_id, "exec-x-1");
            assert_eq!(request.message.unwrap(), expected);
        }
    }

    #[test]
    fn exec_results_project_to_model_text() {
        use agent::exec_client_message::Message;
        let shell = agent::ExecClientMessage {
            message: Some(Message::ShellResult(agent::ShellResult {
                result: Some(agent::shell_result::Result::Success(agent::ShellSuccess {
                    exit_code: 0,
                    stdout: "ok".into(),
                    stderr: String::new(),
                    ..Default::default()
                })),
                ..Default::default()
            })),
            ..Default::default()
        };
        assert_eq!(
            summarize_exec_result(&shell),
            r#"{"exit_code":0,"stderr":"","stdout":"ok"}"#
        );
        let read = agent::ExecClientMessage {
            message: Some(Message::ReadResult(agent::ReadResult {
                result: Some(agent::read_result::Result::Error(agent::ReadError {
                    path: "a.rs".into(),
                    error: "missing".into(),
                })),
            })),
            ..Default::default()
        };
        assert_eq!(summarize_exec_result(&read), r#"{"error":"missing"}"#);
    }

    #[tokio::test]
    async fn shell_stream_accumulates_until_exit() {
        let session = PendingReview {
            start: Mutex::new(None),
            start_signal: Notify::new(),
            waits: Mutex::new(HashMap::new()),
            touched: Mutex::new(Instant::now()),
        };
        let (sender, receiver) = oneshot::channel();
        session.waits.lock().insert(
            "exec-shell-1".into(),
            ToolWait {
                shell: None,
                result: sender,
            },
        );
        let stream_event = |event: agent::shell_stream::Event| agent::ExecClientMessage {
            exec_id: "exec-shell-1".into(),
            message: Some(agent::exec_client_message::Message::ShellStream(
                agent::ShellStream { event: Some(event) },
            )),
            ..Default::default()
        };
        deliver_exec_result(
            &session,
            stream_event(agent::shell_stream::Event::Stdout(
                agent::ShellStreamStdout {
                    data: "partial ".into(),
                    ..Default::default()
                },
            )),
        )
        .await;
        // The non-terminal stdout event keeps the wait registered.
        assert!(session.waits.lock().contains_key("exec-shell-1"));
        deliver_exec_result(
            &session,
            stream_event(agent::shell_stream::Event::Exit(agent::ShellStreamExit {
                code: 3,
                cwd: "/tmp".into(),
                ..Default::default()
            })),
        )
        .await;
        let summary = receiver.await.unwrap();
        assert!(summary.contains(r#""exit_code":3"#));
        assert!(summary.contains("partial"));
        assert!(summary.contains(r#""cwd":"/tmp""#));
    }

    #[tokio::test]
    async fn review_payloads_claim_sessions_but_agent_payloads_do_not() {
        let table = session_table_for_tests();
        let start = ai::StreamBugBotAgenticClientMessage {
            message: Some(ai::stream_bug_bot_agentic_client_message::Message::Start(
                ai::StreamBugBotRequest {
                    user_instructions: Some("Review".into()),
                    ..Default::default()
                },
            )),
        }
        .encode_to_vec();
        assert!(review_bidi_append("review-claim", 0, &start).await.unwrap());
        assert!(table.claimed("review-claim").is_some());
        let session = table.claimed("review-claim").unwrap();
        assert!(session.start.lock().is_some());
        drop(table.claimed("review-claim"));

        // An agent RunRequest with an explicit model never becomes review.
        let agent_payload = agent::AgentClientMessage {
            message: Some(agent::agent_client_message::Message::RunRequest(
                agent::AgentRunRequest {
                    conversation_id: Some("conv".into()),
                    requested_model: Some(agent::RequestedModel {
                        model_id: "gpt-x".into(),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )),
        }
        .encode_to_vec();
        assert!(!review_bidi_append("agent-claim", 0, &agent_payload)
            .await
            .unwrap());
        assert!(table.claimed("agent-claim").is_none());

        // Exec results without a claimed session stay with the agent path.
        let result = ai::StreamBugBotAgenticClientMessage {
            message: Some(
                ai::stream_bug_bot_agentic_client_message::Message::ExecClientMessage(
                    agent::ExecClientMessage {
                        exec_id: "exec-1".into(),
                        ..Default::default()
                    },
                ),
            ),
        }
        .encode_to_vec();
        assert!(!review_bidi_append("review-other", 0, &result)
            .await
            .unwrap());

        // With the session claimed, exec results keep the review route.
        table.get_or_create("review-claimed");
        assert!(review_bidi_append("review-claimed", 0, &result)
            .await
            .unwrap());

        // Retried seqnos are idempotent.
        let start_payload = ai::StreamBugBotAgenticClientMessage {
            message: Some(ai::stream_bug_bot_agentic_client_message::Message::Start(
                ai::StreamBugBotRequest {
                    user_instructions: Some("Again".into()),
                    ..Default::default()
                },
            )),
        }
        .encode_to_vec();
        assert!(review_bidi_append("review-dedup", 4, &start_payload)
            .await
            .unwrap());
        assert!(review_bidi_append("review-dedup", 4, &start_payload)
            .await
            .unwrap());
        assert!(review_bidi_append("review-dedup", 2, &start_payload)
            .await
            .unwrap());
        let session = table.claimed("review-dedup").unwrap();
        let stored = session.start.lock().clone().unwrap();
        let decoded: ai::StreamBugBotRequest =
            ai::StreamBugBotRequest::decode(stored.as_slice()).unwrap();
        assert_eq!(decoded.user_instructions.as_deref(), Some("Again"));
        drop(table.claimed("review-dedup"));
        drop(table.claimed("review-claimed"));
    }

    #[test]
    fn string_replace_requires_unique_match_without_replace_all() {
        let before = "a\nb\na\n";
        assert!(apply_string_replace(before, "a", "c", false).is_err());
        assert_eq!(
            apply_string_replace(before, "a", "c", true).unwrap(),
            "c\nb\nc\n"
        );
        assert_eq!(
            apply_string_replace("x\ny\n", "y", "z", false).unwrap(),
            "x\nz\n"
        );
        assert!(apply_string_replace("x", "missing", "z", false).is_err());
    }

    #[test]
    fn code_fence_is_stripped() {
        assert_eq!(strip_code_fence("```\nNO_ISSUES\n```"), "NO_ISSUES");
        assert_eq!(strip_code_fence("plain"), "plain");
    }

    #[test]
    fn tool_results_are_truncated_for_the_model() {
        let long = "x".repeat(TOOL_RESULT_LIMIT + 10);
        let truncated = truncate_tool_result(&long);
        // The marker is appended after the cut, like the fork's tail marker.
        assert_eq!(
            truncated.len(),
            TOOL_RESULT_LIMIT + "\n...[review tool output truncated]".len()
        );
        assert!(truncated.ends_with("[review tool output truncated]"));
        assert_eq!(truncate_tool_result("short"), "short");
    }

    #[test]
    fn review_prompt_renders_instructions_diff_and_context() {
        let start = ai::StreamBugBotRequest {
            user_instructions: Some("Focus on panics".into()),
            bug_detection_guidelines: Some("Check lifetimes".into()),
            git_diff: Some(ai::GitDiff {
                diffs: vec![ai::ReviewFileDiff {
                    from: "a.py".into(),
                    to: "a.py".into(),
                    chunks: vec![ai::ReviewDiffChunk {
                        content: "-x\n+y".into(),
                    }],
                }],
            }),
            context_files: vec![ai::CodeBlock {
                relative_workspace_path: "a.py".into(),
                contents: "def add(a, b): return a - b".into(),
            }],
            ..Default::default()
        };
        let prompt = build_review_prompt(&start);
        assert!(prompt.contains("User instructions:\nFocus on panics"));
        assert!(prompt.contains("Bug detection guidelines:\nCheck lifetimes"));
        assert!(prompt.contains("diff --git a/a.py b/a.py"));
        assert!(prompt.contains("Context files:\n\nFile: a.py"));
    }

    #[test]
    fn empty_diff_renders_placeholder() {
        assert_eq!(render_git_diff(&None), "<empty diff>");
        assert_eq!(
            render_git_diff(&Some(ai::GitDiff::default())),
            "<empty diff>"
        );
    }

    #[test]
    fn review_paths_are_detected() {
        for path in REVIEW_PATHS {
            assert!(is_review_path(path));
        }
        assert!(!is_review_path("/agent.v1.AgentService/RunSSE"));
        assert!(!is_review_path(
            "/aiserver.v1.AiService/WriteGitCommitMessage"
        ));
    }
}
