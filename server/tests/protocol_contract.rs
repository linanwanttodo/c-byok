//! Offline contract tests for the Cursor agent wire protocol.
//!
//! These tests build messages with the same prost types the server uses and
//! push them through the real server codecs and live-event parser. They never
//! start Cursor, open a socket, or touch the network.

use prost::Message;

use cursor_server::{
    api::cursor::bidi,
    cursor::{
        live::{server_message_events, LiveEvent},
        protocol::{
            connect, events,
            proto::{agent::v1 as pb, aiserver::v1 as ai},
        },
    },
};

fn injected_message(text: &str, message_id: &str, conversation_id: &str) -> pb::AgentClientMessage {
    pb::AgentClientMessage {
        message: Some(pb::agent_client_message::Message::RunRequest(
            pb::AgentRunRequest {
                conversation_id: Some(conversation_id.into()),
                action: Some(pb::ConversationAction {
                    action: Some(pb::conversation_action::Action::UserMessageAction(
                        pb::UserMessageAction {
                            user_message: Some(pb::UserMessage {
                                text: text.into(),
                                message_id: message_id.into(),
                                ..Default::default()
                            }),
                            ..Default::default()
                        },
                    )),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )),
    }
}

fn injected_fields(message: &pb::AgentClientMessage) -> (&str, &str, Option<&str>) {
    let pb::agent_client_message::Message::RunRequest(request) =
        message.message.as_ref().expect("run request")
    else {
        panic!("expected run_request");
    };
    let action = request
        .action
        .as_ref()
        .and_then(|action| action.action.as_ref())
        .expect("conversation action");
    let pb::conversation_action::Action::UserMessageAction(action) = action else {
        panic!("expected user_message_action");
    };
    let user = action.user_message.as_ref().expect("user message");
    (
        user.text.as_str(),
        user.message_id.as_str(),
        request.conversation_id.as_deref(),
    )
}

fn bidi_request(payload: Vec<u8>) -> ai::BidiAppendRequest {
    ai::BidiAppendRequest {
        request_id: Some(ai::BidiRequestId {
            request_id: "contract-request".into(),
        }),
        append_seqno: 7,
        data: String::new(),
        data_binary: payload,
    }
}

fn push_varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

fn append_bytes_field(out: &mut Vec<u8>, field: u32, value: &[u8]) {
    push_varint(out, (u64::from(field) << 3) | 2);
    push_varint(out, value.len() as u64);
    out.extend_from_slice(value);
}

fn shell_call() -> pb::ToolCall {
    pb::ToolCall {
        tool: Some(pb::tool_call::Tool::ShellToolCall(Default::default())),
        ..Default::default()
    }
}

#[test]
fn phone_injection_round_trips_through_server_codecs() {
    let message = injected_message("message from phone", "mobile:1", "conversation-1");

    let binary = bidi::decode(&bidi_request(message.encode_to_vec())).expect("binary append");
    assert_eq!(binary.seqno, 7);
    assert_eq!(
        injected_fields(&binary.message),
        ("message from phone", "mobile:1", Some("conversation-1"))
    );

    let hex_request = ai::BidiAppendRequest {
        data: hex::encode(message.encode_to_vec()),
        data_binary: Vec::new(),
        ..bidi_request(Vec::new())
    };
    let decoded = bidi::decode(&hex_request).expect("hex append");
    assert_eq!(
        injected_fields(&decoded.message),
        ("message from phone", "mobile:1", Some("conversation-1"))
    );

    let frame = connect::encode_message(&message).expect("connect frame");
    let framed: pb::AgentClientMessage = connect::decode_unary(&frame).expect("connect decode");
    assert_eq!(
        injected_fields(&framed),
        ("message from phone", "mobile:1", Some("conversation-1"))
    );
}

#[test]
fn interaction_updates_are_recognized_by_the_live_parser() {
    let conversation = "conversation-1";

    let text = events::server_interaction(pb::interaction_update::Message::TextDelta(
        pb::TextDeltaUpdate {
            text: "hello".into(),
            is_server_notice: false,
        },
    ));
    assert_eq!(
        server_message_events(conversation, &text),
        vec![LiveEvent::AssistantDelta {
            conversation_id: conversation.into(),
            text: "hello".into(),
        }]
    );

    let thinking = events::server_interaction(pb::interaction_update::Message::ThinkingDelta(
        pb::ThinkingDeltaUpdate {
            text: "plan".into(),
            thinking_style: Some(pb::ThinkingStyle::Default as i32),
        },
    ));
    assert_eq!(
        server_message_events(conversation, &thinking),
        vec![LiveEvent::ThinkingDelta {
            conversation_id: conversation.into(),
            text: "plan".into(),
        }]
    );

    let started = events::server_interaction(pb::interaction_update::Message::ToolCallStarted(
        pb::ToolCallStartedUpdate {
            call_id: "call-1".into(),
            tool_call: Some(shell_call()),
            model_call_id: "model-call-1".into(),
        },
    ));
    assert_eq!(
        server_message_events(conversation, &started),
        vec![LiveEvent::ToolCall {
            conversation_id: conversation.into(),
            call_id: "call-1".into(),
            name: "shell".into(),
            phase: "started",
        }]
    );

    let completed = events::server_interaction(pb::interaction_update::Message::ToolCallCompleted(
        pb::ToolCallCompletedUpdate {
            call_id: "call-1".into(),
            tool_call: Some(shell_call()),
            model_call_id: "model-call-1".into(),
        },
    ));
    assert_eq!(
        server_message_events(conversation, &completed),
        vec![LiveEvent::ToolCall {
            conversation_id: conversation.into(),
            call_id: "call-1".into(),
            name: "shell".into(),
            phase: "completed",
        }]
    );

    let appended = events::user_message_appended(pb::UserMessage {
        text: "from phone".into(),
        message_id: "mobile:1".into(),
        ..Default::default()
    });
    assert_eq!(
        server_message_events(conversation, &appended),
        vec![LiveEvent::UserMessage {
            conversation_id: conversation.into(),
            text: "from phone".into(),
            message_id: "mobile:1".into(),
        }]
    );

    let ended = events::turn_ended(None);
    assert_eq!(
        server_message_events(conversation, &ended),
        vec![LiveEvent::TurnEnded {
            conversation_id: conversation.into(),
        }]
    );

    let queued = events::context_injection_queued("injection-1".into());
    assert_eq!(
        server_message_events(conversation, &queued),
        vec![LiveEvent::Injection {
            conversation_id: conversation.into(),
            injection_id: "injection-1".into(),
            phase: "queued",
        }]
    );
}

#[test]
fn server_message_codec_round_trips_recognized_updates() {
    let message = events::server_interaction(pb::interaction_update::Message::TextDelta(
        pb::TextDeltaUpdate {
            text: "streamed".into(),
            is_server_notice: false,
        },
    ));
    let frame = connect::encode_message(&message).expect("connect frame");
    let decoded: pb::AgentServerMessage = connect::decode_unary(&frame).expect("connect decode");
    assert_eq!(
        server_message_events("conversation-1", &decoded),
        vec![LiveEvent::AssistantDelta {
            conversation_id: "conversation-1".into(),
            text: "streamed".into(),
        }]
    );
}

#[test]
fn checkpoint_updates_round_trip_but_are_not_phone_live_events() {
    let message = pb::AgentServerMessage {
        ttft_breakdown: None,
        message: Some(
            pb::agent_server_message::Message::ConversationCheckpointUpdate(
                pb::ConversationStateStructure::default(),
            ),
        ),
    };
    let frame = connect::encode_message(&message).expect("connect frame");
    let decoded: pb::AgentServerMessage = connect::decode_unary(&frame).expect("connect decode");
    assert!(matches!(
        decoded.message,
        Some(pb::agent_server_message::Message::ConversationCheckpointUpdate(_))
    ));
    assert!(server_message_events("conversation-1", &decoded).is_empty());
}

#[test]
fn unknown_fields_and_oneof_variants_are_forward_compatible() {
    let known = injected_message("message from phone", "mobile:1", "conversation-1");
    let mut payload = known.encode_to_vec();
    append_bytes_field(&mut payload, 20, b"future-client-message");
    let decoded = bidi::decode(&bidi_request(payload)).expect("known message with unknown field");
    assert_eq!(
        injected_fields(&decoded.message),
        ("message from phone", "mobile:1", Some("conversation-1"))
    );

    let mut unknown_only = Vec::new();
    append_bytes_field(&mut unknown_only, 20, b"future-client-message");
    let decoded = bidi::decode(&bidi_request(unknown_only)).expect("unknown oneof arm");
    assert!(decoded.message.message.is_none());

    let text = events::server_interaction(pb::interaction_update::Message::TextDelta(
        pb::TextDeltaUpdate {
            text: "still parsed".into(),
            is_server_notice: false,
        },
    ));
    let mut outer = text.encode_to_vec();
    append_bytes_field(&mut outer, 9, b"future-server-field");
    let decoded = pb::AgentServerMessage::decode(outer.as_slice()).expect("unknown server field");
    assert_eq!(
        server_message_events("conversation-1", &decoded),
        vec![LiveEvent::AssistantDelta {
            conversation_id: "conversation-1".into(),
            text: "still parsed".into(),
        }]
    );

    let mut inner = pb::InteractionUpdate {
        message: Some(pb::interaction_update::Message::TextDelta(
            pb::TextDeltaUpdate {
                text: "known arm".into(),
                is_server_notice: false,
            },
        )),
    }
    .encode_to_vec();
    append_bytes_field(&mut inner, 24, b"future-interaction-update");
    let mut outer = Vec::new();
    append_bytes_field(&mut outer, 1, &inner);
    let decoded = pb::AgentServerMessage::decode(outer.as_slice()).expect("known plus unknown arm");
    assert_eq!(
        server_message_events("conversation-1", &decoded),
        vec![LiveEvent::AssistantDelta {
            conversation_id: "conversation-1".into(),
            text: "known arm".into(),
        }]
    );

    let mut unknown_inner = Vec::new();
    append_bytes_field(&mut unknown_inner, 24, b"future-interaction-update");
    let mut unknown_outer = Vec::new();
    append_bytes_field(&mut unknown_outer, 1, &unknown_inner);
    let decoded =
        pb::AgentServerMessage::decode(unknown_outer.as_slice()).expect("unknown interaction arm");
    assert!(server_message_events("conversation-1", &decoded).is_empty());
}
