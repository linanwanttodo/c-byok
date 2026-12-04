//! Agent 注册表：Magpie 会话来源的稳定 id、展示名、图标与分类。

use super::AgentView;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentMeta {
    pub id: &'static str,
    pub label: &'static str,
    pub icon_key: &'static str,
    pub category: &'static str,
}

pub const AGENTS: &[AgentMeta] = &[
    AgentMeta {
        id: "claude",
        label: "Claude Code",
        icon_key: "claude",
        category: "cli",
    },
    AgentMeta {
        id: "claude-desktop",
        label: "Claude Desktop",
        icon_key: "claude",
        category: "desktop",
    },
    AgentMeta {
        id: "codex",
        label: "Codex",
        icon_key: "codex",
        category: "cli",
    },
    AgentMeta {
        id: "opencode",
        label: "OpenCode",
        icon_key: "opencode",
        category: "cli",
    },
    AgentMeta {
        id: "pi",
        label: "Pi",
        icon_key: "pi",
        category: "cli",
    },
    AgentMeta {
        id: "omp",
        label: "Oh My Pi",
        icon_key: "omp",
        category: "cli",
    },
    AgentMeta {
        id: "droid",
        label: "Droid",
        icon_key: "droid",
        category: "cli",
    },
    AgentMeta {
        id: "gemini",
        label: "Gemini CLI",
        icon_key: "gemini",
        category: "cli",
    },
    AgentMeta {
        id: "antigravity",
        label: "Antigravity",
        icon_key: "antigravity",
        category: "ide",
    },
    AgentMeta {
        id: "agy",
        label: "Antigravity CLI",
        icon_key: "antigravity",
        category: "cli",
    },
    AgentMeta {
        id: "cursor",
        label: "Cursor",
        icon_key: "cursor",
        category: "ide",
    },
    AgentMeta {
        id: "grok",
        label: "Grok Build",
        icon_key: "grok",
        category: "cli",
    },
    AgentMeta {
        id: "dsh",
        label: "DeepSeek Harness",
        icon_key: "dsh",
        category: "cli",
    },
    AgentMeta {
        id: "cline",
        label: "Cline",
        icon_key: "cline",
        category: "cli",
    },
    AgentMeta {
        id: "qoder",
        label: "Qoder",
        icon_key: "qoder",
        category: "cli",
    },
    AgentMeta {
        id: "qoder-cn",
        label: "Qoder CN",
        icon_key: "qoder",
        category: "cli",
    },
    AgentMeta {
        id: "workbuddy",
        label: "WorkBuddy",
        icon_key: "workbuddy",
        category: "desktop",
    },
    AgentMeta {
        id: "workbuddy-ai",
        label: "WorkBuddy AI",
        icon_key: "workbuddy",
        category: "desktop",
    },
    AgentMeta {
        id: "codebuddy",
        label: "CodeBuddy",
        icon_key: "codebuddy",
        category: "cli",
    },
    AgentMeta {
        id: "raft",
        label: "Raft",
        icon_key: "raft",
        category: "cli",
    },
    AgentMeta {
        id: "cindy",
        label: "Cindy",
        icon_key: "cindy",
        category: "desktop",
    },
    AgentMeta {
        id: "stepcode",
        label: "Step Code",
        icon_key: "stepcode",
        category: "cli",
    },
    AgentMeta {
        id: "zcode",
        label: "ZCode",
        icon_key: "zcode",
        category: "desktop",
    },
    AgentMeta {
        id: "hermes",
        label: "Hermes",
        icon_key: "hermes",
        category: "cli",
    },
    AgentMeta {
        id: "alma",
        label: "Alma",
        icon_key: "alma",
        category: "desktop",
    },
    AgentMeta {
        id: "openmausbot",
        label: "OpenMausBot",
        icon_key: "openmausbot",
        category: "desktop",
    },
    AgentMeta {
        id: "catpaw",
        label: "CatPaw",
        icon_key: "catpaw",
        category: "ide",
    },
    AgentMeta {
        id: "dim",
        label: "Dim",
        icon_key: "dim",
        category: "cli",
    },
    AgentMeta {
        id: "liveagent",
        label: "LiveAgent",
        icon_key: "liveagent",
        category: "desktop",
    },
    AgentMeta {
        id: "minimax-code",
        label: "MiniMax Code",
        icon_key: "minimax",
        category: "cli",
    },
    AgentMeta {
        id: "kimi",
        label: "Kimi Code",
        icon_key: "kimi",
        category: "cli",
    },
    AgentMeta {
        id: "devin",
        label: "Devin",
        icon_key: "devin",
        category: "cli",
    },
];

pub fn meta(id: &str) -> AgentMeta {
    AGENTS
        .iter()
        .copied()
        .find(|agent| agent.id == id)
        .unwrap_or(AgentMeta {
            id: "agent",
            label: "Agent",
            icon_key: "agent",
            category: "cli",
        })
}

pub(crate) fn view(agent: AgentMeta) -> AgentView {
    AgentView {
        kind: agent.id.into(),
        label: agent.label.into(),
        icon_key: agent.icon_key.into(),
        category: agent.category.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_ids_are_unique() {
        let mut ids: Vec<_> = AGENTS.iter().map(|agent| agent.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), AGENTS.len());
    }

    #[test]
    fn unknown_agents_are_kept_generic() {
        let agent = meta("missing");
        assert_eq!(agent.icon_key, "agent");
        assert_eq!(agent.category, "cli");
    }
}
