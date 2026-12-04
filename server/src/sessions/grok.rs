//! Grok Build 会话：`~/.grok/sessions/**/summary.json` 与 `chat_history.jsonl`。

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::agents;
use super::{
    content_text, expand_home, file_updated_ms, home_dir, prompt_candidate, rfc3339_ms, scan_lines,
    short_title, walk_named, MessageView, SessionView,
};

pub fn scan() -> Vec<SessionView> {
    let mut sessions = Vec::new();
    let mut seen = HashSet::new();
    for root in roots() {
        for summary in walk_named(&root.join("sessions"), "summary.json") {
            let Some(session) = parse(&summary) else {
                continue;
            };
            if seen.insert(session.id.clone()) {
                sessions.push(session);
            }
        }
    }
    sessions
}

fn roots() -> Vec<PathBuf> {
    std::env::var("GROK_HOME")
        .ok()
        .map(|value| expand_home(Path::new(value.trim())))
        .or_else(|| home_dir().map(|home| home.join(".grok")))
        .map(|home| vec![home])
        .unwrap_or_default()
}

fn parse(summary_path: &Path) -> Option<SessionView> {
    let raw = std::fs::read_to_string(summary_path).ok()?;
    let value = serde_json::from_str::<Value>(&raw).ok()?;
    let id = value
        .pointer("/info/id")
        .and_then(Value::as_str)
        .or_else(|| summary_path.parent()?.file_name()?.to_str())?
        .to_string();
    let dir = summary_path.parent()?;
    let title = ["generated_title", "session_summary"]
        .iter()
        .find_map(|key| value.get(*key).and_then(Value::as_str))
        .map(short_title)
        .filter(|title| !title.is_empty())
        .or_else(|| first_prompt(&dir.join("chat_history.jsonl")))
        .or_else(|| {
            value
                .get("agent_name")
                .and_then(Value::as_str)
                .map(short_title)
                .filter(|title| !title.is_empty())
        })
        .or_else(|| {
            value
                .pointer("/info/cwd")
                .and_then(Value::as_str)
                .and_then(|cwd| Path::new(cwd).file_name())
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_default();
    let updated = ["last_active_at", "updated_at", "created_at"]
        .iter()
        .find_map(|key| value.get(*key).and_then(Value::as_str).and_then(rfc3339_ms))
        .unwrap_or_else(|| file_updated_ms(summary_path));
    let messages = if title.is_empty() {
        Vec::new()
    } else {
        vec![MessageView {
            role: "user".into(),
            content: title.clone(),
        }]
    };
    Some(super::session(
        agents::meta("grok"),
        &id,
        title,
        updated,
        summary_path,
        messages,
    ))
}

fn first_prompt(path: &Path) -> Option<String> {
    if !path.is_file() {
        return None;
    }
    let mut prompt = String::new();
    scan_lines(path, 2000, 2 * 1024 * 1024, |value| {
        if value.get("type").and_then(Value::as_str) != Some("user") {
            return true;
        }
        let text = content_text(value.get("content"));
        let text = user_query(&text);
        if prompt_candidate(&text) {
            prompt = short_title(&text);
            return false;
        }
        true
    });
    (!prompt.is_empty()).then_some(prompt)
}

fn user_query(text: &str) -> String {
    let Some(start) = text.find("<user_query>") else {
        return text.to_string();
    };
    let rest = &text[start + "<user_query>".len()..];
    let end = rest.find("</user_query>").unwrap_or(rest.len());
    rest[..end].trim().to_string()
}
