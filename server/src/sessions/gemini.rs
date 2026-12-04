//! Gemini CLI 会话：`~/.gemini/tmp/<project>/chats/*.jsonl`。

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::agents;
use super::{
    content_text, file_updated_ms, home_dir, prompt_candidate, rfc3339_ms, scan_lines, short_title,
    walk_files, MessageView, SessionView,
};

pub fn scan() -> Vec<SessionView> {
    let mut sessions = Vec::new();
    let mut seen = HashSet::new();
    for path in roots()
        .into_iter()
        .flat_map(|root| walk_files(&root, ".jsonl"))
    {
        if !path.components().any(|part| part.as_os_str() == "chats") {
            continue;
        }
        let Some(session) = parse(&path) else {
            continue;
        };
        if seen.insert(session.id.clone()) {
            sessions.push(session);
        }
    }
    sessions
}

fn roots() -> Vec<PathBuf> {
    home_dir()
        .map(|home| vec![home.join(".gemini").join("tmp")])
        .unwrap_or_default()
}

struct Scan {
    id: Option<String>,
    updated: Option<i64>,
    first_prompt: String,
}

fn parse(path: &Path) -> Option<SessionView> {
    let mut scan = Scan {
        id: None,
        updated: None,
        first_prompt: String::new(),
    };
    scan_lines(path, 2000, 2 * 1024 * 1024, |value| {
        if scan.id.is_none() {
            scan.id = value
                .get("sessionId")
                .and_then(Value::as_str)
                .map(str::to_string);
            scan.updated = value
                .get("lastUpdated")
                .and_then(Value::as_str)
                .and_then(rfc3339_ms);
            if scan.id.is_some() {
                return true;
            }
        }
        if scan.first_prompt.is_empty() && value.get("type").and_then(Value::as_str) == Some("user")
        {
            let text = content_text(value.get("content"));
            let text = strip_context(&text);
            if prompt_candidate(&text) {
                scan.first_prompt = short_title(&text);
            }
        }
        true
    });
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let id = scan.id.filter(|id| !id.is_empty()).unwrap_or(stem);
    let title = scan.first_prompt.clone();
    let messages = if scan.first_prompt.is_empty() {
        Vec::new()
    } else {
        vec![MessageView {
            role: "user".into(),
            content: scan.first_prompt,
        }]
    };
    Some(super::session(
        agents::meta("gemini"),
        &id,
        title,
        scan.updated.unwrap_or_else(|| file_updated_ms(path)),
        path,
        messages,
    ))
}

fn strip_context(text: &str) -> String {
    if let Some(end) = text.find("</session_context>") {
        return text[end + "</session_context>".len()..].trim().to_string();
    }
    text.to_string()
}
