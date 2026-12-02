//! Persists model aliases and enforces the shared alias/model name namespace.
use sqlx::Row;

use crate::alias::{normalize_alias_input, Alias, AliasInput};
use crate::{Error, Result};

use super::{now_ms, Store};

const ALIAS_COLUMNS: &str =
    "id, name, description, enabled, targets_json, created_at_ms, updated_at_ms";

impl Store {
    pub async fn aliases(&self) -> Result<Vec<Alias>> {
        sqlx::query(&format!(
            "SELECT {ALIAS_COLUMNS} FROM aliases ORDER BY name, id"
        ))
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(alias_from_row)
        .collect()
    }

    pub async fn alias(&self, id: &str) -> Result<Option<Alias>> {
        sqlx::query(&format!("SELECT {ALIAS_COLUMNS} FROM aliases WHERE id = ?"))
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .map(alias_from_row)
            .transpose()
    }

    pub async fn alias_by_name(&self, name: &str) -> Result<Option<Alias>> {
        sqlx::query(&format!(
            "SELECT {ALIAS_COLUMNS} FROM aliases WHERE name = ? COLLATE NOCASE"
        ))
        .bind(name)
        .fetch_optional(&self.pool)
        .await?
        .map(alias_from_row)
        .transpose()
    }

    /// Whether the name belongs to an existing alias.
    pub async fn is_alias_name(&self, name: &str) -> Result<bool> {
        Ok(
            sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM aliases WHERE name = ? COLLATE NOCASE)",
            )
            .bind(name)
            .fetch_one(&self.pool)
            .await?,
        )
    }

    /// Reorder targets by saving with the new order; `id` selects create vs update.
    pub async fn save_alias(&self, id: Option<&str>, input: &AliasInput) -> Result<Alias> {
        let input = normalize_alias_input(input)?;
        let mut session = self.write_session().await?;
        let mut transaction = session.begin().await?;
        let now = now_ms();
        let (id, created_at_ms) = match id {
            Some(id) => {
                let current: Option<(String, i64)> =
                    sqlx::query_as("SELECT name, created_at_ms FROM aliases WHERE id = ?")
                        .bind(id)
                        .fetch_optional(&mut *transaction)
                        .await?;
                let (old_name, created_at_ms) =
                    current.ok_or_else(|| Error::RunNotFound(format!("alias {id}")))?;
                if !old_name.eq_ignore_ascii_case(&input.name) {
                    ensure_model_name_available(&mut transaction, &input.name, &id).await?;
                }
                (id.to_owned(), created_at_ms)
            }
            None => {
                ensure_model_name_available(&mut transaction, &input.name, "").await?;
                (uuid::Uuid::new_v4().to_string(), now)
            }
        };
        sqlx::query(
            "INSERT INTO aliases (id, name, description, enabled, targets_json, created_at_ms, updated_at_ms)
             VALUES (?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, description = excluded.description,
             enabled = excluded.enabled, targets_json = excluded.targets_json,
             updated_at_ms = excluded.updated_at_ms",
        )
        .bind(&id)
        .bind(&input.name)
        .bind(&input.description)
        .bind(input.enabled)
        .bind(serde_json::to_string(&input.targets)?)
        .bind(created_at_ms)
        .bind(now)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        session.committed();
        Ok(Alias {
            id,
            config: input,
            created_at_ms,
            updated_at_ms: now,
        })
    }

    pub async fn delete_alias(&self, id: &str) -> Result<()> {
        let mut session = self.write_session().await?;
        let mut transaction = session.begin().await?;
        let result = sqlx::query("DELETE FROM aliases WHERE id = ?")
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        if result.rows_affected() != 1 {
            return Err(Error::RunNotFound(format!("alias {id}")));
        }
        transaction.commit().await?;
        session.committed();
        Ok(())
    }
}

/// Enforce the shared namespace when aliases or API models claim a name.
pub(super) async fn ensure_model_name_available(
    transaction: &mut sqlx::SqliteConnection,
    name: &str,
    alias_id: &str,
) -> Result<()> {
    let collision: bool = sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1 FROM aliases WHERE (name = ? COLLATE NOCASE) AND id <> ?
        ) OR EXISTS(
            SELECT 1 FROM model_configs WHERE model_id = ? COLLATE NOCASE OR model_hash = ? COLLATE NOCASE
        )",
    )
    .bind(name)
    .bind(alias_id)
    .bind(name)
    .bind(name)
    .fetch_one(&mut *transaction)
    .await?;
    if collision {
        return Err(Error::Config(format!(
            "alias name '{name}' is already used by an alias or API model"
        )));
    }
    Ok(())
}

fn alias_from_row(row: sqlx::sqlite::SqliteRow) -> Result<Alias> {
    Ok(Alias {
        id: row.try_get("id")?,
        config: AliasInput {
            name: row.try_get("name")?,
            description: row.try_get("description")?,
            enabled: row.try_get("enabled")?,
            targets: serde_json::from_str(row.try_get::<String, _>("targets_json")?.as_str())?,
        },
        created_at_ms: row.try_get("created_at_ms")?,
        updated_at_ms: row.try_get("updated_at_ms")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(name: &str, targets: &[&str]) -> AliasInput {
        AliasInput {
            name: name.into(),
            description: "Ordered targets".into(),
            enabled: true,
            targets: targets.iter().map(|target| target.to_string()).collect(),
        }
    }

    async fn store() -> (tempfile::TempDir, Store) {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::connect(&format!(
            "sqlite://{}",
            directory.path().join("test.db").display()
        ))
        .await
        .unwrap();
        (directory, store)
    }

    async fn model(store: &Store, model_id: &str) -> crate::model::ModelConfig {
        store
            .create_model(
                &serde_json::from_value(serde_json::json!({
                    "display_name": "Test", "type": "openai", "base_url": "https://example.com",
                    "api_key": "key", "tooltip_data": "Test", "model_id": model_id
                }))
                .unwrap(),
            )
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn ordered_targets_round_trip_and_reorder() {
        let (_directory, store) = store().await;
        let original = input("MY-ALIAS", &["a", "b"]);
        let saved = store.save_alias(None, &original).await.unwrap();
        assert_eq!(saved.config.name, "my-alias");
        assert_eq!(saved.config.targets, vec!["a", "b"]);
        assert_eq!(store.alias(&saved.id).await.unwrap(), Some(saved.clone()));
        assert_eq!(
            store.alias_by_name("my-alias").await.unwrap(),
            Some(saved.clone())
        );
        assert_eq!(store.aliases().await.unwrap(), vec![saved.clone()]);

        let mut reordered = saved.config.clone();
        reordered.targets = vec!["c", "a", "b"].iter().map(|s| s.to_string()).collect();
        let updated = store.save_alias(Some(&saved.id), &reordered).await.unwrap();
        assert_eq!(updated.created_at_ms, saved.created_at_ms);
        assert_eq!(
            store
                .alias(&saved.id)
                .await
                .unwrap()
                .unwrap()
                .config
                .targets,
            reordered.targets
        );
        assert!(store.is_alias_name("MY-ALIAS").await.unwrap());
    }

    #[tokio::test]
    async fn name_namespace_is_shared_with_api_models() {
        let (_directory, store) = store().await;
        let alias = store
            .save_alias(None, &input("route", &["a"]))
            .await
            .unwrap();
        assert!(store
            .save_alias(None, &input("ROUTE", &["b"]))
            .await
            .is_err());

        let model = model(&store, "Upstream").await;
        assert!(store
            .save_alias(None, &input("upstream", &["a"]))
            .await
            .is_err());
        assert!(store
            .save_alias(None, &input(&model.model_hash.to_uppercase(), &["a"]))
            .await
            .is_err());
        assert!(store
            .save_alias(Some(&alias.id), &input("Upstream", &["a"]))
            .await
            .is_err());

        assert!(store
            .save_alias(None, &input("free-name", &["a"]))
            .await
            .is_ok());
    }

    #[tokio::test]
    async fn deleted_aliases_keep_the_name_and_dangling_targets_survive() {
        let (_directory, store) = store().await;
        let model = model(&store, "upstream").await;
        let alias = store
            .save_alias(None, &input("route", &[&model.model_hash]))
            .await
            .unwrap();
        store.delete_model(&model.model_hash).await.unwrap();
        assert_eq!(
            store
                .alias(&alias.id)
                .await
                .unwrap()
                .unwrap()
                .config
                .targets,
            vec![model.model_hash.clone()]
        );

        store.delete_alias(&alias.id).await.unwrap();
        assert!(store.alias(&alias.id).await.unwrap().is_none());
        assert!(!store.is_alias_name("route").await.unwrap());
        assert!(store.alias_by_name("route").await.unwrap().is_none());
        assert!(store.delete_alias(&alias.id).await.is_err());
    }

    #[tokio::test]
    async fn disabled_aliases_may_have_no_targets_but_enabled_ones_may_not() {
        let (_directory, store) = store().await;
        let mut empty = input("empty", &[]);
        empty.enabled = true;
        let saved = store.save_alias(None, &empty).await.unwrap();
        assert!(!saved.config.enabled);
        empty.targets = vec!["a".into()];
        empty.enabled = true;
        assert!(store.save_alias(Some(&saved.id), &empty).await.is_ok());
    }
}
