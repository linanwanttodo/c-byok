//! Well-known ACP agent launch specs (ported from Orca's ACP_LAUNCH_SPECS).
//!
//! Detection is name-probe based: a spec is "installed" when its command
//! resolves on PATH or in one of the agent's install directories. The args and
//! env here are exactly what each CLI needs to speak ACP over stdio.

use std::path::{Path, PathBuf};

pub struct LaunchSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub command: &'static str,
    /// Extra names that also identify this agent on PATH.
    pub aliases: &'static [&'static str],
    pub args: &'static [&'static str],
    pub env: &'static [(&'static str, &'static str)],
    /// Installer directories appended to PATH, `~` and `%VAR%` expanded.
    pub install_dirs: &'static [&'static str],
}

pub const CATALOG: &[LaunchSpec] = &[
    LaunchSpec {
        id: "grok",
        label: "Grok",
        command: "grok",
        aliases: &[],
        args: &["agent", "stdio"],
        env: &[],
        install_dirs: &["$GROK_HOME/bin"],
    },
    LaunchSpec {
        id: "opencode",
        label: "OpenCode",
        command: "opencode",
        aliases: &[],
        args: &["acp"],
        env: &[
            ("OPENCODE_CLIENT", "acp"),
            ("OPENCODE_ENABLE_QUESTION_TOOL", "false"),
        ],
        install_dirs: &["~/.opencode/bin"],
    },
    LaunchSpec {
        id: "opencode2",
        label: "OpenCode 2",
        command: "opencode2",
        aliases: &[],
        args: &["acp"],
        env: &[
            ("OPENCODE_CLIENT", "acp"),
            ("OPENCODE_ENABLE_QUESTION_TOOL", "false"),
        ],
        install_dirs: &["~/.opencode/bin"],
    },
    LaunchSpec {
        id: "omp",
        label: "Oh My Pi",
        command: "omp",
        aliases: &[],
        args: &["acp"],
        env: &[("PI_NO_PTY", "1")],
        install_dirs: &[],
    },
    LaunchSpec {
        id: "antigravity",
        label: "Antigravity",
        command: "agy",
        aliases: &[],
        args: &["acp"],
        env: &[("AGY_CLI_DISABLE_AUTO_UPDATE", "true")],
        install_dirs: &["~/.local/bin"],
    },
    LaunchSpec {
        id: "copilot",
        label: "GitHub Copilot",
        command: "copilot",
        aliases: &[],
        args: &["--acp"],
        env: &[],
        install_dirs: &["~/.local/bin"],
    },
    LaunchSpec {
        id: "kimi",
        label: "Kimi Code",
        command: "kimi",
        aliases: &["kimi-code"],
        args: &["acp"],
        env: &[("KIMI_CODE_NO_AUTO_UPDATE", "1")],
        install_dirs: &["~/.kimi-code/bin"],
    },
    LaunchSpec {
        id: "cursor",
        label: "Cursor",
        command: "cursor-agent",
        aliases: &[],
        args: &["--disable-auto-update", "acp"],
        env: &[],
        install_dirs: &["~/.local/bin"],
    },
    LaunchSpec {
        id: "hermes",
        label: "Hermes",
        command: "hermes",
        aliases: &[],
        args: &["acp"],
        env: &[],
        install_dirs: &["~/.local/bin"],
    },
    LaunchSpec {
        id: "kiro",
        label: "Kiro",
        command: "kiro-cli",
        aliases: &[],
        args: &["acp", "--agent-engine", "v3", "--auth-method", "cli"],
        env: &[],
        install_dirs: &["~/.local/bin"],
    },
    LaunchSpec {
        id: "goose",
        label: "Goose",
        command: "goose",
        aliases: &[],
        args: &["acp"],
        env: &[],
        install_dirs: &["~/.local/bin"],
    },
    LaunchSpec {
        id: "aug",
        label: "Augment",
        command: "auggie",
        aliases: &[],
        args: &["--acp"],
        env: &[],
        install_dirs: &[],
    },
    LaunchSpec {
        id: "kilo",
        label: "Kilo Code",
        command: "kilo",
        aliases: &[],
        args: &["acp"],
        env: &[("KILO_ENABLE_QUESTION_TOOL", "false")],
        install_dirs: &["~/.kilo/bin"],
    },
    LaunchSpec {
        id: "mimo-code",
        label: "MiMo Code",
        command: "mimo",
        aliases: &[],
        args: &["acp"],
        env: &[("MIMOCODE_ENABLE_QUESTION_TOOL", "false")],
        install_dirs: &["~/.mimocode/bin"],
    },
    LaunchSpec {
        id: "droid",
        label: "Droid",
        command: "droid",
        aliases: &[],
        args: &["exec", "--output-format", "acp"],
        env: &[
            ("DROID_DISABLE_AUTO_UPDATE", "true"),
            ("FACTORY_DROID_AUTO_UPDATE_ENABLED", "false"),
        ],
        install_dirs: &["~/.local/bin"],
    },
    LaunchSpec {
        id: "qwen-code",
        label: "Qwen Code",
        command: "qwen",
        aliases: &[],
        args: &["--acp"],
        env: &[],
        install_dirs: &["~/.local/bin"],
    },
    LaunchSpec {
        id: "cline",
        label: "Cline",
        command: "cline",
        aliases: &[],
        args: &["--acp"],
        env: &[("CLINE_SESSION_BACKEND_MODE", "local")],
        install_dirs: &[],
    },
    LaunchSpec {
        id: "devin",
        label: "Devin",
        command: "devin",
        aliases: &[],
        args: &["acp", "--process-model", "in-process"],
        env: &[],
        install_dirs: &["~/.local/bin"],
    },
    LaunchSpec {
        id: "codebuddy",
        label: "CodeBuddy",
        command: "codebuddy",
        aliases: &["cbc"],
        args: &["--acp"],
        env: &[],
        install_dirs: &["~/.local/bin"],
    },
    LaunchSpec {
        id: "dsh",
        label: "DSH",
        command: "dsh",
        aliases: &[],
        args: &["--profile", "acp"],
        env: &[],
        install_dirs: &[],
    },
];

/// PATH plus every catalog agent's installer directory.
pub fn search_path() -> Vec<PathBuf> {
    let mut dirs =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>();
    for spec in CATALOG {
        for dir in spec.install_dirs {
            if let Some(path) = expand_dir(dir) {
                dirs.push(path);
            }
        }
    }
    dirs.sort();
    dirs.dedup();
    dirs
}

/// `~`, `$VAR` and `%VAR%` expansion for install directories.
pub fn expand_dir(raw: &str) -> Option<PathBuf> {
    let home = dirs::home_dir()?;
    let mut value = raw.to_string();
    if let Some(rest) = value.strip_prefix("~/") {
        value = home.join(rest).to_string_lossy().into_owned();
    } else if let Some(name) = value.strip_prefix('$') {
        let (name, suffix) = name.split_at(name.find('/').unwrap_or(name.len()));
        let base = std::env::var(name).ok()?;
        value = format!("{base}{suffix}");
    } else if value.starts_with('%') {
        let end = value[1..].find('%')? + 1;
        let name = &value[1..end];
        let base = std::env::var(name).ok()?;
        value = format!("{base}{}", &value[end + 1..]);
    }
    Some(PathBuf::from(value))
}

/// Resolve an executable by name across PATH and install directories.
pub fn resolve_command(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let direct = Path::new(name);
    if direct.is_absolute() {
        return executable_candidates(name)
            .into_iter()
            .map(PathBuf::from)
            .find(|path| is_executable(path));
    }
    for dir in dirs {
        for candidate in executable_candidates(name) {
            let path = dir.join(candidate);
            if is_executable(&path) {
                return Some(path);
            }
        }
    }
    None
}

#[cfg(windows)]
fn executable_candidates(name: &str) -> Vec<String> {
    let mut names = vec![name.to_string()];
    if Path::new(name).extension().is_none() {
        let pathext =
            std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
        for extension in pathext.split(';').filter(|value| !value.is_empty()) {
            names.push(format!("{name}{}", extension.to_ascii_lowercase()));
        }
    }
    names
}

#[cfg(not(windows))]
fn executable_candidates(name: &str) -> Vec<String> {
    vec![name.to_string()]
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_ids_are_unique() {
        let mut ids: Vec<_> = CATALOG.iter().map(|spec| spec.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), CATALOG.len());
    }

    #[test]
    fn home_expansion_is_absolute() {
        if let Some(dir) = expand_dir("~/.local/bin") {
            assert!(dir.is_absolute(), "{}", dir.display());
        }
    }

    #[test]
    fn every_spec_has_a_command() {
        for spec in CATALOG {
            assert!(!spec.command.is_empty(), "{}", spec.id);
        }
    }
}
