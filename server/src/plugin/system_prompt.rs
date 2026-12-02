//! System-prompt plugin options and host-side injection rules.
//!
//! Ported from magpie's system-prompt middleware:
//! <https://github.com/magpie-community/plugins/tree/main/packages/system-prompt>
//!
//! The plugin data stores New API's `system_prompt` channel option. The host has
//! no middleware hooks, so it reads these options and applies them while
//! compiling a Cursor run instead of forwarding them through a gateway.
use serde::{Deserialize, Serialize};

use super::data::PluginDataStore;
use crate::{Error, Result};

/// Well-known plugin id that owns the options. Matches the bundled manifest.
pub const PLUGIN_ID: &str = "system-prompt";
/// Plugin data key holding [`SystemPromptOptions`].
pub const OPTIONS_KEY: &str = "options";
/// Agent id used when the request does not name a harness. Cursor is the only
/// agent served by this host, so this is its id for the `agents` filter.
pub const HOST_AGENT_ID: &str = "cursor";

/// New API's system prompt options.
///
/// Mirrors magpie's middleware options exactly:
/// `{ "system_prompt": string, "override": bool, "position": "append" |
/// "prepend", "agents": string[], "models": string[] }`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", default)]
pub struct SystemPromptOptions {
    /// Prompt to give the agent. Empty means nothing is applied.
    pub system_prompt: String,
    /// Add the prompt even when the agent already sends one.
    #[serde(rename = "override")]
    pub override_prompt: bool,
    /// Where to put the prompt relative to the agent's own one.
    pub position: SystemPromptPosition,
    /// Apply only to these agents. Empty means every agent.
    pub agents: Vec<String>,
    /// Apply only to models whose names start with one of these prefixes.
    /// Empty means every model.
    pub models: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SystemPromptPosition {
    /// Put our prompt after the agent's own one, preserving its cache prefix.
    #[default]
    Append,
    /// Put our prompt before the agent's own one.
    Prepend,
}

impl SystemPromptOptions {
    /// Parses stored or submitted JSON. `null` (no data yet) yields defaults.
    pub fn from_value(value: serde_json::Value) -> Result<Self> {
        if value.is_null() {
            return Ok(Self::default());
        }
        serde_json::from_value(value)
            .map_err(|error| Error::Config(format!("invalid system-prompt options: {error}")))
    }

    pub async fn load(data: &PluginDataStore) -> Result<Self> {
        let value = data.read(PLUGIN_ID, OPTIONS_KEY).await?;
        Self::from_value(value)
    }

    pub async fn save(&self, data: &PluginDataStore) -> Result<()> {
        data.update(PLUGIN_ID, OPTIONS_KEY, &serde_json::to_value(self)?)
            .await
    }

    pub async fn load_managed() -> Result<Self> {
        Self::load(&PluginDataStore::managed()?).await
    }

    /// Decides the run's instructions after applying this option set.
    ///
    /// Returns `None` when the instructions must stay unchanged: no prompt is
    /// configured, a filter excludes this agent or model, or the agent already
    /// has a prompt and `override` is off.
    pub fn apply(&self, existing: &str, agent: &str, model: &str) -> Option<String> {
        if self.system_prompt.is_empty() || !self.applies_to(agent, model) {
            return None;
        }
        if existing.is_empty() {
            return Some(self.system_prompt.clone());
        }
        if !self.override_prompt {
            return None;
        }
        Some(match self.position {
            SystemPromptPosition::Append => format!("{existing}\n{}", self.system_prompt),
            SystemPromptPosition::Prepend => format!("{}\n{existing}", self.system_prompt),
        })
    }

    fn applies_to(&self, agent: &str, model: &str) -> bool {
        let agent_matches = self.agents.is_empty() || self.agents.iter().any(|name| name == agent);
        agent_matches && (self.models.is_empty() || matches_model(model, &self.models))
    }
}

/// Prefix match copied from magpie's middleware: a prefix begins the whole
/// model id or the part after one of its `/` segments, case aside.
fn matches_model(model: &str, prefixes: &[String]) -> bool {
    let model = model.to_lowercase();
    let mut starts = vec![0];
    for (index, _) in model.match_indices('/') {
        starts.push(index + 1);
    }
    prefixes
        .iter()
        .map(|prefix| prefix.to_lowercase())
        .any(|prefix| {
            starts
                .iter()
                .any(|&start| model[start..].starts_with(&prefix))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(json: serde_json::Value) -> SystemPromptOptions {
        SystemPromptOptions::from_value(json).unwrap()
    }

    #[test]
    fn defaults_are_empty_append_and_no_override() {
        assert_eq!(
            options(serde_json::json!({})),
            SystemPromptOptions {
                system_prompt: String::new(),
                override_prompt: false,
                position: SystemPromptPosition::Append,
                agents: Vec::new(),
                models: Vec::new(),
            }
        );
        assert_eq!(
            SystemPromptOptions::from_value(serde_json::Value::Null).unwrap(),
            SystemPromptOptions::default()
        );
    }

    #[test]
    fn parses_reference_option_names() {
        let parsed = options(serde_json::json!({
            "system_prompt": "Be brief.",
            "override": true,
            "position": "prepend",
            "agents": ["cursor"],
            "models": ["gemini-3.8-flash"]
        }));
        assert_eq!(parsed.system_prompt, "Be brief.");
        assert!(parsed.override_prompt);
        assert_eq!(parsed.position, SystemPromptPosition::Prepend);
        assert_eq!(parsed.agents, ["cursor"]);
        assert_eq!(parsed.models, ["gemini-3.8-flash"]);
    }

    #[test]
    fn rejects_wrong_types_and_positions() {
        assert!(SystemPromptOptions::from_value(serde_json::json!({
            "system_prompt": 1
        }))
        .is_err());
        assert!(SystemPromptOptions::from_value(serde_json::json!({
            "override": "yes"
        }))
        .is_err());
        assert!(SystemPromptOptions::from_value(serde_json::json!({
            "position": "middle"
        }))
        .is_err());
        assert!(SystemPromptOptions::from_value(serde_json::json!({
            "models": [1]
        }))
        .is_err());
    }

    #[test]
    fn no_existing_prompt_gets_ours() {
        let options = options(serde_json::json!({ "system_prompt": "Be brief." }));
        assert_eq!(
            options.apply("", HOST_AGENT_ID, "m"),
            Some("Be brief.".into())
        );
    }

    #[test]
    fn existing_prompt_stays_without_override() {
        let options = options(serde_json::json!({ "system_prompt": "Be brief." }));
        assert_eq!(options.apply("You code.", HOST_AGENT_ID, "m"), None);
    }

    #[test]
    fn override_appends_after_the_agents_own_prompt() {
        let options = options(serde_json::json!({
            "system_prompt": "Be brief.", "override": true
        }));
        assert_eq!(
            options.apply("You code.", HOST_AGENT_ID, "m"),
            Some("You code.\nBe brief.".into())
        );
    }

    #[test]
    fn override_prepends_before_the_agents_own_prompt() {
        let options = options(serde_json::json!({
            "system_prompt": "Be brief.", "override": true, "position": "prepend"
        }));
        assert_eq!(
            options.apply("You code.", HOST_AGENT_ID, "m"),
            Some("Be brief.\nYou code.".into())
        );
    }

    #[test]
    fn filters_agents_and_models() {
        let by_agent = options(serde_json::json!({
            "system_prompt": "Be brief.", "agents": ["claude"]
        }));
        assert_eq!(by_agent.apply("", HOST_AGENT_ID, "m"), None);
        assert_eq!(by_agent.apply("", "claude", "m"), Some("Be brief.".into()));

        let by_model = options(serde_json::json!({
            "system_prompt": "Be brief.", "models": ["gemini-3.8-flash"]
        }));
        assert_eq!(
            by_model.apply("", HOST_AGENT_ID, "google/gemini-3.8-flash"),
            Some("Be brief.".into())
        );
        assert_eq!(
            by_model.apply("", HOST_AGENT_ID, "openrouter/google/gemini-3.8-flash"),
            Some("Be brief.".into())
        );
        assert_eq!(
            by_model.apply("", HOST_AGENT_ID, "google/Gemini-3.8-Flash"),
            Some("Be brief.".into())
        );
        assert_eq!(by_model.apply("", HOST_AGENT_ID, "google/gemini-3.8"), None);
        assert_eq!(
            by_model.apply("", HOST_AGENT_ID, "google/xgemini-3.8-flash"),
            None
        );
        assert_eq!(
            by_model.apply("", HOST_AGENT_ID, "google/gemini-3.8-pro"),
            None
        );
    }

    #[test]
    fn empty_prompt_does_nothing() {
        let options = options(serde_json::json!({ "system_prompt": "" }));
        assert_eq!(options.apply("", HOST_AGENT_ID, "m"), None);
        assert_eq!(options.apply("You code.", HOST_AGENT_ID, "m"), None);
    }

    #[tokio::test]
    async fn options_round_trip_through_plugin_data() {
        let root = tempfile::tempdir().unwrap();
        let data = PluginDataStore::for_test(root.path().join("data")).unwrap();
        assert_eq!(
            SystemPromptOptions::load(&data).await.unwrap(),
            SystemPromptOptions::default()
        );

        let saved = SystemPromptOptions {
            system_prompt: "Be brief.".into(),
            override_prompt: true,
            position: SystemPromptPosition::Prepend,
            agents: vec!["cursor".into()],
            models: vec!["gemini-3.8-flash".into()],
        };
        saved.save(&data).await.unwrap();
        assert_eq!(SystemPromptOptions::load(&data).await.unwrap(), saved);
    }
}
