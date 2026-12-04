// Package contract verifies that generated Cursor protobuf bindings still
// expose the messages, fields, numbers, and oneofs this repository relies on.
package contract

import (
	"fmt"
	"sort"

	_ "github.com/leookun/cursor-byok/cursor-proto/gen/agent/v1"
	_ "github.com/leookun/cursor-byok/cursor-proto/gen/aiserver/v1"
	"google.golang.org/protobuf/reflect/protoreflect"
	"google.golang.org/protobuf/reflect/protoregistry"
)

// Requirement names a protobuf field the server, capture tool, or tests read.
type Requirement struct {
	Message string
	Field   string
	Number  int32
	Oneof   string
}

// Requirements is the wire contract between Cursor and this repository.
func Requirements() []Requirement {
	return []Requirement{
		{Message: "agent.v1.AgentClientMessage", Field: "run_request", Number: 1, Oneof: "message"},
		{Message: "agent.v1.AgentClientMessage", Field: "exec_client_message", Number: 2, Oneof: "message"},
		{Message: "agent.v1.AgentClientMessage", Field: "exec_client_control_message", Number: 5, Oneof: "message"},
		{Message: "agent.v1.AgentClientMessage", Field: "kv_client_message", Number: 3, Oneof: "message"},
		{Message: "agent.v1.AgentClientMessage", Field: "conversation_action", Number: 4, Oneof: "message"},
		{Message: "agent.v1.AgentClientMessage", Field: "interaction_response", Number: 6, Oneof: "message"},
		{Message: "agent.v1.AgentClientMessage", Field: "client_heartbeat", Number: 7, Oneof: "message"},

		{Message: "agent.v1.AgentRunRequest", Field: "conversation_state", Number: 1},
		{Message: "agent.v1.AgentRunRequest", Field: "action", Number: 2},
		{Message: "agent.v1.AgentRunRequest", Field: "model_details", Number: 3},
		{Message: "agent.v1.AgentRunRequest", Field: "mcp_tools", Number: 4},
		{Message: "agent.v1.AgentRunRequest", Field: "conversation_id", Number: 5},
		{Message: "agent.v1.AgentRunRequest", Field: "mcp_file_system_options", Number: 6},
		{Message: "agent.v1.AgentRunRequest", Field: "skill_options", Number: 7},
		{Message: "agent.v1.AgentRunRequest", Field: "requested_model", Number: 9},
		{Message: "agent.v1.AgentRunRequest", Field: "subagent_type_name", Number: 11},
		{Message: "agent.v1.AgentRunRequest", Field: "selected_subagent_models", Number: 14},
		{Message: "agent.v1.AgentRunRequest", Field: "conversation_group_id", Number: 16},
		{Message: "agent.v1.AgentRunRequest", Field: "pre_fetched_blobs", Number: 17},
		{Message: "agent.v1.AgentRunRequest", Field: "subagent_model_overrides", Number: 20},
		{Message: "agent.v1.AgentRunRequest", Field: "run_id", Number: 25},
		{Message: "agent.v1.AgentRunRequest", Field: "agent_session_id", Number: 26},

		{Message: "agent.v1.ConversationAction", Field: "user_message_action", Number: 1, Oneof: "action"},
		{Message: "agent.v1.ConversationAction", Field: "resume_action", Number: 2, Oneof: "action"},
		{Message: "agent.v1.ConversationAction", Field: "cancel_action", Number: 3, Oneof: "action"},
		{Message: "agent.v1.ConversationAction", Field: "summarize_action", Number: 4, Oneof: "action"},
		{Message: "agent.v1.ConversationAction", Field: "execute_plan_action", Number: 7, Oneof: "action"},
		{Message: "agent.v1.ConversationAction", Field: "cancel_subagent_action", Number: 10, Oneof: "action"},
		{Message: "agent.v1.ConversationAction", Field: "background_task_completion_action", Number: 12, Oneof: "action"},
		{Message: "agent.v1.ConversationAction", Field: "goal_continuation_action", Number: 18, Oneof: "action"},
		{Message: "agent.v1.ConversationAction", Field: "inject_context_action", Number: 19, Oneof: "action"},

		{Message: "agent.v1.UserMessageAction", Field: "user_message", Number: 1},
		{Message: "agent.v1.UserMessageAction", Field: "request_context", Number: 2},
		{Message: "agent.v1.UserMessageAction", Field: "conversation_history", Number: 7},

		{Message: "agent.v1.UserMessage", Field: "text", Number: 1},
		{Message: "agent.v1.UserMessage", Field: "message_id", Number: 2},
		{Message: "agent.v1.UserMessage", Field: "mode", Number: 4},
		{Message: "agent.v1.UserMessage", Field: "rich_text", Number: 8},

		{Message: "agent.v1.ConversationStateStructure", Field: "root_prompt_messages_json", Number: 1},
		{Message: "agent.v1.ConversationStateStructure", Field: "todos", Number: 3},
		{Message: "agent.v1.ConversationStateStructure", Field: "pending_tool_calls", Number: 4},
		{Message: "agent.v1.ConversationStateStructure", Field: "plan", Number: 7},
		{Message: "agent.v1.ConversationStateStructure", Field: "turns", Number: 8},
		{Message: "agent.v1.ConversationStateStructure", Field: "mode", Number: 10},
		{Message: "agent.v1.ConversationStateStructure", Field: "goal_state", Number: 32},

		{Message: "agent.v1.AgentServerMessage", Field: "interaction_update", Number: 1, Oneof: "message"},
		{Message: "agent.v1.AgentServerMessage", Field: "exec_server_message", Number: 2, Oneof: "message"},
		{Message: "agent.v1.AgentServerMessage", Field: "conversation_checkpoint_update", Number: 3, Oneof: "message"},
		{Message: "agent.v1.AgentServerMessage", Field: "kv_server_message", Number: 4, Oneof: "message"},
		{Message: "agent.v1.AgentServerMessage", Field: "exec_server_control_message", Number: 5, Oneof: "message"},
		{Message: "agent.v1.AgentServerMessage", Field: "interaction_query", Number: 7, Oneof: "message"},

		{Message: "agent.v1.InteractionUpdate", Field: "text_delta", Number: 1, Oneof: "message"},
		{Message: "agent.v1.InteractionUpdate", Field: "tool_call_started", Number: 2, Oneof: "message"},
		{Message: "agent.v1.InteractionUpdate", Field: "tool_call_completed", Number: 3, Oneof: "message"},
		{Message: "agent.v1.InteractionUpdate", Field: "thinking_delta", Number: 4, Oneof: "message"},
		{Message: "agent.v1.InteractionUpdate", Field: "thinking_completed", Number: 5, Oneof: "message"},
		{Message: "agent.v1.InteractionUpdate", Field: "user_message_appended", Number: 6, Oneof: "message"},
		{Message: "agent.v1.InteractionUpdate", Field: "partial_tool_call", Number: 7, Oneof: "message"},
		{Message: "agent.v1.InteractionUpdate", Field: "token_delta", Number: 8, Oneof: "message"},
		{Message: "agent.v1.InteractionUpdate", Field: "summary", Number: 9, Oneof: "message"},
		{Message: "agent.v1.InteractionUpdate", Field: "summary_started", Number: 10, Oneof: "message"},
		{Message: "agent.v1.InteractionUpdate", Field: "summary_completed", Number: 11, Oneof: "message"},
		{Message: "agent.v1.InteractionUpdate", Field: "heartbeat", Number: 13, Oneof: "message"},
		{Message: "agent.v1.InteractionUpdate", Field: "turn_ended", Number: 14, Oneof: "message"},
		{Message: "agent.v1.InteractionUpdate", Field: "tool_call_delta", Number: 15, Oneof: "message"},
		{Message: "agent.v1.InteractionUpdate", Field: "context_injection_state", Number: 23, Oneof: "message"},

		{Message: "agent.v1.TextDeltaUpdate", Field: "text", Number: 1},
		{Message: "agent.v1.TextDeltaUpdate", Field: "is_server_notice", Number: 2},
		{Message: "agent.v1.ThinkingDeltaUpdate", Field: "text", Number: 1},
		{Message: "agent.v1.ThinkingDeltaUpdate", Field: "thinking_style", Number: 2},
		{Message: "agent.v1.ThinkingCompletedUpdate", Field: "thinking_duration_ms", Number: 1},
		{Message: "agent.v1.ToolCallStartedUpdate", Field: "call_id", Number: 1},
		{Message: "agent.v1.ToolCallStartedUpdate", Field: "tool_call", Number: 2},
		{Message: "agent.v1.ToolCallStartedUpdate", Field: "model_call_id", Number: 3},
		{Message: "agent.v1.ToolCallCompletedUpdate", Field: "call_id", Number: 1},
		{Message: "agent.v1.ToolCallCompletedUpdate", Field: "tool_call", Number: 2},
		{Message: "agent.v1.ToolCallCompletedUpdate", Field: "model_call_id", Number: 3},
		{Message: "agent.v1.UserMessageAppendedUpdate", Field: "user_message", Number: 1},
		{Message: "agent.v1.TurnEndedUpdate", Field: "input_tokens", Number: 1},
		{Message: "agent.v1.TurnEndedUpdate", Field: "output_tokens", Number: 2},
		{Message: "agent.v1.TurnEndedUpdate", Field: "cache_read_tokens", Number: 3},
		{Message: "agent.v1.TurnEndedUpdate", Field: "cache_write_tokens", Number: 4},
		{Message: "agent.v1.TurnEndedUpdate", Field: "reasoning_tokens", Number: 5},
		{Message: "agent.v1.ContextInjectionStateUpdate", Field: "injection_id", Number: 1},
		{Message: "agent.v1.ContextInjectionStateUpdate", Field: "state", Number: 2},

		{Message: "agent.v1.ToolCall", Field: "shell_tool_call", Number: 1, Oneof: "tool"},
		{Message: "agent.v1.ToolCall", Field: "read_tool_call", Number: 8, Oneof: "tool"},
		{Message: "agent.v1.ToolCall", Field: "edit_tool_call", Number: 12, Oneof: "tool"},
		{Message: "agent.v1.ToolCall", Field: "task_tool_call", Number: 19, Oneof: "tool"},
		{Message: "agent.v1.ToolCall", Field: "pi_read_tool_call", Number: 61, Oneof: "tool"},
		{Message: "agent.v1.ToolCall", Field: "pi_edit_tool_call", Number: 63, Oneof: "tool"},

		{Message: "aiserver.v1.BidiAppendRequest", Field: "data", Number: 1},
		{Message: "aiserver.v1.BidiAppendRequest", Field: "request_id", Number: 2},
		{Message: "aiserver.v1.BidiAppendRequest", Field: "append_seqno", Number: 3},
		{Message: "aiserver.v1.BidiAppendRequest", Field: "data_binary", Number: 4},
		{Message: "aiserver.v1.BidiRequestId", Field: "request_id", Number: 1},
	}
}

// DescriptorResolver resolves a protobuf descriptor by full name.
type DescriptorResolver func(protoreflect.FullName) (protoreflect.Descriptor, error)

// Check validates the generated bindings against the global registry.
func Check() []string {
	return check(Requirements(), protoregistry.GlobalFiles.FindDescriptorByName)
}

func check(requirements []Requirement, resolve DescriptorResolver) []string {
	var gaps []string
	for _, requirement := range requirements {
		descriptor, err := resolve(protoreflect.FullName(requirement.Message))
		if err != nil {
			gaps = append(gaps, fmt.Sprintf("%s: message missing", requirement.Message))
			continue
		}
		message, ok := descriptor.(protoreflect.MessageDescriptor)
		if !ok {
			gaps = append(gaps, fmt.Sprintf("%s: not a message", requirement.Message))
			continue
		}
		field := message.Fields().ByName(protoreflect.Name(requirement.Field))
		if field == nil {
			if moved := message.Fields().ByNumber(protoreflect.FieldNumber(requirement.Number)); moved != nil {
				gaps = append(gaps, fmt.Sprintf(
					"%s.%s: field renamed to %q at number %d",
					requirement.Message, requirement.Field, moved.Name(), requirement.Number,
				))
			} else {
				gaps = append(gaps, fmt.Sprintf(
					"%s.%s: field missing (expected number %d)",
					requirement.Message, requirement.Field, requirement.Number,
				))
			}
			continue
		}
		if int32(field.Number()) != requirement.Number {
			gaps = append(gaps, fmt.Sprintf(
				"%s.%s: field number is %d, expected %d",
				requirement.Message, requirement.Field, field.Number(), requirement.Number,
			))
		}
		if requirement.Oneof != "" {
			oneof := field.ContainingOneof()
			if oneof == nil || string(oneof.Name()) != requirement.Oneof {
				actual := "none"
				if oneof != nil {
					actual = string(oneof.Name())
				}
				gaps = append(gaps, fmt.Sprintf(
					"%s.%s: oneof is %q, expected %q",
					requirement.Message, requirement.Field, actual, requirement.Oneof,
				))
			}
		}
	}
	sort.Strings(gaps)
	return gaps
}
