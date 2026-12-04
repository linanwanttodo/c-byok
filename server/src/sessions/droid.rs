//! Factory Droid 会话：`~/.factory/sessions/**/*.jsonl`。
//!
//! 首行 `session_start` 带 id/title/cwd，之后是 `message` 事件。

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::agents;
use super::{
    content_text, expand_home, file_updated_ms, home_dir, prompt_candidate, scan_lines,
    short_title, walk_files, MessageView, SessionView,
};

const MAX_LINES: usize = 2000;
const MAX_LINE_BYTES: usize = 2 * 1024 * 1024;

pub fn scan() -> Vec<SessionView> {
    let mut sessions = Vec::new();
    let mut seen = HashSet::new();
    for root in roots() {
        for path in walk_files(&root, ".jsonl") {
            let Some(session) = parse(&path) else {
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
    let home = std::env::var("FACTORY_HOME_OVERRIDE")
        .ok()
        .map(|value| expand_home(Path::new(value.trim())))
        .or_else(home_dir);
    home.map(|home| vec![home.join(".factory").join("sessions")])
        .unwrap_or_default()
}

struct Scan {
    id: Option<String>,
    title: String,
    first_prompt: String,
}

fn parse(path: &Path) -> Option<SessionView> {
    let mut scan = Scan {
        id: None,
        title: String::new(),
        first_prompt: String::new(),
    };
    scan_lines(path, MAX_LINES, MAX_LINE_BYTES, |value| {
        let kind = value
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match kind {
            "session_start" => {
                scan.id = value.get("id").and_then(Value::as_str).map(str::to_string);
                if let Some(title) = value.get("title").and_then(Value::as_str) {
                    scan.title = short_title(title);
                }
            }
            "message" if scan.first_prompt.is_empty() => {
                let role = value
                    .pointer("/message/role")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if role == "user" {
                    let text = content_text(value.pointer("/message/content"));
                    if prompt_candidate(&text) {
                        scan.first_prompt = short_title(&text);
                    }
                }
            }
            _ => {}
        }
        true
    });
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let id = scan.id.filter(|id| !id.is_empty()).unwrap_or(stem);
    let title = [scan.title, scan.first_prompt.clone()]
        .into_iter()
        .find(|title| !title.is_empty())
        .unwrap_or_default();
    let messages = if scan.first_prompt.is_empty() {
        Vec::new()
    } else {
        vec![MessageView {
            role: "user".into(),
            content: scan.first_prompt,
        }]
    };
    Some(super::session(
        agents::meta("droid"),
        &id,
        title,
        file_updated_ms(path),
        path,
        messages,
    ))
}
