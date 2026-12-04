//! 本机 ACP Agent 检测：Orca 式的 PATH 探测，加上 JetBrains Air / Zed 的
//! `agent_servers` 配置读取。结果统一为同一份条目，供桌面「ACP」页展示。

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use super::catalog::{self, LaunchSpec, CATALOG};
use super::custom::CustomAgent;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DetectedAgent {
    pub id: String,
    pub label: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// `PATH`、`JetBrains Air`、`Zed`、`Custom` 等来源。
    pub source: String,
    pub available: bool,
    /// 是否由用户手动添加（可编辑、删除）。
    pub custom: bool,
}

impl DetectedAgent {
    /// 存进 `acp_agent_command` 的 shell 命令行（环境变量前置，参数按需转义）。
    pub fn command_line(&self) -> String {
        let mut parts: Vec<String> = self
            .env
            .iter()
            .map(|(name, value)| format!("{name}={}", shell_quote(value)))
            .collect();
        parts.push(shell_quote(&self.command));
        parts.extend(self.args.iter().map(|arg| shell_quote(arg)));
        parts.join(" ")
    }
}

fn shell_quote(value: &str) -> String {
    if !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || "-_./:=@".contains(ch))
    {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// 收集所有来源的 Agent，按可用性排序并按「命令 + 参数」去重。
pub fn detect() -> Vec<DetectedAgent> {
    let dirs = catalog::search_path();
    let mut entries = Vec::new();
    entries.extend(config_agents(&dirs));
    entries.extend(catalog_agents(&dirs));

    let mut seen = HashSet::new();
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.available));
    entries.retain(|entry| seen.insert(format!("{}|{}", entry.command, entry.args.join("\u{0}"))));
    entries.sort_by(|left, right| {
        right
            .available
            .cmp(&left.available)
            .then_with(|| left.label.to_lowercase().cmp(&right.label.to_lowercase()))
    });
    entries
}

/// 自动检测结果与自定义 Agent 合并后的完整列表。
pub fn detect_all(custom: Vec<CustomAgent>) -> Vec<DetectedAgent> {
    let dirs = catalog::search_path();
    let custom_ids: HashSet<&str> = custom.iter().map(|agent| agent.id.as_str()).collect();
    let mut entries = detect();
    // 自定义配置优先：同 id 的自动检测项被替换，避免列表出现两份。
    entries.retain(|entry| !custom_ids.contains(entry.id.as_str()));
    entries.extend(custom.iter().map(|agent| agent.detected(&dirs)));
    entries.sort_by(|left, right| {
        right
            .available
            .cmp(&left.available)
            .then_with(|| left.label.to_lowercase().cmp(&right.label.to_lowercase()))
    });
    entries
}

fn catalog_agents(dirs: &[PathBuf]) -> Vec<DetectedAgent> {
    CATALOG
        .iter()
        .filter_map(|spec| catalog_agent(spec, dirs))
        .collect()
}

fn catalog_agent(spec: &LaunchSpec, dirs: &[PathBuf]) -> Option<DetectedAgent> {
    let mut names = vec![spec.command];
    names.extend(spec.aliases.iter().copied());
    let resolved = names
        .iter()
        .find_map(|name| catalog::resolve_command(name, dirs))?;
    Some(DetectedAgent {
        id: format!("catalog:{}", spec.id),
        label: spec.label.to_string(),
        command: resolved.to_string_lossy().into_owned(),
        args: spec.args.iter().map(|arg| arg.to_string()).collect(),
        env: spec
            .env
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect(),
        source: "PATH".into(),
        available: true,
        custom: false,
    })
}

fn config_agents(dirs: &[PathBuf]) -> Vec<DetectedAgent> {
    let mut entries = Vec::new();
    for (source, path) in config_files() {
        let Some(block) = read_agent_servers(&path) else {
            continue;
        };
        for (name, server) in block {
            let Some(mut agent) = server_agent(&source, &name, &server) else {
                continue;
            };
            if let Some(resolved) = resolve_configured(&agent.command, dirs) {
                agent.command = resolved.to_string_lossy().into_owned();
                agent.available = true;
            }
            entries.push(agent);
        }
    }
    entries
}

/// 检测目标文件：每个 JetBrains 产品目录下的 `acp.json`，以及 Zed 的
/// `settings.json`。只读取，不改写。
fn config_files() -> Vec<(String, PathBuf)> {
    let mut files = Vec::new();
    if let Some(root) = jetbrains_root() {
        if let Ok(products) = std::fs::read_dir(&root) {
            for product in products.flatten() {
                let acp = product.path().join("acp.json");
                if acp.is_file() {
                    let name = format!("JetBrains {}", product.file_name().to_string_lossy());
                    files.push((name, acp));
                }
            }
        }
    }
    if let Some(settings) = zed_settings() {
        files.push(("Zed".into(), settings));
    }
    files
}

fn jetbrains_root() -> Option<PathBuf> {
    #[cfg(all(unix, not(target_os = "macos")))]
    let root = dirs::config_dir()?.join("JetBrains");
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    let root = dirs::data_dir()?.join("JetBrains");
    root.is_dir().then_some(root)
}

fn zed_settings() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let path = dirs::data_dir()?.join("Zed").join("settings.json");
    #[cfg(not(target_os = "windows"))]
    let path = dirs::home_dir()?.join(".config/zed/settings.json");
    path.is_file().then_some(path)
}

fn read_agent_servers(path: &Path) -> Option<serde_json::Map<String, Value>> {
    let source = std::fs::read_to_string(path).ok()?;
    let parsed: Value = serde_json::from_str(&source).ok()?;
    match parsed.get("agent_servers")?.as_object() {
        Some(servers) if !servers.is_empty() => Some(servers.clone()),
        _ => None,
    }
}

fn server_agent(source: &str, name: &str, server: &Value) -> Option<DetectedAgent> {
    let command = server.get("command")?.as_str()?.trim();
    if command.is_empty() {
        return None;
    }
    let mut args = Vec::new();
    if let Some(values) = server.get("args").and_then(Value::as_array) {
        for value in values {
            if let Some(arg) = value.as_str() {
                args.push(arg.to_string());
            }
        }
    }
    let mut env = BTreeMap::new();
    if let Some(values) = server.get("env").and_then(Value::as_object) {
        for (key, value) in values {
            if let Some(value) = value.as_str() {
                env.insert(key.clone(), value.to_string());
            }
        }
    }
    Some(DetectedAgent {
        id: format!("{}:{}", source.to_lowercase().replace(' ', "-"), name),
        label: name.to_string(),
        command: command.to_string(),
        args,
        env,
        source: source.to_string(),
        available: false,
        custom: false,
    })
}

fn resolve_configured(command: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let path = Path::new(command);
    if path.is_absolute() {
        return path.is_file().then(|| path.to_path_buf());
    }
    if command.contains('/') {
        return None;
    }
    catalog::resolve_command(command, dirs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_quoting_keeps_simple_values_bare() {
        assert_eq!(shell_quote("acp"), "acp");
        assert_eq!(shell_quote("/usr/bin/opencode"), "/usr/bin/opencode");
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn command_lines_prefix_env_and_quote_args() {
        let agent = DetectedAgent {
            id: "test".into(),
            label: "Test".into(),
            command: "/usr/bin/agent".into(),
            args: vec!["acp".into(), "two words".into()],
            env: BTreeMap::from([("MODE".into(), "acp".into())]),
            source: "PATH".into(),
            available: true,
            custom: false,
        };
        assert_eq!(
            agent.command_line(),
            "MODE=acp /usr/bin/agent acp 'two words'"
        );
    }

    #[test]
    fn server_agent_requires_a_command() {
        let missing = serde_json::json!({ "args": ["acp"] });
        assert!(server_agent("Zed", "X", &missing).is_none());
        let present = serde_json::json!({ "command": "npx", "args": ["-y", "pkg"] });
        let agent = server_agent("Zed", "X", &present).expect("agent");
        assert_eq!(agent.command, "npx");
        assert_eq!(agent.args, ["-y", "pkg"]);
    }
}
