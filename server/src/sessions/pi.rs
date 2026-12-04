//! Pi 格式 JSONL 家族：Pi、omp、Cindy、Step Code、Raft、MiniMax Code。
//!
//! 每个文件是一段会话：首行 `type=session` 带 id/cwd，之后是事件行；
//! omp 还有 `title` / `title_change` 行。最近活跃时间取文件修改时间。

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::agents::{self, AgentMeta};
use super::{
    config_dir, content_text, data_dir, expand_home, file_updated_ms, home_dir, prompt_candidate,
    scan_lines, short_title, walk_files, MessageView, SessionView,
};

const MAX_LINES: usize = 4000;
const MAX_LINE_BYTES: usize = 2 * 1024 * 1024;

pub fn scan() -> Vec<SessionView> {
    let mut sessions = Vec::new();
    let mut seen = HashSet::new();
    for spec in specs() {
        for root in spec.roots {
            for path in walk_files(&root, ".jsonl") {
                if !main_file(&path) {
                    continue;
                }
                let Some(session) = parse(&path, spec.agent) else {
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

struct Spec {
    agent: AgentMeta,
    roots: Vec<PathBuf>,
}

fn specs() -> Vec<Spec> {
    let mut specs = Vec::new();
    let home = home_dir();
    if let Some(pi) = env_dir("PI_CODING_AGENT_DIR")
        .or_else(|| home.as_ref().map(|home| home.join(".pi").join("agent")))
    {
        let mut roots = vec![pi.join("sessions")];
        if let Some(session_dir) = pi_session_dir(&pi) {
            roots.push(session_dir);
        }
        specs.push(Spec {
            agent: agents::meta("pi"),
            roots,
        });
    }
    if let Some(omp) = home.as_ref().map(|home| home.join(".omp").join("agent")) {
        let mut roots = vec![omp.join("sessions")];
        roots.extend(walk_dirs(&omp.join("..").join("profiles"), "sessions"));
        if let Some(data) = data_dir() {
            let xdg = data.join("omp").join("sessions");
            if xdg.is_dir() {
                roots.push(xdg);
            }
        }
        specs.push(Spec {
            agent: agents::meta("omp"),
            roots,
        });
    }
    if let Some(config) = config_dir() {
        specs.push(Spec {
            agent: agents::meta("cindy"),
            roots: vec![
                config.join("Cindy").join("pi-agent-home").join("sessions"),
                config
                    .join("CindyGlobal")
                    .join("pi-agent-home")
                    .join("sessions"),
            ],
        });
    }
    if let Some(step) = env_dir("STEP_CODING_AGENT_DIR").or_else(|| {
        let name = std::env::var("STEPCODE_CONFIG_DIR").unwrap_or_else(|_| ".stepcode".into());
        home.as_ref().map(|home| home.join(name).join("agent"))
    }) {
        specs.push(Spec {
            agent: agents::meta("stepcode"),
            roots: vec![step.join("sessions")],
        });
    }
    if let Some(slock) =
        env_dir("SLOCK_HOME").or_else(|| home.as_ref().map(|home| home.join(".slock")))
    {
        let agents_dir = slock.join("agents");
        let mut roots = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&agents_dir) {
            for entry in entries.flatten() {
                if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                    roots.push(entry.path().join(".pi-sessions"));
                    roots.push(entry.path().join(".builtin-sessions"));
                }
            }
        }
        specs.push(Spec {
            agent: agents::meta("raft"),
            roots,
        });
    }
    if let Some(minimax) = home.as_ref().map(|home| home.join(".minimax")) {
        specs.push(Spec {
            agent: agents::meta("minimax-code"),
            roots: vec![minimax.join("v2").join("sessions")],
        });
    }
    specs
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(|value| expand_home(Path::new(&value)))
}

fn pi_session_dir(pi: &Path) -> Option<PathBuf> {
    let raw = std::fs::read_to_string(pi.join("settings.json")).ok()?;
    let value = serde_json::from_str::<Value>(&raw).ok()?;
    value
        .get("sessionDir")
        .and_then(Value::as_str)
        .map(|dir| expand_home(Path::new(dir)))
}

fn walk_dirs(root: &Path, name: &str) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return dirs;
    };
    for entry in entries.flatten() {
        if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
            continue;
        }
        let candidate = entry.path().join("agent").join(name);
        if candidate.is_dir() {
            dirs.push(candidate);
        }
    }
    dirs
}

fn main_file(path: &Path) -> bool {
    let text = path.to_string_lossy();
    if text.contains("subagents") || text.contains("btw-history") {
        return false;
    }
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| stem != "session" && stem.contains('_'))
}

struct Scan {
    session_id: Option<String>,
    title: String,
    first_prompt: String,
}

fn parse(path: &Path, agent: AgentMeta) -> Option<SessionView> {
    let mut scan = Scan {
        session_id: None,
        title: String::new(),
        first_prompt: String::new(),
    };
    scan_lines(path, MAX_LINES, MAX_LINE_BYTES, |value| {
        scan_line(&mut scan, value);
        true
    });
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let fallback = stem.split_once('_').map(|(_, id)| id).unwrap_or(&stem);
    let id = scan
        .session_id
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| fallback.to_string());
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
        agent,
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
    match kind {
        "session" => {
            scan.session_id = value.get("id").and_then(Value::as_str).map(str::to_string);
        }
        "title" | "title_change" => {
            if let Some(title) = value.get("title").and_then(Value::as_str) {
                if !title.trim().is_empty() {
                    scan.title = short_title(title);
                }
            }
        }
        "message"
            if scan.first_prompt.is_empty()
                && value
                    .pointer("/message/role")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    == "user" =>
        {
            let text = content_text(value.pointer("/message/content"));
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
    fn reads_session_header_and_prompt() {
        let mut scan = Scan {
            session_id: None,
            title: String::new(),
            first_prompt: String::new(),
        };
        for line in [
            serde_json::json!({ "type": "session", "id": "abc" }),
            serde_json::json!({
                "type": "message",
                "message": { "role": "user", "content": "fix logs" }
            }),
        ] {
            scan_line(&mut scan, &line);
        }
        assert_eq!(scan.session_id.as_deref(), Some("abc"));
        assert_eq!(scan.first_prompt, "fix logs");
    }

    #[test]
    fn skips_subagent_and_auxiliary_files() {
        assert!(main_file(Path::new("/x/2026_abc.jsonl")));
        assert!(!main_file(Path::new("/x/session.jsonl")));
        assert!(!main_file(Path::new("/x/subagents/a.jsonl")));
    }
}
