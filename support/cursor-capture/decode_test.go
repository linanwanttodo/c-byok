package main

import (
	"encoding/hex"
	"os"
	"strings"
	"testing"
)

func TestDecodeSanitizedInjectionAppend(t *testing.T) {
	raw, err := hex.DecodeString(readFixture(t, "sanitized_bidi_append.hex"))
	if err != nil {
		t.Fatal(err)
	}
	decoded, kind, requestID, conversationID, err := decodeUnaryRequest(bidiAppendPath, raw)
	if err != nil {
		t.Fatal(err)
	}
	if kind != "run_request" {
		t.Fatalf("kind = %q, want run_request", kind)
	}
	if requestID != "sanitized-request" {
		t.Fatalf("request id = %q", requestID)
	}
	if conversationID != "sanitized-conversation" {
		t.Fatalf("conversation id = %q", conversationID)
	}
	for _, want := range []string{
		`"user_message_action"`,
		`"text": "sanitized user message"`,
		`"message_id": "sanitized-message-1"`,
	} {
		if !strings.Contains(decoded, want) {
			t.Fatalf("decoded injection is missing %s:\n%s", want, decoded)
		}
	}
	assertSanitized(t, decoded)
}

func TestDecodeSanitizedRunStream(t *testing.T) {
	frames, err := decodeStoredConnectFrames(
		readFixture(t, "sanitized_run_sse.hex"),
		"agent.v1.AgentServerMessage",
		"",
	)
	if err != nil {
		t.Fatal(err)
	}
	if len(frames) != 5 {
		t.Fatalf("decoded %d frames, want 5", len(frames))
	}
	joined := make([]string, 0, len(frames))
	for _, frame := range frames {
		if frame.Error != "" {
			t.Fatalf("frame %d failed to decode: %s", frame.Index, frame.Error)
		}
		if frame.Kind != "interaction_update" {
			t.Fatalf("frame %d kind = %q, want interaction_update", frame.Index, frame.Kind)
		}
		joined = append(joined, frame.JSON)
	}
	stream := strings.Join(joined, "\n")
	for _, want := range []string{
		`"text_delta"`,
		`"thinking_delta"`,
		`"tool_call_started"`,
		`"user_message_appended"`,
		`"turn_ended"`,
		`"sanitized user message"`,
		`"sanitized-message-1"`,
	} {
		if !strings.Contains(stream, want) {
			t.Fatalf("decoded stream is missing %s:\n%s", want, stream)
		}
	}
	assertSanitized(t, stream)
}

func readFixture(t *testing.T, name string) string {
	t.Helper()
	payload, err := os.ReadFile("testdata/" + name)
	if err != nil {
		t.Fatal(err)
	}
	return strings.TrimSpace(string(payload))
}

func assertSanitized(t *testing.T, decoded string) {
	t.Helper()
	for _, forbidden := range []string{"/home/", "/Users/", "sk-", "api2.cursor.sh"} {
		if strings.Contains(decoded, forbidden) {
			t.Fatalf("fixture contains unsanitized value %q", forbidden)
		}
	}
}
