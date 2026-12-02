//! Pre-installs bundled host-driven plugins into the user's installed directory.
use std::path::Path;

use super::definition::write_if_changed;
use crate::Result;

/// The system-prompt plugin has no provider: the host injects the prompt while
/// compiling a run. Ported from magpie's system-prompt middleware:
/// <https://github.com/magpie-community/plugins/tree/main/packages/system-prompt>
const SYSTEM_PROMPT: &[(&str, &str)] = &[
    (
        "plugin.json",
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/plugins/build-in/system-prompt/plugin.json"
        )),
    ),
    (
        "main.ts",
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/plugins/build-in/system-prompt/main.ts"
        )),
    ),
    (
        "icon.svg",
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/plugins/build-in/system-prompt/icon.svg"
        )),
    ),
    (
        "README.md",
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/plugins/build-in/system-prompt/README.md"
        )),
    ),
];

const VERSION_KEEPER: &[(&str, &str)] = &[
    (
        "plugin.json",
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/plugins/build-in/version-keeper/plugin.json"
        )),
    ),
    (
        "main.ts",
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/plugins/build-in/version-keeper/main.ts"
        )),
    ),
    (
        "icon.svg",
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/plugins/build-in/version-keeper/icon.svg"
        )),
    ),
    (
        "README.md",
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/plugins/build-in/version-keeper/README.md"
        )),
    ),
];

const PLUGINS: &[(&str, &[(&str, &str)])] = &[
    ("system-prompt", SYSTEM_PROMPT),
    ("version-keeper", VERSION_KEEPER),
];

/// Built-in plugin ids and directory names are reserved from user installs.
pub(super) fn is_reserved_plugin(plugin_id: &str) -> bool {
    PLUGINS.iter().any(|(directory, files)| {
        *directory == plugin_id || plugin_id_of(files).as_deref() == Some(plugin_id)
    })
}

fn plugin_id_of(files: &[(&str, &str)]) -> Option<String> {
    let manifest = files.iter().find(|(name, _)| *name == "plugin.json")?.1;
    let value: serde_json::Value = serde_json::from_str(manifest).ok()?;
    value.get("id")?.as_str().map(str::to_owned)
}

/// Installs bundled plugins into the installed directory. The manifest version
/// is the cache key: an unchanged version writes nothing; a changed version
/// synchronizes the whole directory and prunes stale files.
pub(super) fn install(installed: &Path) -> Result<()> {
    for (name, files) in PLUGINS {
        let directory = installed.join(name);
        if disk_version(&directory) == Some(embedded_version(files)?) {
            continue;
        }
        write_plugin(&directory, files)?;
    }
    Ok(())
}

fn embedded_version(files: &[(&str, &str)]) -> Result<String> {
    let manifest = files
        .iter()
        .find(|(name, _)| *name == "plugin.json")
        .map(|(_, content)| *content)
        .expect("built-in plugin bundles plugin.json");
    let value: serde_json::Value = serde_json::from_str(manifest)?;
    value
        .get("version")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| crate::Error::Config("built-in plugin manifest requires version".into()))
}

fn disk_version(directory: &Path) -> Option<String> {
    let manifest = std::fs::read_to_string(directory.join("plugin.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&manifest).ok()?;
    Some(value.get("version")?.as_str()?.to_owned())
}

fn write_plugin(directory: &Path, files: &[(&str, &str)]) -> Result<()> {
    for (relative, content) in files {
        let path = directory.join(relative);
        let parent = path.parent().expect("plugin file path has a parent");
        std::fs::create_dir_all(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))?;
        }
        write_if_changed(&path, content)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        }
    }
    prune_unknown_files(directory, directory, files)?;
    Ok(())
}

/// Removes files and empty directories that are not in the embedded bundle.
fn prune_unknown_files(root: &Path, directory: &Path, files: &[(&str, &str)]) -> Result<()> {
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            prune_unknown_files(root, &path, files)?;
            if std::fs::read_dir(&path)?.next().is_none() {
                std::fs::remove_dir(&path)?;
            }
            continue;
        }
        let known = files
            .iter()
            .any(|(relative, _)| root.join(relative) == path);
        if !known {
            std::fs::remove_file(&path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_is_version_gated_and_syncs_on_version_change() {
        let root = tempfile::tempdir().unwrap();
        let plugin = root.path().join("system-prompt");

        install(root.path()).unwrap();
        assert!(plugin.join("plugin.json").is_file());
        assert!(plugin.join("main.ts").is_file());
        assert!(plugin.join("icon.svg").is_file());

        // Same version: local edits and extra files stay untouched.
        std::fs::write(plugin.join("main.ts"), "edited").unwrap();
        std::fs::write(plugin.join("stale.ts"), "extra").unwrap();
        install(root.path()).unwrap();
        assert_eq!(
            std::fs::read_to_string(plugin.join("main.ts")).unwrap(),
            "edited"
        );
        assert!(plugin.join("stale.ts").is_file());

        // Version change: the bundle is rewritten and unknown files pruned.
        std::fs::write(
            plugin.join("plugin.json"),
            r#"{"apiVersion":1,"id":"system-prompt","name":"System Prompt","version":"0.0.1","icon":"icon.svg","entry":"main.ts"}"#,
        )
        .unwrap();
        install(root.path()).unwrap();
        assert_ne!(
            std::fs::read_to_string(plugin.join("main.ts")).unwrap(),
            "edited"
        );
        assert!(!plugin.join("stale.ts").exists());
    }
}
