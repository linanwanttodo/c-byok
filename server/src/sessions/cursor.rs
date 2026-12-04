//! Cursor / Grok Build 本地会话。
//!
//! 读取三类数据，读不到的来源直接跳过，不影响其它来源：
//! - `~/.config/Cursor/chats/**/store.db`：CLI 每次会话的 SQLite 元数据；
//! - `~/.config/Cursor/User/globalStorage/state.vscdb`：编辑器 composer 记录；
//! - `~/.cursor/projects/*/agent-transcripts/**/*.jsonl`：会话转写。
//!
//! 只读取，不写入也不删除任何 Cursor 文件。

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;
use sqlx::sqlite::SqliteConnection;

use super::agents;
use super::db::Snapshot;
use super::{content_text, file_updated_ms, short_title, walk_files, MessageView, SessionView};

const MAX_TRANSCRIPT_LINES: usize = 4000;
const MAX_MESSAGES: usize = 80;

pub async fn scan() -> Vec<SessionView> {
    let mut sessions = Vec::new();
    let mut index = HashMap::new();

    // 转写通常带有完整消息，先读；编辑器与 CLI 元数据随后补充标题和时间。
    for path in transcripts() {
        if let Some(session) = scan_transcript(&path) {
            insert(&mut sessions, &mut index, session);
        }
    }
    for path in cli_stores() {
        if let Some(session) = scan_cli(&path).await {
            insert(&mut sessions, &mut index, session);
        }
    }
    if let Some(path) = editor_db() {
        for session in scan_editor(&path).await {
            insert(&mut sessions, &mut index, session);
        }
    }
    sessions
}

fn insert(
    sessions: &mut Vec<SessionView>,
    index: &mut HashMap<String, usize>,
    session: SessionView,
) {
    let Some(&position) = index.get(&session.id) else {
        index.insert(session.id.clone(), sessions.len());
        sessions.push(session);
        return;
    };
    let current = &mut sessions[position];
    if session.messages.len() > current.messages.len() {
        *current = session;
        return;
    }
    if current.title.is_empty() {
        current.title = session.title;
    }
    current.updated_at_ms = current.updated_at_ms.max(session.updated_at_ms);
}

fn cursor_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("CURSOR_CONFIG_DIR") {
        let dir = dir.trim();
        if !dir.is_empty() {
            return Some(PathBuf::from(dir));
        }
    }
    dirs::config_dir().map(|config| config.join("Cursor"))
}

fn data_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("CURSOR_DATA_DIR") {
        let dir = dir.trim();
        if !dir.is_empty() {
            return Some(PathBuf::from(dir));
        }
    }
    dirs::home_dir().map(|home| home.join(".cursor"))
}

fn cli_stores() -> Vec<PathBuf> {
    cursor_dir()
        .map(|dir| walk_files(&dir.join("chats"), "store.db"))
        .unwrap_or_default()
}

fn editor_db() -> Option<PathBuf> {
    let path = cursor_dir()?.join("User/globalStorage/state.vscdb");
    path.is_file().then_some(path)
}

fn transcripts() -> Vec<PathBuf> {
    data_dir()
        .map(|dir| {
            walk_files(&dir.join("projects"), ".jsonl")
                .into_iter()
                .filter(|path| path.to_string_lossy().contains("agent-transcripts"))
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MetaFile {
    #[serde(default)]
    title: String,
    #[serde(default)]
    created_at_ms: i64,
    #[serde(default)]
    updated_at_ms: i64,
    #[serde(default)]
    is_subagent: bool,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoreMeta {
    #[serde(default)]
    name: String,
    #[serde(default)]
    created_at: i64,
}

async fn scan_cli(path: &Path) -> Option<SessionView> {
    let dir = path.parent()?;
    let id = dir.file_name()?.to_string_lossy().into_owned();
    let meta = std::fs::read_to_string(dir.join("meta.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<MetaFile>(&raw).ok())
        .unwrap_or_default();
    if meta.is_subagent {
        return None;
    }
    let stored = read_store_meta(path).await.unwrap_or_default();
    let title = clean_title(&meta.title).or_else(|| clean_title(&stored.name));
    let updated = [
        meta.updated_at_ms,
        meta.created_at_ms,
        stored.created_at,
        file_updated_ms(path),
    ]
    .into_iter()
    .find(|value| *value > 0)
    .unwrap_or_default();
    Some(session(id, path, title, updated, Vec::new()))
}

async fn read_store_meta(path: &Path) -> Option<StoreMeta> {
    let mut snapshot = Snapshot::open(path).await?;
    let value: Option<String> = sqlx::query_scalar("SELECT value FROM meta WHERE key = '0'")
        .fetch_optional(&mut snapshot.conn)
        .await
        .ok()?;
    snapshot.close().await;
    let value = value?;
    let raw = if value.trim_start().starts_with('{') {
        value
    } else {
        let bytes = hex::decode(value.trim()).ok()?;
        String::from_utf8(bytes).ok()?
    };
    serde_json::from_str::<StoreMeta>(&raw).ok()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Composer {
    #[serde(default)]
    composer_id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    created_at: i64,
    #[serde(default)]
    last_updated_at: i64,
    #[serde(default)]
    full_conversation_headers_only: Vec<Header>,
}

#[derive(Deserialize)]
struct Header {
    #[serde(rename = "bubbleId", default)]
    bubble_id: String,
}

async fn scan_editor(path: &Path) -> Vec<SessionView> {
    let Some(mut snapshot) = Snapshot::open(path).await else {
        return Vec::new();
    };
    let values: Vec<String> = sqlx::query_scalar(
        "SELECT value FROM cursorDiskKV WHERE key >= 'composerData:' AND key < 'composerData;'",
    )
    .fetch_all(&mut snapshot.conn)
    .await
    .unwrap_or_default();
    let mut sessions = Vec::new();
    for raw in values {
        let Ok(composer) = serde_json::from_str::<Composer>(&raw) else {
            continue;
        };
        if composer.full_conversation_headers_only.is_empty() && composer.name.is_empty() {
            continue;
        }
        let id = if composer.composer_id.is_empty() {
            continue;
        } else {
            composer.composer_id.clone()
        };
        let messages = editor_messages(&mut snapshot.conn, &id, &composer).await;
        let title = clean_title(&composer.name).or_else(|| {
            messages
                .iter()
                .find(|message| message.role == "user")
                .map(|message| short_title(&message.content))
        });
        let updated = [composer.last_updated_at, composer.created_at]
            .into_iter()
            .find(|value| *value > 0)
            .unwrap_or_else(|| file_updated_ms(path));
        sessions.push(session(id, path, title, updated, messages));
    }
    snapshot.close().await;
    sessions
}

async fn editor_messages(
    connection: &mut SqliteConnection,
    composer: &str,
    data: &Composer,
) -> Vec<MessageView> {
    let mut messages = Vec::new();
    for header in data
        .full_conversation_headers_only
        .iter()
        .take(MAX_MESSAGES)
    {
        if header.bubble_id.is_empty() {
            continue;
        }
        let key = format!("bubbleId:{composer}:{}", header.bubble_id);
        let value: Option<String> =
            sqlx::query_scalar("SELECT value FROM cursorDiskKV WHERE key = ?")
                .bind(key)
                .fetch_optional(&mut *connection)
                .await
                .ok()
                .flatten();
        let Some(value) = value else {
            continue;
        };
        let Ok(bubble) = serde_json::from_str::<Value>(&value) else {
            continue;
        };
        let role = match bubble.get("type").and_then(Value::as_i64) {
            Some(1) => "user",
            Some(2) => "assistant",
            _ => continue,
        };
        let text = bubble
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if !text.is_empty() {
            messages.push(MessageView {
                role: role.into(),
                content: text.to_string(),
            });
        }
    }
    messages
}

fn scan_transcript(path: &Path) -> Option<SessionView> {
    let file = std::fs::File::open(path).ok()?;
    let mut messages = Vec::new();
    for line in BufReader::new(file).lines().take(MAX_TRANSCRIPT_LINES) {
        let Ok(line) = line else {
            break;
        };
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let role = value
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if role != "user" && role != "assistant" {
            continue;
        }
        let mut text = content_text(value.pointer("/message/content"));
        if role == "user" {
            text = user_query(&text);
        }
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        if messages.len() < MAX_MESSAGES {
            messages.push(MessageView {
                role: role.into(),
                content: text.to_string(),
            });
        }
    }
    let title = messages
        .iter()
        .find(|message| message.role == "user")
        .map(|message| short_title(&message.content));
    if messages.is_empty() {
        return None;
    }
    let id = path.file_stem()?.to_string_lossy().into_owned();
    Some(session(id, path, title, file_updated_ms(path), messages))
}

fn user_query(text: &str) -> String {
    let Some(start) = text.find("<user_query>") else {
        return text.to_string();
    };
    let rest = &text[start + "<user_query>".len()..];
    let end = rest.find("</user_query>").unwrap_or(rest.len());
    rest[..end].trim().to_string()
}

fn session(
    id: String,
    path: &Path,
    title: Option<String>,
    updated_at_ms: i64,
    messages: Vec<MessageView>,
) -> SessionView {
    super::session(
        agents::meta("cursor"),
        &id,
        title.unwrap_or_default(),
        updated_at_ms,
        path,
        messages,
    )
}

fn clean_title(title: &str) -> Option<String> {
    let title = title.trim();
    if title.is_empty() || title == "New Agent" {
        None
    } else {
        Some(short_title(title))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_query_extracts_the_typed_text() {
        let text = "<timestamp>now</timestamp>\n<user_query>\nfix it\n</user_query>";
        assert_eq!(user_query(text), "fix it");
        assert_eq!(user_query("plain"), "plain");
    }

    #[test]
    fn new_agent_titles_are_empty() {
        assert_eq!(clean_title("New Agent"), None);
        assert_eq!(clean_title("  "), None);
        assert_eq!(clean_title("Real"), Some("Real".into()));
    }
}
