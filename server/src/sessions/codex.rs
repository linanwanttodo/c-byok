//! Codex 会话：`~/.codex/sessions/**/*.jsonl` 与 `archived_sessions`。
//!
//! rollout 文件首行是 `session_meta`，之后是事件行。标题取第一条真正的用户
//! 消息（跳过 AGENTS.md 与指令块），最近活跃时间取文件修改时间。

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::agents;
use super::SessionView;
use super::{
    content_text, file_updated_ms, message, prompt_candidate, scan_lines, short_title, walk_files,
};

const MAX_LINES: usize = 4000;
const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;

pub fn scan() -> Vec<SessionView> {
    let mut sessions = Vec::new();
    let mut seen = HashSet::new();
    for root in roots() {
        for dir in ["sessions", "archived_sessions"] {
            for path in walk_files(&root.join(dir), ".jsonl") {
                let Some(session) = parse(&path) else {
                    continue;
                };
                if seen.insert(session.id.clone()) {
                    sessions.push(session);
                }
            }
        }
    }
    sessions
}

fn roots() -> Vec<PathBuf> {
    if let Ok(dir) = std::env::var("CODEX_HOME") {
        let dir = dir.trim();
        if !dir.is_empty() {
            return vec![PathBuf::from(dir)];
        }
    }
    dirs::home_dir()
        .map(|home| vec![home.join(".codex")])
        .unwrap_or_default()
}

struct Scan {
    session_id: Option<String>,
    first_prompt: String,
}

fn parse(path: &Path) -> Option<SessionView> {
    let mut scan = Scan {
        session_id: None,
        first_prompt: String::new(),
    };
    scan_lines(path, MAX_LINES, MAX_LINE_BYTES, |value| {
        scan_line(&mut scan, value);
        true
    });
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let id = scan.session_id.filter(|id| !id.is_empty()).unwrap_or(stem);
    let title = scan.first_prompt.clone();
    let messages = message("user", &scan.first_prompt);
    Some(super::session(
        agents::meta("codex"),
        &id,
        title,
        file_updated_ms(path),
        path,
        messages,
    ))
}

fn scan_line(scan: &mut Scan, value: &Value) {
    let kind = value
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let payload = value.get("payload").unwrap_or(&Value::Null);
    if kind == "session_meta" && scan.session_id.is_none() {
        scan.session_id = ["id", "session_id"]
            .iter()
            .find_map(|key| payload.get(*key).and_then(Value::as_str))
            .map(str::to_string);
        return;
    }
    if !scan.first_prompt.is_empty() {
        return;
    }
    let payload_kind = payload
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let text = match payload_kind {
        "message" if payload.get("role").and_then(Value::as_str) == Some("user") => {
            content_text(payload.get("content"))
        }
        "user_message" => payload
            .get("message")
            .or_else(|| payload.get("text"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        _ => String::new(),
    };
    if prompt_candidate(&text) {
        scan.first_prompt = short_title(&text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_instruction_messages() {
        let mut scan = Scan {
            session_id: None,
            first_prompt: String::new(),
        };
        scan_line(
            &mut scan,
            &serde_json::json!({
                "type": "session_meta",
                "payload": { "id": "thread-1" }
            }),
        );
        scan_line(
            &mut scan,
            &serde_json::json!({
                "type": "response_item",
                "payload": {
                    "type": "message",
                    "role": "user",
                    "content": [{ "type": "input_text", "text": "# AGENTS.md instructions\n..." }]
                }
            }),
        );
        scan_line(
            &mut scan,
            &serde_json::json!({
                "type": "response_item",
                "payload": {
                    "type": "message",
                    "role": "user",
                    "content": [{ "type": "input_text", "text": "repair the tests" }]
                }
            }),
        );
        assert_eq!(scan.session_id.as_deref(), Some("thread-1"));
        assert_eq!(scan.first_prompt, "repair the tests");
    }
}
