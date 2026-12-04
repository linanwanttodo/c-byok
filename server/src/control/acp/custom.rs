//! 用户手动添加的 ACP Agent：字段校验、持久化模型与检测结果合并。
//!
//! `command` 可以是可执行文件名，也可以是一整行 shell 命令；`args` 是追加参数。
//! 是否可用按第一个 token 在 PATH / 安装目录中是否存在来判断。

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

use super::catalog;
use super::detect::DetectedAgent;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub struct CustomAgent {
    pub id: String,
    pub label: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
}

impl CustomAgent {
    pub fn validate(mut self) -> Result<Self> {
        self.id = self.id.trim().to_string();
        self.label = self.label.trim().to_string();
        self.command = self.command.trim().to_string();
        self.args = self
            .args
            .into_iter()
            .map(|arg| arg.trim().to_string())
            .filter(|arg| !arg.is_empty())
            .collect();
        if self.id.is_empty() {
            return Err(Error::Config("自定义 ACP Agent 的 id 不能为空".into()));
        }
        if self.id.len() > 64
            || !self
                .id
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || "-_.".contains(ch))
        {
            return Err(Error::Config(
                "自定义 ACP Agent 的 id 只能包含字母、数字、点、短横线和下划线".into(),
            ));
        }
        if self.label.is_empty() {
            return Err(Error::Config("自定义 ACP Agent 的名称不能为空".into()));
        }
        if self.label.len() > 128 {
            return Err(Error::Config("自定义 ACP Agent 的名称过长".into()));
        }
        if self.command.is_empty() {
            return Err(Error::Config("自定义 ACP Agent 的命令不能为空".into()));
        }
        if self.command.len() > 2048 || !valid_text(&self.command) {
            return Err(Error::Config(
                "自定义 ACP Agent 的命令不能包含换行符或空字符".into(),
            ));
        }
        if self
            .args
            .iter()
            .any(|arg| arg.len() > 2048 || !valid_text(arg))
        {
            return Err(Error::Config(
                "自定义 ACP Agent 的参数不能包含换行符或空字符".into(),
            ));
        }
        Ok(self)
    }

    pub fn detected(&self, dirs: &[PathBuf]) -> DetectedAgent {
        // command 允许直接写参数：拆成可执行文件名 + 参数，沿用统一的 shell 转义。
        let mut parts = self.command.split_whitespace();
        let executable = parts.next().unwrap_or_default();
        let mut args: Vec<String> = parts.map(str::to_string).collect();
        args.extend(self.args.iter().cloned());
        DetectedAgent {
            id: self.id.clone(),
            label: self.label.clone(),
            command: executable.to_string(),
            args,
            env: BTreeMap::new(),
            source: "Custom".into(),
            available: catalog::resolve_command(executable, dirs).is_some(),
            custom: true,
        }
    }
}

fn valid_text(value: &str) -> bool {
    !value.contains(['\n', '\r', '\0'])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(id: &str, label: &str, command: &str) -> CustomAgent {
        CustomAgent {
            id: id.into(),
            label: label.into(),
            command: command.into(),
            args: Vec::new(),
        }
    }

    #[test]
    fn trims_fields_and_drops_empty_args() {
        let agent = CustomAgent {
            id: " my-agent ".into(),
            label: " My Agent ".into(),
            command: " opencode ".into(),
            args: vec![" acp ".into(), "".into()],
        }
        .validate()
        .expect("valid");
        assert_eq!(agent.id, "my-agent");
        assert_eq!(agent.label, "My Agent");
        assert_eq!(agent.command, "opencode");
        assert_eq!(agent.args, ["acp"]);
    }

    #[test]
    fn rejects_missing_and_unsafe_fields() {
        assert!(agent("", "Label", "cmd").validate().is_err());
        assert!(agent("bad id", "Label", "cmd").validate().is_err());
        assert!(agent("ok", "", "cmd").validate().is_err());
        assert!(agent("ok", "Label", "").validate().is_err());
        assert!(agent("ok", "Label", "cmd\nrm -rf /").validate().is_err());
    }

    #[test]
    fn custom_agents_are_marked_as_custom() {
        let detected = agent("mine", "Mine", "sh").detected(&catalog::search_path());
        assert!(detected.custom);
        assert_eq!(detected.source, "Custom");
    }

    #[test]
    fn command_may_carry_arguments() {
        let (spec, command) = if cfg!(windows) {
            ("cmd /C exit 0", "cmd")
        } else {
            ("sh -c true", "sh")
        };
        let detected = agent("mine", "Mine", spec).detected(&catalog::search_path());
        assert_eq!(detected.command, command);
        assert!(!detected.args.is_empty());
        assert!(detected.available);
    }
}
