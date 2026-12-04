//! OpenCode 与 ZCode：SQLite `session` / `session_v2` 表中的会话。
//!
//! 数据库在 WAL 模式下常被应用占用；`db::Snapshot` 会在临时目录复制后读取，
//! 不修改原数据库及其旁文件。

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::Value;
use sqlx::sqlite::SqliteConnection;
use sqlx::Row;

use super::agents::{self, AgentMeta};
use super::db::Snapshot;
use super::{content_text, home_dir, prompt_candidate, short_title, MessageView, SessionView};

pub async fn scan() -> Vec<SessionView> {
    let mut sessions = Vec::new();
    let mut seen = HashSet::new();
    let mut dbs: Vec<(AgentMeta, PathBuf)> = Vec::new();
    if let Some(path) = opencode_db() {
        dbs.push((agents::meta("opencode"), path));
    }
    if let Some(home) = home_dir() {
        let path = home.join(".zcode").join("cli").join("db").join("db.sqlite");
        if path.is_file() {
            dbs.push((agents::meta("zcode"), path));
        }
    }
    for (agent, path) in dbs {
        for session in scan_db(&path, agent).await {
            if seen.insert(session.id.clone()) {
                sessions.push(session);
            }
        }
    }
    sessions
}

fn opencode_db() -> Option<PathBuf> {
    if let Some(path) = std::env::var("OPENCODE_DB")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty() && value != ":memory:")
    {
        let path = PathBuf::from(path);
        return Some(if path.is_absolute() {
            path
        } else {
            opencode_dir()?.join(path)
        });
    }
    Some(opencode_dir()?.join("opencode.db"))
}

fn opencode_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var("XDG_DATA_HOME")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
    {
        return Some(PathBuf::from(dir).join("opencode"));
    }
    home_dir().map(|home| home.join(".local").join("share").join("opencode"))
}

async fn scan_db(path: &Path, agent: AgentMeta) -> Vec<SessionView> {
    if !path.is_file() {
        return Vec::new();
    }
    let Some(mut snapshot) = Snapshot::open(path).await else {
        return Vec::new();
    };
    let mut rows = query_sessions(&mut snapshot.conn, "session_v2").await;
    if rows.is_empty() {
        rows = query_sessions(&mut snapshot.conn, "session").await;
    }
    let mut sessions = Vec::new();
    for row in rows {
        let id: String = row.try_get("id").unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        let title: String = row
            .try_get::<Option<String>, _>("title")
            .ok()
            .flatten()
            .unwrap_or_default();
        let created: i64 = row.try_get("time_created").unwrap_or_default();
        let updated: i64 = row.try_get("time_updated").unwrap_or_default();
        let updated = updated.max(created);
        let summary = user_message(&mut snapshot.conn, &id).await;
        let title = [short_title(&title), summary.clone()]
            .into_iter()
            .find(|value| !value.is_empty())
            .unwrap_or_default();
        let messages = if summary.is_empty() {
            Vec::new()
        } else {
            vec![MessageView {
                role: "user".into(),
                content: summary,
            }]
        };
        sessions.push(super::db_session(
            agent, &id, title, updated, path, messages,
        ));
    }
    snapshot.close().await;
    sessions
}

async fn query_sessions(conn: &mut SqliteConnection, table: &str) -> Vec<sqlx::sqlite::SqliteRow> {
    let query = format!(
        "SELECT id, title, time_created, time_updated FROM {table} ORDER BY time_updated DESC"
    );
    sqlx::query(&query)
        .fetch_all(conn)
        .await
        .unwrap_or_default()
}

async fn user_message(conn: &mut SqliteConnection, id: &str) -> String {
    let row = sqlx::query(
        "SELECT data FROM session_message WHERE session_id = ? AND type = 'user' ORDER BY seq LIMIT 1",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await
    .ok()
    .flatten();
    let Some(row) = row else {
        return String::new();
    };
    let data: String = row.try_get("data").unwrap_or_default();
    let Ok(value) = serde_json::from_str::<Value>(&data) else {
        return String::new();
    };
    let text = value
        .get("text")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            value
                .pointer("/metadata/displayText")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .or_else(|| {
            let content = value.get("content")?;
            let text = content_text(Some(content));
            (!text.is_empty()).then_some(text)
        })
        .unwrap_or_default();
    if prompt_candidate(&text) {
        short_title(&text)
    } else {
        String::new()
    }
}
