//! Restores `--test-backend-url` routing in Cursor 3.32.
//!
//! Cursor 3.32 stopped forwarding command-line arguments to the renderer, so
//! `environmentService.testBackendUrl` is always undefined and both the model
//! catalog and Agent credentials fall back to the official backend. The patch
//! injects the value into the window creation config and stops the main process
//! from stripping the switch before it parses its arguments.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use serde::Serialize;
use serde_json::Value;

use crate::{Error, Result};

const INJECTED_KEY: &str =
    "\"test-backend-url\":this.environmentMainService.args[\"test-backend-url\"],";
const WINDOW_MARKER: &str =
    "extensionDevelopmentPath:h.extensionDevelopmentPath,isExtensionTestHost:";
// Cursor 3.32.25 renamed the minified filter variable; patch both forms.
const ARGV_FILTERS: [(&str, &str); 2] = [
    (
        "const r=gse.filter(s=>e[s]!==void 0);if(r.length===0||t())return e;",
        "const r=gse.filter(s=>e[s]!==void 0);if(r.length===0||t()||true)return e;",
    ),
    (
        "const r=fse.filter(s=>e[s]!==void 0);if(r.length===0||t())return e;",
        "const r=fse.filter(s=>e[s]!==void 0);if(r.length===0||t()||true)return e;",
    ),
];

fn argv_filter_patched(source: &str) -> bool {
    ARGV_FILTERS
        .iter()
        .any(|(_, patched)| source.contains(patched))
}
const BACKUP_SUFFIX: &str = ".grok-build-byok.bak";

#[derive(Debug, Clone, Serialize)]
pub struct CursorPatchStatus {
    pub supported: bool,
    pub version: Option<String>,
    pub main_js: Option<String>,
    pub applied: bool,
    pub needs_patch: bool,
    pub error: Option<String>,
}

pub fn status() -> CursorPatchStatus {
    let Some(main_js) = main_js_path() else {
        return CursorPatchStatus {
            supported: false,
            version: None,
            main_js: None,
            applied: false,
            needs_patch: false,
            error: Some("Cursor installation not found".into()),
        };
    };
    let version = read_version(main_js.parent().and_then(Path::parent));
    match fs::read_to_string(&main_js) {
        Ok(source) => {
            let applied = source.contains(INJECTED_KEY) && argv_filter_patched(&source);
            let needs_patch = !applied && source.contains(WINDOW_MARKER);
            CursorPatchStatus {
                supported: true,
                version,
                main_js: Some(main_js.display().to_string()),
                applied,
                needs_patch,
                error: None,
            }
        }
        Err(error) => CursorPatchStatus {
            supported: true,
            version,
            main_js: Some(main_js.display().to_string()),
            applied: false,
            needs_patch: false,
            error: Some(format!("cannot read {}: {error}", main_js.display())),
        },
    }
}

pub fn apply() -> Result<CursorPatchStatus> {
    let main_js =
        main_js_path().ok_or_else(|| Error::Config("Cursor installation not found".into()))?;
    let source = fs::read_to_string(&main_js)
        .map_err(|error| Error::Config(format!("cannot read {}: {error}", main_js.display())))?;
    if source.contains(INJECTED_KEY) && argv_filter_patched(&source) {
        return Ok(status());
    }
    if !source.contains(WINDOW_MARKER) {
        return Err(Error::Config(
            "Cursor build does not match the 3.32 window configuration".into(),
        ));
    }
    let patched = patch_source(&source)?;
    let backup = PathBuf::from(format!("{}{BACKUP_SUFFIX}", main_js.display()));
    if !backup.exists() {
        fs::copy(&main_js, &backup).map_err(|error| {
            Error::Config(format!("cannot back up {}: {error}", main_js.display()))
        })?;
    }
    write_atomically(&main_js, &patched)?;
    Ok(status())
}

pub fn unpatch() -> Result<CursorPatchStatus> {
    let Some(main_js) = main_js_path() else {
        return Ok(status());
    };
    let source = fs::read_to_string(&main_js)
        .map_err(|error| Error::Config(format!("cannot read {}: {error}", main_js.display())))?;
    if !source.contains(INJECTED_KEY) {
        return Ok(status());
    }
    let restored = unpatch_source(&source);
    write_atomically(&main_js, &restored)?;
    Ok(status())
}

pub fn apply_elevated() -> Result<CursorPatchStatus> {
    let current = status();
    if !current.supported || current.applied || !current.needs_patch {
        return Ok(current);
    }
    let executable = std::env::current_exe()
        .map_err(|error| Error::Config(format!("cannot resolve current executable: {error}")))?;
    let status_code = elevate(&executable, "--patch-cursor")?;
    let after = status();
    if !after.applied {
        return Err(Error::Config(format!(
            "Cursor patch did not apply (elevated command exited with {status_code})"
        )));
    }
    Ok(after)
}

pub fn unpatch_elevated() -> Result<CursorPatchStatus> {
    let current = status();
    if !current.supported || !current.applied {
        return Ok(current);
    }
    let executable = std::env::current_exe()
        .map_err(|error| Error::Config(format!("cannot resolve current executable: {error}")))?;
    let status_code = elevate(&executable, "--unpatch-cursor")?;
    let after = status();
    if after.applied {
        return Err(Error::Config(format!(
            "Cursor patch was not removed (elevated command exited with {status_code})"
        )));
    }
    Ok(after)
}

fn elevate(executable: &Path, argument: &str) -> Result<i32> {
    #[cfg(target_os = "linux")]
    let mut command = {
        let mut command = Command::new("pkexec");
        command.arg(executable).arg(argument);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let escaped = executable.display().to_string().replace('"', "\\\"");
        let mut command = Command::new("osascript");
        command.args([
            "-e",
            &format!("do shell script \"'{escaped}' {argument}\" with administrator privileges"),
        ]);
        command
    };
    #[cfg(target_os = "windows")]
    let mut command = {
        let escaped = executable.display().to_string().replace('\'', "''");
        let mut command = Command::new("powershell");
        command.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!(
                "Start-Process -FilePath '{escaped}' -ArgumentList '{argument}' -Verb RunAs -Wait"
            ),
        ]);
        command
    };
    let status = command
        .status()
        .map_err(|error| Error::Config(format!("cannot start privilege prompt: {error}")))?;
    Ok(status.code().unwrap_or(-1))
}

fn patch_source(source: &str) -> Result<String> {
    let mut patched = if source.contains(INJECTED_KEY) {
        source.to_owned()
    } else {
        inject_window_argument(source)?
    };
    for (filter, replacement) in ARGV_FILTERS {
        patched = patched.replace(filter, replacement);
    }
    Ok(patched)
}

fn argv_json_path() -> Result<PathBuf> {
    let home = dirs::home_dir()
        .ok_or_else(|| Error::Config("cannot resolve user home directory".into()))?;
    Ok(home.join(".cursor/argv.json"))
}

/// 双击图标启动 Cursor 时没有命令行参数，`test-backend-url` 只能靠 argv.json
/// 持久携带；补丁的 ARGV_FILTER 改动保证该键不会被 VS Code 的过滤器清除。
pub fn write_argv_entry(service_url: &str) -> Result<()> {
    let path = argv_json_path()?;
    let source = fs::read_to_string(&path).unwrap_or_else(|_| "{}".into());
    let mut parsed: Value = json5::from_str(&source)
        .map_err(|error| Error::Config(format!("cannot parse {}: {error}", path.display())))?;
    parsed
        .as_object_mut()
        .ok_or_else(|| Error::Config(format!("{} is not an object", path.display())))?
        .insert("test-backend-url".into(), Value::String(service_url.into()));
    write_atomically(&path, &serde_json::to_string_pretty(&parsed)?)
}

pub fn remove_argv_entry() -> Result<()> {
    let path = argv_json_path()?;
    if !path.exists() {
        return Ok(());
    }
    let mut parsed: Value = json5::from_str(&fs::read_to_string(&path)?)
        .map_err(|error| Error::Config(format!("cannot parse {}: {error}", path.display())))?;
    parsed
        .as_object_mut()
        .ok_or_else(|| Error::Config(format!("{} is not an object", path.display())))?
        .remove("test-backend-url");
    write_atomically(&path, &serde_json::to_string_pretty(&parsed)?)
}

fn inject_window_argument(source: &str) -> Result<String> {
    let prefix = "createInstance(aI,{state:";
    let state = source
        .find(prefix)
        .map(|position| position + prefix.len())
        .or_else(|| {
            let marker = source.find(WINDOW_MARKER)?;
            source[..marker]
                .rfind("{state:")
                .map(|position| position + "{state:".len())
        })
        .ok_or_else(|| Error::Config("Cursor window configuration object not found".into()))?;
    let insert = state
        + source[state..]
            .find(',')
            .ok_or_else(|| Error::Config("Cursor window configuration state not found".into()))?
        + 1;
    let mut patched = String::with_capacity(source.len() + INJECTED_KEY.len());
    patched.push_str(&source[..insert]);
    patched.push_str(INJECTED_KEY);
    patched.push_str(&source[insert..]);
    Ok(patched)
}

fn unpatch_source(source: &str) -> String {
    let mut restored = source.replacen(INJECTED_KEY, "", 1);
    for (filter, patched) in ARGV_FILTERS {
        restored = restored.replace(patched, filter);
    }
    restored
}

fn write_atomically(path: &Path, contents: &str) -> Result<()> {
    let temporary = path.with_extension("js.grok-build-byok.tmp");
    fs::write(&temporary, contents)
        .map_err(|error| Error::Config(format!("cannot write {}: {error}", temporary.display())))?;
    fs::rename(&temporary, path).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        Error::Config(format!("cannot replace {}: {error}", path.display()))
    })
}

pub fn installed_version() -> Option<String> {
    let path = main_js_path()?;
    read_version(path.parent().and_then(Path::parent))
}

fn main_js_path() -> Option<PathBuf> {
    if let Some(root) = std::env::var_os("GROK_BUILD_CURSOR_RESOURCES") {
        let candidate = PathBuf::from(root).join("out/main.js");
        return candidate.exists().then_some(candidate);
    }
    resources_candidates()
        .into_iter()
        .map(|root| root.join("out/main.js"))
        .find(|path| path.exists())
}

fn read_version(resources: Option<&Path>) -> Option<String> {
    let package = resources?.join("package.json");
    let value: serde_json::Value = serde_json::from_str(&fs::read_to_string(package).ok()?).ok()?;
    value.get("version")?.as_str().map(str::to_owned)
}

#[cfg(target_os = "linux")]
fn resources_candidates() -> Vec<PathBuf> {
    [
        "/usr/share/cursor/resources/app",
        "/opt/Cursor/resources/app",
        "/opt/cursor/resources/app",
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect()
}

#[cfg(target_os = "macos")]
fn resources_candidates() -> Vec<PathBuf> {
    vec![PathBuf::from(
        "/Applications/Cursor.app/Contents/Resources/app",
    )]
}

#[cfg(target_os = "windows")]
fn resources_candidates() -> Vec<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|local| {
            vec![
                local.join("Programs/cursor/resources/app"),
                local.join("Programs/Cursor/resources/app"),
            ]
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW_SOURCE: &str = concat!(
        "const T=a=this.instantiationService.createInstance(aI,{state:g,",
        "extensionDevelopmentPath:h.extensionDevelopmentPath,",
        "isExtensionTestHost:!!h.extensionTestsPath,",
        "shadowWindowForWorkspaceId:h.shadowWindowForWorkspaceId,",
        "windowInWindow:e.windowInWindow,isGlassWindow:h.glass===!0});"
    );
    const FILTER_SOURCE: &str = concat!(
        "function hse(e,t,n){const r=fse.filter(s=>e[s]!==void 0);",
        "if(r.length===0||t())return e;const i={...e};return i}"
    );

    #[test]
    fn patches_window_config_and_argv_filter() {
        let source = format!("{WINDOW_SOURCE}{FILTER_SOURCE}");
        let patched = patch_source(&source).unwrap();
        assert!(patched.contains(INJECTED_KEY));
        assert!(argv_filter_patched(&patched));
        assert!(patched.starts_with(
            "const T=a=this.instantiationService.createInstance(aI,{state:g,\"test-backend-url\":"
        ));
    }

    #[test]
    fn patches_the_legacy_filter_variable() {
        let legacy = concat!(
            "function pse(e,t,n){const r=gse.filter(s=>e[s]!==void 0);",
            "if(r.length===0||t())return e;const i={...e};return i}"
        );
        let source = format!("{WINDOW_SOURCE}{legacy}");
        let patched = patch_source(&source).unwrap();
        assert!(argv_filter_patched(&patched));
        assert_eq!(unpatch_source(&patched), source);
    }

    #[test]
    fn unpatch_restores_the_original_source() {
        let source = format!("{WINDOW_SOURCE}{FILTER_SOURCE}");
        let patched = patch_source(&source).unwrap();
        assert_eq!(unpatch_source(&patched), source);
    }

    #[test]
    fn injection_happens_once_per_patch() {
        let source = format!("{WINDOW_SOURCE}{FILTER_SOURCE}");
        let patched = patch_source(&source).unwrap();
        assert_eq!(patched.matches(INJECTED_KEY).count(), 1);
    }

    #[test]
    fn missing_window_marker_is_an_error() {
        assert!(patch_source("console.log(1)").is_err());
    }
}
