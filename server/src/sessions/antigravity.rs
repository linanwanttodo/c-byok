//! Antigravity 与 Antigravity CLI：`conversation_summaries.db` 中的会话摘要。
//!
//! 读取不到摘要库时，退回 `conversations/*.db` 的文件时间，不阻塞其它 Agent。

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use sqlx::Row;

use super::agents::{self, AgentMeta};
use super::db::Snapshot;
use super::{expand_home, file_updated_ms, home_dir, short_title, MessageView, SessionView};

pub async fn scan() -> Vec<SessionView> {
    let mut sessions = Vec::new();
    let mut seen = HashSet::new();
    for (agent, dir) in roots() {
        let summaries = dir.join("conversation_summaries.db");
        let mut found = false;
        if summaries.is_file() {
            for session in scan_summaries(&summaries, agent).await {
                found = true;
                if seen.insert(session.id.clone()) {
                    sessions.push(session);
                }
            }
        }
        if !found {
            for session in scan_conversations(&dir.join("conversations"), agent) {
                if seen.insert(session.id.clone()) {
                    sessions.push(session);
                }
            }
        }
    }
    sessions
}

fn roots() -> Vec<(AgentMeta, PathBuf)> {
    let mut roots = Vec::new();
    let Some(home) = home_dir() else {
        return roots;
    };
    let gemini = home.join(".gemini");
    roots.push((agents::meta("antigravity"), gemini.join("antigravity")));
    roots.push((
        agents::meta("antigravity"),
        gemini.join("antigravity-insiders"),
    ));
    if let Ok(dir) = std::env::var("AGY_HOME") {
        let dir = dir.trim();
        if !dir.is_empty() {
            roots.push((agents::meta("agy"), expand_home(Path::new(dir))));
        }
    }
    roots.push((agents::meta("agy"), gemini.join("antigravity-cli")));
    roots
}

async fn scan_summaries(path: &Path, agent: AgentMeta) -> Vec<SessionView> {
    let Some(mut snapshot) = Snapshot::open(path).await else {
        return Vec::new();
    };
    let rows = sqlx::query(
        "SELECT conversation_id, title, preview, step_count, \
         CAST(strftime('%s', last_modified_time) AS INTEGER) * 1000 AS updated_ms \
         FROM conversation_summaries ORDER BY last_modified_time DESC",
    )
    .fetch_all(&mut snapshot.conn)
    .await
    .unwrap_or_default();
    let mut sessions = Vec::new();
    for row in rows {
        let id: String = row.try_get("conversation_id").unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        let title: String = row.try_get("title").unwrap_or_default();
        let preview: String = row.try_get("preview").unwrap_or_default();
        let steps: i64 = row.try_get("step_count").unwrap_or_default();
        if steps <= 0 && title.trim().is_empty() && preview.trim().is_empty() {
            continue;
        }
        let updated: i64 = row.try_get("updated_ms").unwrap_or_default();
        let updated = if updated > 0 {
            updated
        } else {
            file_updated_ms(path)
        };
        let summary = [short_title(&title), short_title(&preview)]
            .into_iter()
            .find(|value| !value.is_empty())
            .unwrap_or_default();
        let messages = if preview.trim().is_empty() {
            Vec::new()
        } else {
            vec![MessageView {
                role: "user".into(),
                content: short_title(&preview),
            }]
        };
        sessions.push(super::db_session(
            agent, &id, summary, updated, path, messages,
        ));
    }
    snapshot.close().await;
    sessions
}

fn scan_conversations(dir: &Path, agent: AgentMeta) -> Vec<SessionView> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("db") {
                return None;
            }
            let id = path.file_stem()?.to_string_lossy().into_owned();
            Some(super::db_session(
                agent,
                &id,
                String::new(),
                file_updated_ms(&path),
                &path,
                Vec::new(),
            ))
        })
        .collect()
}
