//! Normalizes Cursor server messages into phone-safe live events.

use serde::Serialize;
use tokio::sync::broadcast;

use crate::cursor::protocol::proto::agent::v1 as pb;

const EVENT_CAPACITY: usize = 2048;

#[derive(Clone)]
pub struct LiveHub {
    sender: broadcast::Sender<LiveEvent>,
}

impl Default for LiveHub {
    fn default() -> Self {
        Self {
            sender: broadcast::channel(EVENT_CAPACITY).0,
        }
    }
}

impl LiveHub {
    pub fn subscribe(&self) -> broadcast::Receiver<LiveEvent> {
        self.sender.subscribe()
    }

    pub fn publish(&self, event: LiveEvent) {
        let _ = self.sender.send(event);
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LiveEvent {
    AssistantDelta {
        #[serde(rename = "conversationId")]
        conversation_id: String,
        text: String,
    },
    ThinkingDelta {
        #[serde(rename = "conversationId")]
        conversation_id: String,
        text: String,
    },
    UserMessage {
        #[serde(rename = "conversationId")]
        conversation_id: String,
        text: String,
        #[serde(rename = "messageId")]
        message_id: String,
    },
    ToolCall {
        #[serde(rename = "conversationId")]
        conversation_id: String,
        #[serde(rename = "callId")]
        call_id: String,
        name: String,
        phase: &'static str,
    },
    Injection {
        #[serde(rename = "conversationId")]
        conversation_id: String,
        #[serde(rename = "injectionId")]
        injection_id: String,
        phase: &'static str,
    },
    TurnEnded {
        #[serde(rename = "conversationId")]
        conversation_id: String,
    },
    RunStatus {
        #[serde(rename = "conversationId")]
        conversation_id: String,
        status: &'static str,
    },
}

impl LiveEvent {
    pub fn conversation_id(&self) -> &str {
        match self {
            Self::AssistantDelta {
                conversation_id, ..
            }
            | Self::ThinkingDelta {
                conversation_id, ..
            }
            | Self::UserMessage {
                conversation_id, ..
            }
            | Self::ToolCall {
                conversation_id, ..
            }
            | Self::Injection {
                conversation_id, ..
            }
            | Self::TurnEnded { conversation_id }
            | Self::RunStatus {
                conversation_id, ..
            } => conversation_id,
        }
    }
}

pub fn server_message_events(
    conversation_id: &str,
    message: &pb::AgentServerMessage,
) -> Vec<LiveEvent> {
    let Some(pb::agent_server_message::Message::InteractionUpdate(update)) = &message.message
    else {
        return Vec::new();
    };
    let Some(interaction) = &update.message else {
        return Vec::new();
    };
    match interaction {
        pb::interaction_update::Message::TextDelta(delta) if !delta.text.is_empty() => {
            vec![LiveEvent::AssistantDelta {
                conversation_id: conversation_id.into(),
                text: delta.text.clone(),
            }]
        }
        pb::interaction_update::Message::ThinkingDelta(delta) if !delta.text.is_empty() => {
            vec![LiveEvent::ThinkingDelta {
                conversation_id: conversation_id.into(),
                text: delta.text.clone(),
            }]
        }
        pb::interaction_update::Message::UserMessageAppended(appended) => appended
            .user_message
            .as_ref()
            .and_then(user_message_text)
            .map(|text| {
                vec![LiveEvent::UserMessage {
                    conversation_id: conversation_id.into(),
                    text,
                    message_id: appended
                        .user_message
                        .as_ref()
                        .map(|message| message.message_id.clone())
                        .unwrap_or_default(),
                }]
            })
            .unwrap_or_default(),
        pb::interaction_update::Message::ToolCallStarted(started) => vec![LiveEvent::ToolCall {
            conversation_id: conversation_id.into(),
            call_id: started.call_id.clone(),
            name: tool_name(started.tool_call.as_ref()),
            phase: "started",
        }],
        pb::interaction_update::Message::ToolCallCompleted(completed) => {
            vec![LiveEvent::ToolCall {
                conversation_id: conversation_id.into(),
                call_id: completed.call_id.clone(),
                name: tool_name(completed.tool_call.as_ref()),
                phase: "completed",
            }]
        }
        pb::interaction_update::Message::ContextInjectionState(state) => injection_phase(state)
            .map(|phase| {
                vec![LiveEvent::Injection {
                    conversation_id: conversation_id.into(),
                    injection_id: state.injection_id.clone(),
                    phase,
                }]
            })
            .unwrap_or_default(),
        pb::interaction_update::Message::TurnEnded(_) => vec![LiveEvent::TurnEnded {
            conversation_id: conversation_id.into(),
        }],
        _ => Vec::new(),
    }
}

fn user_message_text(message: &pb::UserMessage) -> Option<String> {
    let text = if message.text.is_empty() {
        message.rich_text.as_deref().unwrap_or_default()
    } else {
        message.text.as_str()
    };
    (!text.is_empty()).then(|| text.to_string())
}

fn injection_phase(state: &pb::ContextInjectionStateUpdate) -> Option<&'static str> {
    use pb::context_injection_state::State;
    match state.state.as_ref()?.state.as_ref()? {
        State::Queued(_) => Some("queued"),
        State::QueuedForNextTurn(_) => Some("queued"),
        State::Delivered(_) => Some("delivered"),
        State::Cancelled(_) => Some("cancelled"),
        State::Rejected(_) => Some("rejected"),
    }
}

fn tool_name(call: Option<&pb::ToolCall>) -> String {
    use pb::tool_call::Tool;
    let Some(tool) = call.and_then(|call| call.tool.as_ref()) else {
        return "tool".into();
    };
    let name = match tool {
        Tool::ShellToolCall(_) => "shell",
        Tool::DeleteToolCall(_) => "delete",
        Tool::GlobToolCall(_) => "glob",
        Tool::GrepToolCall(_) => "grep",
        Tool::ReadToolCall(_) => "read",
        Tool::UpdateTodosToolCall(_) => "update_todos",
        Tool::ReadTodosToolCall(_) => "read_todos",
        Tool::EditToolCall(_) => "edit",
        Tool::LsToolCall(_) => "ls",
        Tool::ReadLintsToolCall(_) => "read_lints",
        Tool::McpToolCall(_) => "mcp",
        Tool::SemSearchToolCall(_) => "sem_search",
        Tool::CreatePlanToolCall(_) => "create_plan",
        Tool::WebSearchToolCall(_) => "web_search",
        Tool::TaskToolCall(_) => "task",
        Tool::ListMcpResourcesToolCall(_) => "list_mcp_resources",
        Tool::ReadMcpResourceToolCall(_) => "read_mcp_resource",
        Tool::ApplyAgentDiffToolCall(_) => "apply_agent_diff",
        Tool::AskQuestionToolCall(_) => "ask_question",
        Tool::FetchToolCall(_) => "fetch",
        Tool::SwitchModeToolCall(_) => "switch_mode",
        Tool::GenerateImageToolCall(_) => "generate_image",
        Tool::RecordScreenToolCall(_) => "record_screen",
        Tool::ComputerUseToolCall(_) => "computer_use",
        Tool::WriteShellStdinToolCall(_) => "write_shell_stdin",
        Tool::ReflectToolCall(_) => "reflect",
        Tool::SetupVmEnvironmentToolCall(_) => "setup_vm_environment",
        Tool::TruncatedToolCall(_) => "truncated",
        Tool::WebFetchToolCall(_) => "web_fetch",
        Tool::McpAuthToolCall(_) => "mcp_auth",
        Tool::AwaitToolCall(_) => "await",
        Tool::GetMcpToolsToolCall(_) => "get_mcp_tools",
        Tool::SetActiveBranchToolCall(_) => "set_active_branch",
        Tool::CommunicateUpdateToolCall(_) => "communicate_update",
        Tool::SendFinalSummaryToolCall(_) => "send_final_summary",
        Tool::ReplaceEnvToolCall(_) => "replace_env",
        Tool::SendMessageToolCall(_) => "send_message",
        Tool::SendToUserToolCall(_) => "send_to_user",
        Tool::PiReadToolCall(_) => "pi_read",
        Tool::PiBashToolCall(_) => "pi_bash",
        Tool::PiEditToolCall(_) => "pi_edit",
        Tool::PiWriteToolCall(_) => "pi_write",
        Tool::PiGrepToolCall(_) => "pi_grep",
        Tool::PiFindToolCall(_) => "pi_find",
        Tool::PiLsToolCall(_) => "pi_ls",
        Tool::ConnectScmToolCall(_) => "connect_scm",
        Tool::SearchConversationsToolCall(_) => "search_conversations",
        Tool::CreateGoalToolCall(_) => "create_goal",
        Tool::UpdateGoalToolCall(_) => "update_goal",
        _ => "tool",
    };
    name.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cursor::protocol::{events, proto::agent::v1 as pb};

    #[test]
    fn assistant_and_thinking_deltas_are_normalized() {
        let text = events::server_interaction(pb::interaction_update::Message::TextDelta(
            pb::TextDeltaUpdate {
                text: "hello".into(),
                is_server_notice: false,
            },
        ));
        assert_eq!(
            server_message_events("conversation", &text),
            vec![LiveEvent::AssistantDelta {
                conversation_id: "conversation".into(),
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
            server_message_events("conversation", &thinking),
            vec![LiveEvent::ThinkingDelta {
                conversation_id: "conversation".into(),
                text: "plan".into(),
            }]
        );
    }

    #[test]
    fn user_message_events_expose_text_and_id_only() {
        let message = events::user_message_appended(pb::UserMessage {
            text: "from phone".into(),
            message_id: "mobile-1".into(),
            selected_context: Some(pb::SelectedContext::default()),
            ..Default::default()
        });
        assert_eq!(
            server_message_events("conversation", &message),
            vec![LiveEvent::UserMessage {
                conversation_id: "conversation".into(),
                text: "from phone".into(),
                message_id: "mobile-1".into(),
            }]
        );
    }

    #[test]
    fn tool_events_expose_name_and_phase_without_arguments() {
        let call = pb::ToolCall {
            tool: Some(pb::tool_call::Tool::ShellToolCall(
                pb::ShellToolCall::default(),
            )),
            ..Default::default()
        };
        let started = events::server_interaction(pb::interaction_update::Message::ToolCallStarted(
            pb::ToolCallStartedUpdate {
                call_id: "call-1".into(),
                tool_call: Some(call),
                model_call_id: "model-1".into(),
            },
        ));
        assert_eq!(
            server_message_events("conversation", &started),
            vec![LiveEvent::ToolCall {
                conversation_id: "conversation".into(),
                call_id: "call-1".into(),
                name: "shell".into(),
                phase: "started",
            }]
        );
    }

    #[test]
    fn checkpoint_and_exec_messages_are_not_published() {
        let checkpoint = pb::AgentServerMessage {
            ttft_breakdown: None,
            message: Some(
                pb::agent_server_message::Message::ConversationCheckpointUpdate(
                    pb::ConversationStateStructure::default(),
                ),
            ),
        };
        assert!(server_message_events("conversation", &checkpoint).is_empty());
    }

    #[test]
    fn live_events_serialize_with_camel_case_ids() {
        let event = LiveEvent::AssistantDelta {
            conversation_id: "conversation".into(),
            text: "hello".into(),
        };
        assert_eq!(
            serde_json::to_value(event).unwrap(),
            serde_json::json!({
                "kind": "assistant_delta",
                "conversationId": "conversation",
                "text": "hello",
            })
        );
    }
}
