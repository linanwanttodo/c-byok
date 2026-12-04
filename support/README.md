# Cursor reverse-engineering tooling

Offline tooling that keeps the Cursor agent protocol extractable, decodable, and
tested. Nothing here needs a running Cursor process or network access.

## Layout

```
support/
  cursor-protocol-extractor/
    extractor/                 JS bundle -> proto extraction
    gen/agent/v1/              generated Go bindings used by cursor-capture
    gen/aiserver/v1/           generated Go bindings used by cursor-capture
    contract/                  wire contract checker and failure-path tests (191 lines)
    cmd/protocheck/            checker CLI (46 lines)
    scripts/extract.sh         safe extraction into protocols/cursor
    scripts/generate.sh        protoc -> gen/
    scripts/provenance.sh      optional version header writer
  cursor-capture/
    decode.go                  Connect/protobuf wire decode (380 lines)
    decode_stored.go           stored capture hydration (397 lines)
    decode_test.go             sanitized fixture decode tests (95 lines)
    fixturegen_test.go         env-guarded fixture generator (108 lines)
    testdata/                  sanitized offline wire fixtures
protocols/cursor/              extracted .proto source of truth
server/tests/protocol_contract.rs  Rust wire contract tests (329 lines)
```

## Pipeline

```
Cursor JS bundles
  -> scripts/extract.sh     -> protocols/cursor/*.proto
       -> scripts/generate.sh -> support/cursor-protocol-extractor/gen/**/*.pb.go
       -> server/build.rs (prost) -> Rust pb types in cursor-server
```

`protocols/cursor` is the single source of truth. The server compiles it
directly. `gen/` is a separate generated artifact consumed by cursor-capture.

## Extract

```
cd support/cursor-protocol-extractor
CURSOR_VERSION=<cursor-version> ./scripts/extract.sh
```

The default input is `/Applications/Cursor.app`. Pass a Cursor install directory
or an explicit JS bundle as the first argument, and an output directory as the
second argument on non-macOS systems. When `CURSOR_VERSION` is set, extraction
also writes `provenance.json`.

## Generate Go bindings

Requires `protoc` and `protoc-gen-go` on PATH.

```
cd support/cursor-protocol-extractor
./scripts/generate.sh
```

## Drift check

The checker verifies that generated bindings still contain the messages, field
names, field numbers, and oneof members the server and capture tool rely on. It
exits non-zero and prints every gap.

```
cd support/cursor-protocol-extractor
go test ./...                                      # contract tests
go run ./cmd/protocheck                            # report drift
go run ./cmd/protocheck -provenance provenance.json -require-version
```

Covered contract points:

| Area | Messages and fields |
| --- | --- |
| Envelope | `AgentClientMessage.run_request=1`, `conversation_action=4`; `AgentServerMessage.interaction_update=1`, `conversation_checkpoint_update=3` |
| User injection | `AgentRunRequest.action=2`, `conversation_id=5`, `run_id=25`; `ConversationAction.user_message_action=1`; `UserMessageAction.user_message=1`; `UserMessage.text=1`, `message_id=2`, `rich_text=8` |
| Streaming | `InteractionUpdate.text_delta=1`, `tool_call_started=2`, `tool_call_completed=3`, `thinking_delta=4`, `user_message_appended=6`, `turn_ended=14`, `context_injection_state=23` |
| Payloads | `TextDeltaUpdate`, `ThinkingDeltaUpdate`, `ToolCallStartedUpdate`, `ToolCallCompletedUpdate`, `UserMessageAppendedUpdate`, `TurnEndedUpdate` |
| Tools | `ToolCall.shell_tool_call=1`, `read_tool_call=8`, `edit_tool_call=12`, `task_tool_call=19` in oneof `tool` |
| Transport | `aiserver.v1.BidiAppendRequest.data=1`, `request_id=2`, `append_seqno=3`, `data_binary=4` |

`RunStatus` is server lifecycle state (`server/src/store/runs.rs`,
`LiveEvent::RunStatus`), not a wire field. The wire signal for a finished turn
is `InteractionUpdate.turn_ended=14`.

### Optional provenance header

```
CURSOR_VERSION=0.48.0 ./scripts/provenance.sh
```

The header is optional. The checker validates it only when `-provenance` is
passed; `-require-version` turns a missing header into an error. Tests do not
depend on timestamps.

## Capture

```
cd support/cursor-capture
go run . -addr 127.0.0.1:9090
```

The capture tool proxies Cursor to the fixed upstream and stores exchanges in
SQLite. `decode.go` decodes Connect frames and protobuf payloads, including:

- `BidiAppend` request -> `AgentClientMessage` -> `AgentRunRequest` ->
  `ConversationAction` -> `UserMessageAction` (hex and binary encodings).
- `RunSSE` and HTTP/2 `AgentService/Run` response frames ->
  `AgentServerMessage` -> `InteractionUpdate` (text, thinking, tool calls,
  `user_message_appended`, `turn_ended`, `context_injection_state`).

Sanitized offline fixtures and tests:

```
go test ./...
```

`testdata/sanitized_bidi_append.hex` is a `BidiAppendRequest` carrying a
`UserMessageAction`. `testdata/sanitized_run_sse.hex` is a Connect stream of
`AgentServerMessage` interaction updates. Both contain only placeholder values.
Regenerate them after an intentional protocol change:

```
WRITE_FIXTURES=1 go test -run TestGenerateSanitizedFixtures
```

The generator is skipped in normal test runs and only writes synthetic values.

## Rust contract tests

```
cargo test -p cursor-server --test protocol_contract
```

Offline tests cover:

1. Phone injection: `UserMessageAction` inside `AgentClientMessage` survives
   binary and hex `BidiAppend` decode, Connect framing, text, message id, and
   conversation id.
2. Server events: text delta, thinking delta, tool call started/completed,
   `user_message_appended`, `turn_ended`, and context injection states are
   recognized by `cursor::live::server_message_events`.
3. Forward compatibility: unknown fields and unknown oneof arms decode without
   panic; known fields in the same message still parse.

## Phone injection protocol points

```
phone control API
  -> ConversationRegistry::send_user_message
  -> TransportCommand::InjectUserMessage { text, message_id }
  -> RuntimeAction::UserMessage(pb::UserMessageAction)
  -> local model turn (the action is not forwarded upstream)
```

Wire shape and field numbers:

```
AgentClientMessage.run_request (1)
  AgentRunRequest.action (2)
    ConversationAction.user_message_action (1)
      UserMessageAction.user_message (1)
        UserMessage.text (1)
        UserMessage.message_id (2)
```

The server rejects injection when the conversation is not active or the run is
not in `RunPhase::Running`. The registry generates `mobile:<uuid>` message ids.
The phone observes the effect through `AgentServerMessage.interaction_update`
events: `user_message_appended=6`, `text_delta=1`, `thinking_delta=4`,
`tool_call_started=2`, `tool_call_completed=3`, `turn_ended=14`.

## Cursor upgrade order

1. Re-extract with the new Cursor version:
   `CURSOR_VERSION=<version> ./scripts/extract.sh`.
2. Review `git diff protocols/cursor`.
3. Regenerate Go bindings: `./scripts/generate.sh`.
4. Run `go test ./...` in `support/cursor-protocol-extractor`.
5. Run `go run ./cmd/protocheck`.
6. Run `cargo test -p cursor-server --test protocol_contract`.
7. Run `go test ./...` in `support/cursor-capture`.
8. If event shapes changed, update the sanitized fixtures with
   `WRITE_FIXTURES=1 go test -run TestGenerateSanitizedFixtures` and rerun the
   capture tests.

## Known gaps and risks

- The drift checker validates `gen/` (Go). The server compiles
  `protocols/cursor` directly, so a field missing from Rust is caught by use
  sites and `server/build.rs` assertions, not by the same checker. There is no
  automatic Go-vs-Rust descriptor comparison.
- `server/build.rs` asserts only the aiserver Bidi/ErrorDetails subset; agent
  drift depends on the contract tests and Rust compilation.
- The extractor is heuristic. Strict mode rejects unresolved or placeholder
  output, but it cannot prove field numbers are semantically correct.
- cursor-capture decodes with generic protojson. It exposes user messages and
  injection actions but has no dedicated event summarizer (TODO).
- cursor-capture cannot observe phone injection: that path is local to
  cursor-server and never reaches the proxied Cursor upstream traffic.
- Unknown oneof variants appear as empty or unknown JSON, not as errors. This
  is intentional forward compatibility, but it can hide a new event kind.
- Fixtures are synthetic. They validate decoder behavior, not current Cursor
  traffic.
