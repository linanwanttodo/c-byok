//! 其余 Agent 的本地会话：文件型直接解析，数据库型按已知表结构尽力读取。

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::Value;
use sqlx::sqlite::SqliteConnection;
use sqlx::Row;

use super::agents::{self, AgentMeta};
use super::db::Snapshot;
use super::{
    content_text, expand_home, file_updated_ms, home_dir, prompt_candidate, rfc3339_ms, scan_lines,
    short_title, walk_files, walk_named, MessageView, SessionView,
};

pub async fn scan() -> Vec<SessionView> {
    let mut sessions = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |list: Vec<SessionView>, sessions: &mut Vec<SessionView>| {
        for session in list {
            if seen.insert(session.id.clone()) {
                sessions.push(session);
            }
        }
    };
    add(cline(), &mut sessions);
    add(dsh(), &mut sessions);
    add(liveagent(), &mut sessions);
    add(kimi(), &mut sessions);
    add(devin(), &mut sessions);
    add(openmausbot(), &mut sessions);
    for (agent, path, tables) in db_specs() {
        add(generic_db(&path, agent, tables).await, &mut sessions);
    }
    sessions
}

#[allow(clippy::type_complexity)]
fn db_specs() -> Vec<(AgentMeta, PathBuf, &'static [&'static str])> {
    let mut specs = Vec::new();
    let Some(home) = home_dir() else {
        return specs;
    };
    if let Some(config) = super::config_dir() {
        specs.push((
            agents::meta("alma"),
            config.join("alma").join("chat_threads.db"),
            &["chat_threads"][..],
        ));
    }
    specs.push((
        agents::meta("catpaw"),
        home.join(".sankuai")
            .join("CatPawAI")
            .join("sqliteDB")
            .join("globalCache.sqlite"),
        &["t_conversations"][..],
    ));
    if let Some(hermes) = std::env::var("HERMES_HOME")
        .ok()
        .map(|value| expand_home(Path::new(value.trim())))
        .or_else(|| Some(home.join(".hermes")))
    {
        specs.push((
            agents::meta("hermes"),
            hermes.join("state.db"),
            &["sessions", "session"][..],
        ));
    }
    if let Some(dim) = std::env::var("DIM_HOME")
        .ok()
        .map(|value| expand_home(Path::new(value.trim())))
        .or_else(|| Some(home.join(".dim")))
    {
        specs.push((
            agents::meta("dim"),
            dim.join("rust").join("dimcode.sqlite"),
            &["sessions", "session", "conversations"][..],
        ));
    }
    specs
}

async fn generic_db(
    path: &Path,
    agent: AgentMeta,
    tables: &'static [&'static str],
) -> Vec<SessionView> {
    if !path.is_file() {
        return Vec::new();
    }
    let Some(mut snapshot) = Snapshot::open(path).await else {
        return Vec::new();
    };
    let mut sessions = Vec::new();
    for table in tables {
        let columns = columns(&mut snapshot.conn, table).await;
        if columns.is_empty() {
            continue;
        }
        let id = pick(
            &columns,
            &["id", "conversation_id", "thread_id", "session_id"],
        );
        let title = pick(&columns, &["title", "name"]);
        let updated = pick(
            &columns,
            &[
                "updated_at",
                "update_time",
                "last_updated_at",
                "time_updated",
                "updatedAt",
                "last_message_at",
                "created_at",
                "create_time",
                "timestamp",
            ],
        );
        let Some(id) = id else {
            continue;
        };
        let title_expr = title
            .map(|name| format!("CAST({name} AS TEXT)"))
            .unwrap_or_else(|| "''".into());
        let updated_expr = updated
            .map(|name| format!("CAST({name} AS TEXT)"))
            .unwrap_or_else(|| "''".into());
        let query = format!(
            "SELECT CAST({id} AS TEXT) AS id, {title_expr} AS title, {updated_expr} AS updated FROM {table} LIMIT 5000"
        );
        let rows = sqlx::query(&query)
            .fetch_all(&mut snapshot.conn)
            .await
            .unwrap_or_default();
        for row in rows {
            let id: String = row.try_get("id").unwrap_or_default();
            if id.is_empty() {
                continue;
            }
            let title: String = row.try_get("title").unwrap_or_default();
            let updated: String = row.try_get("updated").unwrap_or_default();
            sessions.push(super::db_session(
                agent,
                &id,
                short_title(&title),
                parse_time(&updated).unwrap_or_else(|| file_updated_ms(path)),
                path,
                Vec::new(),
            ));
        }
        break;
    }
    snapshot.close().await;
    sessions
}

async fn columns(conn: &mut SqliteConnection, table: &str) -> Vec<String> {
    let query = format!("PRAGMA table_info({table})");
    sqlx::query(&query)
        .fetch_all(&mut *conn)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter_map(|row| row.try_get::<String, _>("name").ok())
        .collect()
}

fn pick(columns: &[String], names: &[&str]) -> Option<String> {
    names
        .iter()
        .find(|name| columns.iter().any(|column| column == *name))
        .map(|name| (*name).to_string())
}

fn parse_time(value: &str) -> Option<i64> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if let Ok(number) = value.parse::<i64>() {
        return (number > 0).then_some(if number < 10_000_000_000 {
            number * 1000
        } else {
            number
        });
    }
    rfc3339_ms(value).or_else(|| {
        chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S%.f")
            .ok()
            .map(|time| time.and_utc().timestamp_millis())
    })
}

fn json_time(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64().filter(|value| *value > 0),
        Value::String(text) => parse_time(text),
        _ => None,
    }
}

fn cline() -> Vec<SessionView> {
    let mut sessions = Vec::new();
    for root in cline_roots() {
        for path in walk_files(&root, ".messages.json") {
            let id = path
                .parent()
                .and_then(|dir| dir.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            if id.is_empty() {
                continue;
            }
            let manifest = path
                .parent()
                .map(|dir| dir.join(format!("{id}.json")))
                .and_then(|manifest| std::fs::read_to_string(manifest).ok())
                .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                .unwrap_or(Value::Null);
            let mut title = manifest
                .get("metadata")
                .and_then(|meta| meta.get("title"))
                .and_then(Value::as_str)
                .or_else(|| manifest.get("prompt").and_then(Value::as_str))
                .map(short_title)
                .unwrap_or_default();
            let prompt = first_cline_prompt(&path);
            if title.is_empty() {
                title = prompt.clone();
            }
            let messages = if prompt.is_empty() {
                Vec::new()
            } else {
                vec![MessageView {
                    role: "user".into(),
                    content: prompt,
                }]
            };
            sessions.push(super::session(
                agents::meta("cline"),
                &id,
                title,
                file_updated_ms(&path),
                &path,
                messages,
            ));
        }
    }
    sessions
}

fn cline_roots() -> Vec<PathBuf> {
    if let Some(dir) = std::env::var("CLINE_SESSION_DATA_DIR")
        .ok()
        .filter(|value| !value.trim().is_empty())
    {
        return vec![PathBuf::from(dir)];
    }
    let base = std::env::var("CLINE_DATA_DIR")
        .ok()
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("CLINE_DIR")
                .ok()
                .map(|dir| PathBuf::from(dir).join("data"))
        })
        .or_else(|| home_dir().map(|home| home.join(".cline").join("data")));
    base.map(|base| vec![base.join("sessions")])
        .unwrap_or_default()
}

fn first_cline_prompt(path: &Path) -> String {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return String::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&raw) else {
        return String::new();
    };
    let messages = value.get("messages").and_then(Value::as_array);
    let Some(messages) = messages else {
        return String::new();
    };
    for message in messages {
        if message.get("role").and_then(Value::as_str) != Some("user") {
            continue;
        }
        let text = content_text(message.get("content"));
        let text = text
            .split_once('>')
            .map(|(_, rest)| rest)
            .unwrap_or(&text)
            .replace("</user_input>", "");
        let text = text.trim();
        if prompt_candidate(text) {
            return short_title(text);
        }
    }
    String::new()
}

fn dsh() -> Vec<SessionView> {
    let Some(root) = std::env::var("DSH_HOME")
        .ok()
        .map(|value| expand_home(Path::new(value.trim())))
        .or_else(|| home_dir().map(|home| home.join(".dsh")))
    else {
        return Vec::new();
    };
    walk_files(&root.join("sessions"), ".jsonl")
        .into_iter()
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("session"))
        })
        .filter_map(|path| {
            let mut id = String::new();
            let mut title = String::new();
            let mut prompt = String::new();
            scan_lines(&path, 2000, 2 * 1024 * 1024, |value| {
                if id.is_empty() {
                    id = value
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                }
                match value
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                {
                    "session/title" => {
                        if let Some(name) = value.pointer("/data/title").and_then(Value::as_str) {
                            title = short_title(name);
                        }
                    }
                    "user/message" if prompt.is_empty() => {
                        let text = content_text(value.pointer("/data/content"));
                        if prompt_candidate(&text) {
                            prompt = short_title(&text);
                        }
                    }
                    _ => {}
                }
                true
            });
            if id.is_empty() {
                id = path.file_stem()?.to_string_lossy().into_owned();
            }
            let title = if title.is_empty() {
                prompt.clone()
            } else {
                title
            };
            let messages = if prompt.is_empty() {
                Vec::new()
            } else {
                vec![MessageView {
                    role: "user".into(),
                    content: prompt,
                }]
            };
            Some(super::session(
                agents::meta("dsh"),
                &id,
                title,
                file_updated_ms(&path),
                &path,
                messages,
            ))
        })
        .collect()
}

fn liveagent() -> Vec<SessionView> {
    let Some(home) = home_dir() else {
        return Vec::new();
    };
    let root = home.join(".liveagent").join("sessions");
    walk_named(&root, "session.jsonl")
        .into_iter()
        .map(|path| {
            let mut id = String::new();
            let mut title = String::new();
            let mut prompt = String::new();
            let mut updated = 0;
            scan_lines(&path, 2000, 2 * 1024 * 1024, |value| {
                if value.get("type").and_then(Value::as_str) == Some("session_meta") {
                    let payload = value.get("payload").unwrap_or(&Value::Null);
                    id = payload
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .into();
                    title = payload
                        .get("title")
                        .and_then(Value::as_str)
                        .map(short_title)
                        .unwrap_or_default();
                    updated = payload
                        .get("updated_at")
                        .and_then(Value::as_str)
                        .and_then(rfc3339_ms)
                        .unwrap_or(0);
                }
                if prompt.is_empty()
                    && value
                        .pointer("/payload/message/role")
                        .and_then(Value::as_str)
                        == Some("user")
                {
                    let text = content_text(value.pointer("/payload/message/content"));
                    if prompt_candidate(&text) {
                        prompt = short_title(&text);
                    }
                }
                true
            });
            let stem = path
                .parent()
                .and_then(|dir| dir.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            if id.is_empty() {
                id = stem;
            }
            let title = if title.is_empty() {
                prompt.clone()
            } else {
                title
            };
            let messages = if prompt.is_empty() {
                Vec::new()
            } else {
                vec![MessageView {
                    role: "user".into(),
                    content: prompt,
                }]
            };
            super::session(
                agents::meta("liveagent"),
                &id,
                title,
                if updated > 0 {
                    updated
                } else {
                    file_updated_ms(&path)
                },
                &path,
                messages,
            )
        })
        .collect()
}

fn kimi() -> Vec<SessionView> {
    let Some(root) = std::env::var("KIMI_CODE_HOME")
        .ok()
        .map(|value| expand_home(Path::new(value.trim())))
        .or_else(|| home_dir().map(|home| home.join(".kimi-code")))
    else {
        return Vec::new();
    };
    walk_named(&root.join("sessions"), "state.json")
        .into_iter()
        .filter_map(|path| {
            let raw = std::fs::read_to_string(&path).ok()?;
            let value = serde_json::from_str::<Value>(&raw).ok()?;
            let id = path
                .parent()
                .and_then(|dir| dir.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut title = value
                .get("title")
                .and_then(Value::as_str)
                .map(short_title)
                .unwrap_or_default();
            if title.is_empty() || title == "New Session" {
                title = value
                    .get("lastPrompt")
                    .and_then(Value::as_str)
                    .map(short_title)
                    .unwrap_or_default();
            }
            let updated = value
                .get("updatedAt")
                .and_then(Value::as_str)
                .and_then(rfc3339_ms)
                .unwrap_or_else(|| file_updated_ms(&path));
            Some(super::session(
                agents::meta("kimi"),
                &id,
                title,
                updated,
                &path,
                Vec::new(),
            ))
        })
        .collect()
}

fn devin() -> Vec<SessionView> {
    let mut roots = Vec::new();
    if let Some(dir) = std::env::var("DEVIN_SESSIONS_DIR")
        .ok()
        .filter(|value| !value.trim().is_empty())
    {
        roots.push(PathBuf::from(dir).join("cli"));
    }
    if let Some(home) = home_dir() {
        roots.push(home.join(".devin").join("cli"));
    }
    let mut sessions = Vec::new();
    for root in roots {
        for path in walk_files(&root.join("sessions"), "log.jsonl") {
            let id = path
                .parent()
                .and_then(|dir| dir.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let meta = path
                .parent()
                .map(|dir| dir.join("meta.json"))
                .and_then(|path| std::fs::read_to_string(path).ok())
                .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                .unwrap_or(Value::Null);
            let title = meta
                .get("title")
                .and_then(Value::as_str)
                .map(short_title)
                .unwrap_or_default();
            sessions.push(super::session(
                agents::meta("devin"),
                &id,
                title,
                file_updated_ms(&path),
                &path,
                Vec::new(),
            ));
        }
    }
    sessions
}

fn openmausbot() -> Vec<SessionView> {
    let Some(root) = std::env::var("OMB_DATA_DIR")
        .ok()
        .map(|value| expand_home(Path::new(value.trim())))
        .or_else(|| home_dir().map(|home| home.join(".openmausbot")))
    else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(root.join("bots.json")) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    let mut threads = Vec::new();
    collect_threads(&value, &mut threads);
    threads
        .into_iter()
        .map(|(id, title, updated)| {
            super::session(
                agents::meta("openmausbot"),
                &id,
                title,
                updated,
                &root.join("messages.db"),
                Vec::new(),
            )
        })
        .collect()
}

fn collect_threads(value: &Value, out: &mut Vec<(String, String, i64)>) {
    match value {
        Value::Object(map) => {
            if let Some(id) = map
                .get("threadId")
                .or_else(|| map.get("thread_id"))
                .and_then(Value::as_str)
            {
                let title = map
                    .get("title")
                    .and_then(Value::as_str)
                    .map(short_title)
                    .unwrap_or_default();
                let updated = map
                    .get("updatedAt")
                    .or_else(|| map.get("updated_at"))
                    .and_then(json_time)
                    .unwrap_or_default();
                out.push((id.to_string(), title, updated));
                return;
            }
            for child in map.values() {
                collect_threads(child, out);
            }
        }
        Value::Array(items) => {
            for child in items {
                collect_threads(child, out);
            }
        }
        _ => {}
    }
}
