//! 本机 Agent 会话音源：统一本应用会话与 Magpie 支持的各 Agent 本地记录。
//!
//! 外部会话只读：扫描只读取 Agent 自己的目录，不会写入或删除任何文件。

pub mod agents;
mod antigravity;
mod claude;
mod codex;
mod cursor;
mod db;
mod droid;
mod gemini;
mod grok;
mod misc;
mod opencode;
mod pi;

use std::{
    collections::{HashMap, HashSet},
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::store::Store;
use crate::Result;

use agents::AgentMeta;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub id: String,
    pub title: String,
    pub agent: AgentView,
    pub updated_at_ms: i64,
    pub source: String,
    pub path: String,
    pub read_only: bool,
    pub messages: Vec<MessageView>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentView {
    pub kind: String,
    pub label: String,
    pub icon_key: String,
    pub category: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct MessageView {
    pub role: String,
    pub content: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionGroup {
    pub agent: AgentView,
    pub count: usize,
    pub updated_at_ms: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionList {
    pub sessions: Vec<SessionView>,
    pub groups: Vec<SessionGroup>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredSession {
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    agent: Option<StoredAgent>,
    #[serde(default)]
    messages: Vec<MessageView>,
    #[serde(default)]
    updated_at: i64,
}

#[derive(Deserialize)]
struct StoredAgent {
    kind: String,
    #[serde(default)]
    label: String,
}

/// 本应用保存的会话 + 本机检测到的外部会话，按最近活跃时间倒序。
/// `days` 只保留最近 N 天；None 表示全部。
pub async fn collect(store: &Store, days: Option<u32>) -> Result<SessionList> {
    let mut sessions = stored_sessions(store).await?;
    let mut seen: HashSet<String> = sessions.iter().map(|item| item.id.clone()).collect();
    for session in scan_external().await {
        if seen.insert(session.id.clone()) {
            sessions.push(session);
        }
    }
    // 目录里混入的非会话 JSONL 会产出空标题、空消息的行，不展示。
    sessions.retain(|session| !session.title.trim().is_empty() || !session.messages.is_empty());
    if let Some(days) = days.filter(|days| *days > 0) {
        let cutoff = now_ms() - i64::from(days) * 24 * 60 * 60 * 1000;
        sessions.retain(|session| session.updated_at_ms >= cutoff);
    }
    sessions.sort_by_key(|left| std::cmp::Reverse(left.updated_at_ms));
    let groups = group_sessions(&sessions);
    Ok(SessionList { sessions, groups })
}

/// Titles for active Cursor/Grok Build conversations only. Avoids scanning
/// unrelated agent sources on a hot mobile RPC.
pub async fn active_titles(store: &Store, ids: &[String]) -> Result<HashMap<String, String>> {
    let wanted = ids.iter().map(String::as_str).collect::<HashSet<_>>();
    let mut titles = HashMap::new();
    for session in stored_sessions(store).await? {
        remember_title(&mut titles, &wanted, &session);
    }
    for session in cursor::scan().await {
        remember_title(&mut titles, &wanted, &session);
    }
    for session in grok::scan() {
        remember_title(&mut titles, &wanted, &session);
    }
    Ok(titles)
}

fn remember_title(
    titles: &mut HashMap<String, String>,
    wanted: &HashSet<&str>,
    session: &SessionView,
) {
    let title = session.title.trim();
    if title.is_empty() {
        return;
    }
    // 外部会话 id 带 "{agent}:" 前缀，活动会话用的是原始 conversationId。
    let key = if wanted.contains(session.id.as_str()) {
        session.id.as_str()
    } else if let Some((_, raw)) = session.id.rsplit_once(':') {
        if !wanted.contains(raw) {
            return;
        }
        raw
    } else {
        return;
    };
    titles
        .entry(key.to_string())
        .or_insert_with(|| title.to_string());
}

fn group_sessions(sessions: &[SessionView]) -> Vec<SessionGroup> {
    let mut groups: Vec<SessionGroup> = Vec::new();
    for session in sessions {
        match groups.iter_mut().find(|group| {
            group.agent.kind == session.agent.kind
                // 手机端自己的 ACP 会话 kind 都是 acp，必须再按 Agent 名分开。
                && (session.agent.kind != "acp" || group.agent.label == session.agent.label)
        }) {
            Some(group) => {
                group.count += 1;
                group.updated_at_ms = group.updated_at_ms.max(session.updated_at_ms);
            }
            None => groups.push(SessionGroup {
                agent: session.agent.clone(),
                count: 1,
                updated_at_ms: session.updated_at_ms,
            }),
        }
    }
    groups
}

async fn scan_external() -> Vec<SessionView> {
    let mut sessions = claude::scan();
    sessions.extend(codex::scan());
    sessions.extend(pi::scan());
    sessions.extend(droid::scan());
    sessions.extend(opencode::scan().await);
    sessions.extend(cursor::scan().await);
    sessions.extend(grok::scan());
    sessions.extend(gemini::scan());
    sessions.extend(antigravity::scan().await);
    sessions.extend(misc::scan().await);
    sessions
}

async fn stored_sessions(store: &Store) -> Result<Vec<SessionView>> {
    let Some(raw) = store.mobile_sessions().await? else {
        return Ok(Vec::new());
    };
    let values = serde_json::from_str::<Value>(&raw)
        .ok()
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default();
    Ok(values.into_iter().filter_map(stored_view).collect())
}

fn stored_view(value: Value) -> Option<SessionView> {
    let stored = serde_json::from_value::<StoredSession>(value).ok()?;
    let (kind, label) = match stored.agent {
        Some(agent) => (agent.kind, agent.label),
        None => ("byok".to_string(), "BYOK".to_string()),
    };
    let label = if label.trim().is_empty() {
        kind.clone()
    } else {
        label
    };
    let (icon, category) = mobile_look(&kind, &label);
    Some(SessionView {
        id: stored.id,
        title: stored.title,
        agent: AgentView {
            kind,
            label,
            icon_key: icon,
            category,
        },
        updated_at_ms: stored.updated_at,
        source: "mobile".into(),
        path: String::new(),
        read_only: false,
        messages: stored.messages,
    })
}

/// 手机端保存的 Agent 只声明了 byok / acp；按名称推断展示图标与分类。
fn mobile_look(kind: &str, label: &str) -> (String, String) {
    if kind == "acp" {
        let label = label.to_lowercase();
        let icon = if label.contains("claude") {
            "claude"
        } else if label.contains("codex") || label.contains("openai") {
            "codex"
        } else if label.contains("cursor") {
            "cursor"
        } else if label.contains("gemini") {
            "gemini"
        } else {
            "acp"
        };
        return (icon.into(), "cli".into());
    }
    (kind.to_string(), "cli".into())
}

pub(crate) fn session(
    agent: AgentMeta,
    id: &str,
    title: String,
    updated_at_ms: i64,
    path: &Path,
    messages: Vec<MessageView>,
) -> SessionView {
    SessionView {
        id: format!("{}:{}", agent.id, id),
        title,
        agent: agents::view(agent),
        updated_at_ms,
        source: agent.id.into(),
        path: path.display().to_string(),
        read_only: true,
        messages,
    }
}

pub(crate) fn db_session(
    agent: AgentMeta,
    id: &str,
    title: String,
    updated_at_ms: i64,
    path: &Path,
    messages: Vec<MessageView>,
) -> SessionView {
    session(agent, id, title, updated_at_ms, path, messages)
}

pub(crate) fn message(role: &str, content: &str) -> Vec<MessageView> {
    let content = content.trim();
    if content.is_empty() {
        Vec::new()
    } else {
        vec![MessageView {
            role: role.into(),
            content: content.to_string(),
        }]
    }
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

pub(crate) fn home_dir() -> Option<PathBuf> {
    dirs::home_dir()
}

pub(crate) fn config_dir() -> Option<PathBuf> {
    dirs::config_dir()
}

pub(crate) fn data_dir() -> Option<PathBuf> {
    dirs::data_dir()
}

pub(crate) fn expand_home(path: &Path) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path.to_path_buf();
    };
    if text == "~" {
        return home_dir().unwrap_or_else(|| path.to_path_buf());
    }
    if let Some(rest) = text.strip_prefix("~/") {
        if let Some(home) = home_dir() {
            return home.join(rest);
        }
    }
    path.to_path_buf()
}

pub(crate) fn walk_files(root: &Path, suffix: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    walk(root, suffix, &mut files, 0);
    files
}

fn walk(dir: &Path, suffix: &str, files: &mut Vec<PathBuf>, depth: usize) {
    if depth > 12 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            walk(&path, suffix, files, depth + 1);
        } else if file_type.is_file() && path.to_string_lossy().ends_with(suffix) {
            files.push(path);
        }
    }
}

pub(crate) fn walk_named(root: &Path, name: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    walk_named_in(root, name, &mut files, 0);
    files
}

fn walk_named_in(dir: &Path, name: &str, files: &mut Vec<PathBuf>, depth: usize) {
    if depth > 12 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            walk_named_in(&path, name, files, depth + 1);
        } else if file_type.is_file()
            && path.file_name().and_then(|value| value.to_str()) == Some(name)
        {
            files.push(path);
        }
    }
}

pub(crate) fn file_updated_ms(path: &Path) -> i64 {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or_default()
}

/// 逐行读取 JSONL；`visit` 返回 false 时停止。单行过长或解析失败时跳过。
pub(crate) fn scan_lines<F>(path: &Path, max_lines: usize, max_bytes: usize, mut visit: F)
where
    F: FnMut(&Value) -> bool,
{
    let Ok(file) = std::fs::File::open(path) else {
        return;
    };
    for line in BufReader::new(file).lines().take(max_lines) {
        let Ok(line) = line else {
            break;
        };
        if line.len() > max_bytes {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if !visit(&value) {
            break;
        }
    }
}

pub(crate) fn content_text(value: Option<&Value>) -> String {
    let Some(value) = value else {
        return String::new();
    };
    match value {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter(|part| {
                matches!(
                    part.get("type").and_then(Value::as_str),
                    Some("text" | "input_text" | "output_text")
                ) || (part.get("type").is_none() && part.get("text").is_some())
            })
            .filter_map(|part| part.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

pub(crate) fn short_title(text: &str) -> String {
    let cleaned = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = cleaned.chars();
    let title: String = chars.by_ref().take(80).collect();
    if chars.next().is_some() {
        format!("{title}...")
    } else {
        title
    }
}

pub(crate) fn prompt_candidate(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty()
        && !text.starts_with('<')
        && !text.starts_with('{')
        && !text.starts_with("# AGENTS.md")
        && !text.contains("<INSTRUCTIONS>")
        && !text.starts_with("<session_context>")
}

pub(crate) fn rfc3339_ms(text: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(text.trim())
        .ok()
        .map(|time| time.timestamp_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_title_collapses_whitespace_and_truncates() {
        assert_eq!(short_title("  hello\n  world  "), "hello world");
        let long = "a".repeat(100);
        assert_eq!(short_title(&long).chars().count(), 83);
    }

    #[test]
    fn stored_sessions_keep_the_mobile_shape() {
        let view = stored_view(serde_json::json!({
            "id": "s1",
            "title": "Hi",
            "agent": { "kind": "acp", "label": "Claude Code" },
            "messages": [{ "role": "user", "content": "hello" }],
            "updatedAt": 42
        }))
        .expect("session");
        assert_eq!(view.source, "mobile");
        assert!(!view.read_only);
        assert_eq!(view.agent.icon_key, "claude");
        assert_eq!(view.updated_at_ms, 42);
    }

    #[test]
    fn prompt_candidates_skip_context_blocks() {
        assert!(!prompt_candidate("<system-reminder>"));
        assert!(!prompt_candidate("# AGENTS.md instructions"));
        assert!(!prompt_candidate("<session_context>"));
        assert!(prompt_candidate("fix the build"));
    }

    #[test]
    fn groups_count_sessions_per_agent() {
        let meta = agents::meta("claude");
        let other = agents::meta("codex");
        let sessions = vec![
            session(meta, "a", "A".into(), 2, Path::new("/a"), Vec::new()),
            session(meta, "b", "B".into(), 1, Path::new("/b"), Vec::new()),
            session(other, "c", "C".into(), 3, Path::new("/c"), Vec::new()),
        ];
        let groups = group_sessions(&sessions);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].agent.kind, "claude");
        assert_eq!(groups[0].count, 2);
    }
}
