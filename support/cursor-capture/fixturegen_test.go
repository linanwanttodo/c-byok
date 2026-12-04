package main

import (
	"encoding/binary"
	"encoding/hex"
	"os"
	"testing"

	agentv1 "github.com/leookun/cursor-byok/cursor-proto/gen/agent/v1"
	aiserverv1 "github.com/leookun/cursor-byok/cursor-proto/gen/aiserver/v1"
	"google.golang.org/protobuf/proto"
)

func TestGenerateSanitizedFixtures(t *testing.T) {
	if os.Getenv("WRITE_FIXTURES") == "" {
		t.Skip("set WRITE_FIXTURES=1 to regenerate testdata")
	}
	if err := os.MkdirAll("testdata", 0o755); err != nil {
		t.Fatal(err)
	}

	injection := &agentv1.AgentClientMessage{
		Message: &agentv1.AgentClientMessage_RunRequest{
			RunRequest: &agentv1.AgentRunRequest{
				ConversationId: proto.String("sanitized-conversation"),
				Action: &agentv1.ConversationAction{
					Action: &agentv1.ConversationAction_UserMessageAction{
						UserMessageAction: &agentv1.UserMessageAction{
							UserMessage: &agentv1.UserMessage{
								Text:      "sanitized user message",
								MessageId: "sanitized-message-1",
							},
						},
					},
				},
			},
		},
	}
	agentPayload, err := proto.Marshal(injection)
	if err != nil {
		t.Fatal(err)
	}
	appendRequest, err := proto.Marshal(&aiserverv1.BidiAppendRequest{
		RequestId:   &aiserverv1.BidiRequestId{RequestId: "sanitized-request"},
		AppendSeqno: 1,
		DataBinary:  agentPayload,
	})
	if err != nil {
		t.Fatal(err)
	}
	writeFixture(t, "testdata/sanitized_bidi_append.hex", appendRequest)

	serverMessages := []*agentv1.AgentServerMessage{
		interaction(&agentv1.InteractionUpdate{Message: &agentv1.InteractionUpdate_TextDelta{
			TextDelta: &agentv1.TextDeltaUpdate{Text: "sanitized text delta"},
		}}),
		interaction(&agentv1.InteractionUpdate{Message: &agentv1.InteractionUpdate_ThinkingDelta{
			ThinkingDelta: &agentv1.ThinkingDeltaUpdate{Text: "sanitized thinking delta"},
		}}),
		interaction(&agentv1.InteractionUpdate{Message: &agentv1.InteractionUpdate_ToolCallStarted{
			ToolCallStarted: &agentv1.ToolCallStartedUpdate{
				CallId: "sanitized-call-1",
				ToolCall: &agentv1.ToolCall{
					Tool: &agentv1.ToolCall_ShellToolCall{ShellToolCall: &agentv1.ShellToolCall{}},
				},
			},
		}}),
		interaction(&agentv1.InteractionUpdate{Message: &agentv1.InteractionUpdate_UserMessageAppended{
			UserMessageAppended: &agentv1.UserMessageAppendedUpdate{
				UserMessage: &agentv1.UserMessage{
					Text:      "sanitized user message",
					MessageId: "sanitized-message-1",
				},
			},
		}}),
		interaction(&agentv1.InteractionUpdate{Message: &agentv1.InteractionUpdate_TurnEnded{
			TurnEnded: &agentv1.TurnEndedUpdate{},
		}}),
	}

	var stream []byte
	for _, message := range serverMessages {
		payload, err := proto.Marshal(message)
		if err != nil {
			t.Fatal(err)
		}
		frame := make([]byte, 5+len(payload))
		binary.BigEndian.PutUint32(frame[1:5], uint32(len(payload)))
		copy(frame[5:], payload)
		stream = append(stream, frame...)
	}
	writeFixture(t, "testdata/sanitized_run_sse.hex", stream)
}

func interaction(update *agentv1.InteractionUpdate) *agentv1.AgentServerMessage {
	return &agentv1.AgentServerMessage{
		Message: &agentv1.AgentServerMessage_InteractionUpdate{
			InteractionUpdate: update,
		},
	}
}

func writeFixture(t *testing.T, path string, payload []byte) {
	t.Helper()
	if err := os.WriteFile(path, []byte(hex.EncodeToString(payload)+"\n"), 0o644); err != nil {
		t.Fatal(err)
	}
}
