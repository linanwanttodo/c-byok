//! Cursor-facing model aliases with ordered provider failover targets.
//!
//! An alias is a stable model ID that Cursor can select directly. Routing tries
//! the configured target model hashes in order and fails over before any model
//! output is emitted.
pub(crate) mod routing;

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct AliasInput {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Ordered by priority; the first usable target wins.
    #[serde(default)]
    pub targets: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Alias {
    pub id: String,
    #[serde(flatten)]
    pub config: AliasInput,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

pub fn normalize_alias_input(input: &AliasInput) -> Result<AliasInput> {
    let mut input = input.clone();
    input.name = input.name.trim().to_ascii_lowercase();
    if input.name.is_empty()
        || input.name.len() > 64
        || !input.name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
        })
    {
        return Err(Error::Config(
            "alias name must contain 1-64 ASCII lowercase letters, digits, dots, underscores or hyphens"
                .into(),
        ));
    }
    let mut seen = HashSet::new();
    input.targets = input
        .targets
        .into_iter()
        .map(|target| target.trim().to_owned())
        .collect::<Vec<_>>();
    for target in &input.targets {
        if target.is_empty() {
            return Err(Error::Config("alias targets cannot be empty".into()));
        }
        if !seen.insert(target.clone()) {
            return Err(Error::Config("alias targets must be unique".into()));
        }
    }
    if input.targets.is_empty() {
        input.enabled = false;
    }
    Ok(input)
}

fn default_true() -> bool {
    true
}

/// A catalog entry for one alias: the alias name plus whether it can serve.
#[derive(Clone, Debug)]
pub struct AliasCatalogEntry {
    pub name: String,
    pub description: String,
    pub available: bool,
}

/// Aliases that Cursor can select: enabled and backed by at least one
/// configured target model.
pub async fn catalog_entries(store: &crate::store::Store) -> Result<Vec<AliasCatalogEntry>> {
    let mut entries = Vec::new();
    for alias in store.aliases().await? {
        if !alias.config.enabled {
            continue;
        }
        let mut available = false;
        for target in &alias.config.targets {
            if store.model(target).await?.is_some() {
                available = true;
                break;
            }
        }
        if !available {
            continue;
        }
        entries.push(AliasCatalogEntry {
            name: alias.config.name.clone(),
            description: alias.config.description.clone(),
            available,
        });
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> AliasInput {
        serde_json::from_value(serde_json::json!({
            "name": " MY-Alias.1 ", "enabled": true, "targets": ["a", " b "]
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn catalog_entries_only_publish_usable_aliases() {
        let directory = tempfile::tempdir().unwrap();
        let store = crate::store::Store::connect(&format!(
            "sqlite://{}",
            directory.path().join("test.db").display()
        ))
        .await
        .unwrap();
        let model = store
            .create_model(
                &serde_json::from_value(serde_json::json!({
                    "display_name": "Primary",
                    "type": "openai",
                    "base_url": "https://example.invalid",
                    "api_key": "key",
                    "tooltip_data": "Primary",
                    "model_id": "primary"
                }))
                .unwrap(),
            )
            .await
            .unwrap();
        let usable = crate::alias::AliasInput {
            name: "usable".into(),
            description: "Works".into(),
            enabled: true,
            targets: vec![model.model_hash.clone()],
        };
        store.save_alias(None, &usable).await.unwrap();
        let disabled = crate::alias::AliasInput {
            name: "disabled".into(),
            enabled: false,
            targets: vec![model.model_hash.clone()],
            ..usable.clone()
        };
        store.save_alias(None, &disabled).await.unwrap();
        let dangling = crate::alias::AliasInput {
            name: "dangling".into(),
            enabled: true,
            targets: vec!["missing-model".into()],
            ..usable.clone()
        };
        store.save_alias(None, &dangling).await.unwrap();

        let entries = catalog_entries(&store).await.unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "usable");
        assert!(entries[0].available);
    }

    #[test]
    fn normalizes_names_targets_and_empty_aliases() {
        let normalized = normalize_alias_input(&input()).unwrap();
        assert_eq!(normalized.name, "my-alias.1");
        assert_eq!(normalized.targets, vec!["a", "b"]);
        assert!(normalized.enabled);

        let mut empty = input();
        empty.targets.clear();
        assert!(!normalize_alias_input(&empty).unwrap().enabled);

        for name in ["", "a b", "a/b", "é", &"a".repeat(65)] {
            assert!(normalize_alias_input(&AliasInput {
                name: name.into(),
                ..input()
            })
            .is_err());
        }

        let mut duplicate = input();
        duplicate.targets = vec!["a".into(), "a".into()];
        assert!(normalize_alias_input(&duplicate).is_err());
    }
}
