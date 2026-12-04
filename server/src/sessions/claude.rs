//! Claude 格式 JSONL 家族：Claude Code、Qoder、WorkBuddy、CodeBuddy、
//! Claude Desktop 的 Code/Cowork 会话。
//!
//! 这些 Agent 把一行写成一个事件：标题在 ai-title / custom-title / summary
//! 行，第一条用户消息通常是提示词。只读取文件开头用于标题与摘要。

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::agents::{self, AgentMeta};
use super::{
    content_text, expand_home, file_updated_ms, home_dir, prompt_candidate, scan_lines,
    short_title, walk_files, MessageView, SessionView,
};

const MAX_LINES: usize = 4000;
const MAX_LINE_BYTES: usize = 2 * 1024 * 1024;

pub fn scan() -> Vec<SessionView> {
    let mut sessions = Vec::new();
    let mut seen = HashSet::new();
    let mut specs: Vec<(AgentMeta, Vec<PathBuf>)> = Vec::new();
    let claude =
        env_dir("CLAUDE_CONFIG_DIR").or_else(|| home_dir().map(|home| home.join(".claude")));
    if let Some(root) = claude {
        specs.push((agents::meta("claude"), vec![root.join("projects")]));
    }
    let qoder = env_dir("QODER_CONFIG_DIR").or_else(|| home_dir().map(|home| home.join(".qoder")));
    if let Some(root) = qoder {
        specs.push((agents::meta("qoder"), vec![root.join("projects")]));
    }
    let qoder_cn =
        env_dir("QODERCN_CONFIG_DIR").or_else(|| home_dir().map(|home| home.join(".qoder-cn")));
    if let Some(root) = qoder_cn {
        specs.push((agents::meta("qoder-cn"), vec![root.join("projects")]));
    }
    if let Some(home) = home_dir() {
        specs.push((
            agents::meta("workbuddy"),
            vec![home.join(".workbuddy").join("projects")],
        ));
        specs.push((
            agents::meta("workbuddy-ai"),
            vec![home.join(".workbuddy-ai").join("projects")],
        ));
    }
    let codebuddy =
        env_dir("CODEBUDDY_CONFIG_DIR").or_else(|| home_dir().map(|home| home.join(".codebuddy")));
    if let Some(root) = codebuddy {
        specs.push((agents::meta("codebuddy"), vec![root.join("projects")]));
    }
    for (agent, roots) in specs {
        for root in roots {
            for path in walk_files(&root, ".jsonl") {
                if path
                    .components()
                    .any(|part| part.as_os_str() == "subagents")
                {
                    continue;
                }
                if let Some(session) = parse(&path, agent) {
                    if seen.insert(session.id.clone()) {
                        sessions.push(session);
                    }
                }
            }
        }
    }
    sessions.extend(scan_desktop(&mut seen));
    sessions
}

/// Claude Desktop 的会话元数据：`claude-code-sessions` 与
/// `local-agent-mode-sessions` 下的 JSON，以及 Cowork 的 JSONL 转写。
fn scan_desktop(seen: &mut HashSet<String>) -> Vec<SessionView> {
    let agent = agents::meta("claude-desktop");
    let mut sessions = Vec::new();
    let mut roots = Vec::new();
    if let Some(config) = super::config_dir() {
        roots.push(config.join("Claude"));
        roots.push(config.join("Claude-3p"));
    }
    for root in roots {
        for mode in ["local-agent-mode-sessions", "claude-code-sessions"] {
            let mode_root = root.join(mode);
            for path in walk_files(&mode_root, ".jsonl") {
                if path.file_name().and_then(|name| name.to_str()) == Some("audit.jsonl")
                    || path
                        .components()
                        .any(|part| part.as_os_str() == "subagents")
                {
                    continue;
                }
                if let Some(session) = parse(&path, agent) {
                    if seen.insert(session.id.clone()) {
                        sessions.push(session);
                    }
                }
            }
            for path in walk_files(&mode_root, ".json") {
                if let Some(session) = parse_desktop_title(&path) {
                    if seen.insert(session.id.clone()) {
                        sessions.push(session);
                    }
                }
            }
        }
    }
    sessions
}

fn parse_desktop_title(path: &Path) -> Option<SessionView> {
    let raw = std::fs::read_to_string(path).ok()?;
    let value = serde_json::from_str::<Value>(&raw).ok()?;
    let id = ["sessionId", "cliSessionId"]
        .iter()
        .find_map(|key| value.get(*key).and_then(Value::as_str))?;
    if value
        .get("isArchived")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return None;
    }
    let title = value
        .get("title")
        .and_then(Value::as_str)
        .map(short_title)
        .unwrap_or_default();
    Some(super::session(
        agents::meta("claude-desktop"),
        id,
        title,
        file_updated_ms(path),
        path,
        Vec::new(),
    ))
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(|value| expand_home(Path::new(&value)))
}

struct Scan {
    session_id: Option<String>,
    custom_title: String,
    ai_title: String,
    summary: String,
    first_prompt: String,
}

fn parse(path: &Path, agent: AgentMeta) -> Option<SessionView> {
    let mut scan = Scan {
        session_id: None,
        custom_title: String::new(),
        ai_title: String::new(),
        summary: String::new(),
        first_prompt: String::new(),
    };
    scan_lines(path, MAX_LINES, MAX_LINE_BYTES, |value| {
        scan_line(&mut scan, value);
        true
    });
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let id = scan.session_id.filter(|id| !id.is_empty()).unwrap_or(stem);
    let title = [
        scan.custom_title,
        scan.ai_title,
        scan.summary,
        scan.first_prompt.clone(),
    ]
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
        agent,
        &id,
        title,
        file_updated_ms(path),
        path,
        messages,
    ))
}

fn scan_line(scan: &mut Scan, value: &Value) {
    if scan.session_id.is_none() {
        scan.session_id = value
            .get("sessionId")
            .and_then(Value::as_str)
            .map(str::to_string);
    }
    let kind = value
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match kind {
        "custom-title" => {
            if let Some(title) = value.get("customTitle").and_then(Value::as_str) {
                scan.custom_title = short_title(title);
            }
        }
        "ai-title" => {
            if let Some(title) = value.get("aiTitle").and_then(Value::as_str) {
                scan.ai_title = short_title(title);
            }
        }
        "summary" => {
            if let Some(summary) = value.get("summary").and_then(Value::as_str) {
                scan.summary = short_title(summary);
            }
        }
        "user" | "message"
            if scan.first_prompt.is_empty()
                && value.get("role").and_then(Value::as_str).unwrap_or("user") == "user"
                && !value
                    .get("isMeta")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                && !value
                    .get("isSidechain")
                    .and_then(Value::as_bool)
                    .unwrap_or(false) =>
        {
            let content = value
                .pointer("/message/content")
                .or_else(|| value.get("content"));
            let text = content_text(content);
            if prompt_candidate(&text) {
                scan.first_prompt = short_title(&text);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_titles_and_first_prompt() {
        let lines = [
            r#"{"type":"user","isMeta":false,"isSidechain":false,"message":{"role":"user","content":"fix the build"},"sessionId":"abc"}"#,
            r#"{"type":"ai-title","aiTitle":"Build fix","sessionId":"abc"}"#,
        ];
        let mut scan = Scan {
            session_id: None,
            custom_title: String::new(),
            ai_title: String::new(),
            summary: String::new(),
            first_prompt: String::new(),
        };
        for line in lines {
            scan_line(&mut scan, &serde_json::from_str(line).expect("json"));
        }
        assert_eq!(scan.session_id.as_deref(), Some("abc"));
        assert_eq!(scan.ai_title, "Build fix");
        assert_eq!(scan.first_prompt, "fix the build");
    }

    #[test]
    fn reads_openai_style_messages() {
        let line = serde_json::json!({
            "type": "message",
            "role": "user",
            "content": [{ "type": "input_text", "text": "hello" }],
            "sessionId": "wb"
        });
        let mut scan = Scan {
            session_id: None,
            custom_title: String::new(),
            ai_title: String::new(),
            summary: String::new(),
            first_prompt: String::new(),
        };
        scan_line(&mut scan, &line);
        assert_eq!(scan.first_prompt, "hello");
    }
}
