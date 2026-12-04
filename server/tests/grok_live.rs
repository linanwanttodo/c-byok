//! Verifies the mobile gateway's view of an active Cursor run.

#[path = "support/fake_provider.rs"]
mod fake_provider;
#[path = "support/fixtures.rs"]
mod fixtures;

use std::{sync::Arc, time::Duration};

use bytes::Bytes;
use cursor_server::{
    cursor::{
        live::LiveEvent,
        prompting::{PromptAssets, PromptCompiler},
        protocol::{connect, proto::agent::v1 as pb},
        TransportCommand, TransportHandle, TransportRegistry,
    },
    provider::{FinishReason, ModelEvent},
};
use prost::Message;
use tokio::sync::mpsc::UnboundedReceiver;

#[tokio::test]
async fn mobile_injection_reaches_the_active_run_and_announces_the_user_message() {
    let (_directory, store) = fixtures::temp_store().await;
    let provider = fake_provider::FakeProvider::default();
    provider.push_pending();
    provider.push(text_response("continued after the phone message"));
    let registry = TransportRegistry::new(store, Arc::new(provider.clone()), prompt_compiler());
    let handle = registry.get_or_create("grok-request").await.unwrap();
    let mut output = handle.subscribe();
    let mut live = registry.live().subscribe();
    handle
        .command(TransportCommand::Append {
            seqno: 0,
            message: Box::new(client_run()),
        })
        .await
        .unwrap();

    let mut seqno = 1;
    wait_until_active(&registry, &handle, &mut output, &mut seqno).await;
    let active = registry.conversations().active().await;
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].conversation_id, "phone-conversation");
    assert!(!active[0].run_id.is_empty());
    assert_eq!(active[0].request_id, "grok-request");

    let message_id = registry
        .conversations()
        .send_user_message("phone-conversation", "from the phone")
        .await
        .unwrap();
    assert!(message_id.starts_with("mobile:"));

    let mut saw_appended = false;
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(5), output.recv())
            .await
            .expect("run output")
            .expect("open output");
        let Some((flags, payload)) = first_frame(&frame) else {
            continue;
        };
        if flags & connect::END_STREAM_FLAG != 0 {
            break;
        }
        let message = pb::AgentServerMessage::decode(payload).unwrap();
        if let Some(pb::agent_server_message::Message::InteractionUpdate(update)) = &message.message
        {
            if let Some(pb::interaction_update::Message::UserMessageAppended(appended)) =
                &update.message
            {
                saw_appended |= appended
                    .user_message
                    .as_ref()
                    .is_some_and(|user| user.message_id == message_id);
            }
        }
        respond(&handle, &message, &mut seqno).await;
    }

    assert!(saw_appended, "Cursor must receive user_message_appended");
    let requests = provider.requests();
    assert_eq!(requests.len(), 2);
    assert!(
        serde_json::to_string(&requests[1].history)
            .unwrap()
            .contains("from the phone"),
        "the injected message must join the next model request"
    );

    let mut live_user_message = false;
    let mut live_run_ended = false;
    while let Ok(event) = live.try_recv() {
        match event {
            LiveEvent::UserMessage { message_id: id, .. } => {
                live_user_message |= id == message_id;
            }
            LiveEvent::RunStatus { status, .. } => {
                live_run_ended |= status == "ended";
            }
            _ => {}
        }
    }
    assert!(live_user_message, "the phone must see its own user message");
    assert!(live_run_ended, "the phone must observe the run ending");
}

#[tokio::test]
async fn unknown_conversations_are_rejected_explicitly() {
    let (_directory, store) = fixtures::temp_store().await;
    let registry = TransportRegistry::new(
        store,
        Arc::new(fake_provider::FakeProvider::default()),
        prompt_compiler(),
    );
    let error = registry
        .conversations()
        .send_user_message("missing", "hello")
        .await
        .unwrap_err();
    assert!(error.to_string().contains("is not active"));
}

async fn wait_until_active(
    registry: &TransportRegistry,
    handle: &TransportHandle,
    output: &mut UnboundedReceiver<Bytes>,
    seqno: &mut i64,
) {
    for _ in 0..100 {
        if !registry.conversations().active().await.is_empty() {
            return;
        }
        let Ok(Some(frame)) = tokio::time::timeout(Duration::from_millis(100), output.recv()).await
        else {
            continue;
        };
        let Some((flags, payload)) = first_frame(&frame) else {
            continue;
        };
        if flags & connect::END_STREAM_FLAG != 0 {
            break;
        }
        let message = pb::AgentServerMessage::decode(payload).unwrap();
        respond(handle, &message, seqno).await;
    }
    panic!("run did not become active");
}

async fn respond(handle: &TransportHandle, message: &pb::AgentServerMessage, seqno: &mut i64) {
    match &message.message {
        Some(pb::agent_server_message::Message::ExecServerMessage(exec))
            if matches!(
                exec.message,
                Some(pb::exec_server_message::Message::RequestContextArgs(_))
            ) =>
        {
            append(
                handle,
                seqno,
                pb::AgentClientMessage {
                    message: Some(pb::agent_client_message::Message::ExecClientControlMessage(
                        pb::ExecClientControlMessage {
                            message: Some(pb::exec_client_control_message::Message::StreamClose(
                                pb::ExecClientStreamClose { id: 0 },
                            )),
                        },
                    )),
                },
            )
            .await;
            append(
                handle,
                seqno,
                pb::AgentClientMessage {
                    message: Some(pb::agent_client_message::Message::ExecClientMessage(
                        pb::ExecClientMessage {
                            id: 0,
                            message: Some(pb::exec_client_message::Message::RequestContextResult(
                                pb::RequestContextResult {
                                    result: Some(pb::request_context_result::Result::Success(
                                        pb::RequestContextSuccess {
                                            request_context: Some(pb::RequestContext::default()),
                                            ..Default::default()
                                        },
                                    )),
                                },
                            )),
                            ..Default::default()
                        },
                    )),
                },
            )
            .await;
        }
        Some(pb::agent_server_message::Message::KvServerMessage(kv)) => {
            append(
                handle,
                seqno,
                pb::AgentClientMessage {
                    message: Some(pb::agent_client_message::Message::KvClientMessage(
                        pb::KvClientMessage {
                            id: kv.id,
                            message: Some(pb::kv_client_message::Message::SetBlobResult(
                                pb::SetBlobResult { error: None },
                            )),
                        },
                    )),
                },
            )
            .await;
        }
        _ => {}
    }
}

async fn append(handle: &TransportHandle, seqno: &mut i64, message: pb::AgentClientMessage) {
    handle
        .command(TransportCommand::Append {
            seqno: *seqno,
            message: Box::new(message),
        })
        .await
        .unwrap();
    *seqno += 1;
}

fn first_frame(frame: &Bytes) -> Option<(u8, Bytes)> {
    connect::decode_frames(frame)
        .ok()
        .and_then(|mut frames| frames.drain(..).next())
}

fn prompt_compiler() -> PromptCompiler {
    let assets = PromptAssets::load(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("prompt/cursor")
            .as_path(),
    )
    .unwrap();
    PromptCompiler::new(assets)
}

fn client_run() -> pb::AgentClientMessage {
    pb::AgentClientMessage {
        message: Some(pb::agent_client_message::Message::RunRequest(
            pb::AgentRunRequest {
                action: Some(pb::ConversationAction {
                    action: Some(pb::conversation_action::Action::UserMessageAction(
                        pb::UserMessageAction {
                            user_message: Some(pb::UserMessage {
                                text: "read".into(),
                                message_id: "phone-user".into(),
                                mode: pb::AgentMode::Agent as i32,
                                ..Default::default()
                            }),
                            ..Default::default()
                        },
                    )),
                    ..Default::default()
                }),
                conversation_id: Some("phone-conversation".into()),
                run_id: Some("phone-run".into()),
                requested_model: Some(pb::RequestedModel {
                    model_id: "test-model".into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )),
    }
}

fn text_response(text: &str) -> Vec<ModelEvent> {
    vec![
        ModelEvent::Start {
            model_call_id: format!("call-{text}"),
        },
        ModelEvent::TextStart,
        ModelEvent::TextDelta(text.into()),
        ModelEvent::TextEnd,
        ModelEvent::Done(FinishReason::Stop),
    ]
}
