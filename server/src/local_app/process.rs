//! Controls the Cursor desktop process before and after an explicit takeover.

use std::time::Duration;

use tokio::{
    process::Command,
    time::{sleep, Instant},
};

use std::path::PathBuf;

use crate::{Error, Result};

#[cfg(target_os = "linux")]
use std::process::Stdio;

const CURSOR_EXIT_TIMEOUT: Duration = Duration::from_secs(10);
const CURSOR_FORCE_EXIT_TIMEOUT: Duration = Duration::from_secs(5);

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
fn hide_console(command: &mut Command) {
    command.creation_flags(CREATE_NO_WINDOW);
}

pub async fn terminate_cursor() -> Result<()> {
    terminate_platform_cursor().await
}

/// Restarts Cursor with `--test-backend-url` so its Agent transport uses the
/// local service. Cursor's extension host does not honor `http.proxy`, and with
/// HTTP/2 disabled it selects `cursorCreds.backendUrl` for Run/Bidi. The launch
/// flag is Cursor's supported override; it keeps the official account and
/// authentication flow intact.
/// Stops Cursor and waits until its process is gone. Callers that need to
/// patch Cursor's persisted state must use this so Cursor cannot overwrite the
/// write from its in-memory applicationUser snapshot.
pub async fn stop_cursor() -> Result<()> {
    terminate_cursor().await?;
    match wait_for_cursor_exit(CURSOR_EXIT_TIMEOUT).await {
        Ok(()) => Ok(()),
        Err(_) => {
            tracing::warn!(
                "Cursor did not exit after the graceful stop timeout; forcing termination"
            );
            terminate_platform_cursor_forcefully().await?;
            wait_for_cursor_exit(CURSOR_FORCE_EXIT_TIMEOUT).await
        }
    }
}

pub async fn launch_cursor_with_backend(backend_url: &str) -> Result<()> {
    launch_platform_cursor(backend_url).await
}

pub async fn cursor_running() -> Result<bool> {
    cursor_running_platform().await
}

/// Returns the installed Cursor version, if it can be read without modifying
/// the installation. Used to detect an updater relaunch, which drops the
/// `--test-backend-url` argument and silently sends Agent runs to the official
/// backend.
pub async fn cursor_version() -> Result<Option<String>> {
    cursor_version_platform().await
}

/// Returns the `--test-backend-url` value of the running Cursor process, if
/// any. Used at startup to refresh a stale local URL after a service-port
/// change without touching Cursor launched for other backends.
pub async fn cursor_backend_override() -> Result<Option<String>> {
    backend_override_platform().await
}

/// Returns whether the running Cursor process carries the expected
/// `MOLTEN_GLASS_BACKEND_URL`. `None` means the platform cannot inspect
/// another process's environment (Windows), so the caller must not force a
/// restart based on this value.
pub async fn cursor_has_molten_backend(expected: &str) -> Result<Option<bool>> {
    molten_backend_platform(expected).await
}

/// Rewrites the desktop launcher so a Cursor started from the dock carries the
/// same backend override as `launch_cursor_with_backend`. Cursor's extension
/// host ignores `http.proxy`; a launcher without the switch sends every Agent
/// run to the official backend, which rejects BYOK model ids as unknown.
pub async fn install_launcher_override(backend_url: &str) -> Result<()> {
    launcher_override_platform(backend_url).await
}

/// Removes the launcher override installed by `install_launcher_override`.
/// Entries not written by this app are left untouched.
pub async fn remove_launcher_override() -> Result<()> {
    launcher_override_remove_platform().await
}

#[cfg(target_os = "linux")]
const LAUNCHER_MARKER: &str = "X-Grok-Build-Byok=true";
#[cfg(target_os = "linux")]
const LAUNCHER_FILES: [&str; 2] = ["cursor.desktop", "cursor-url-handler.desktop"];

#[cfg(target_os = "linux")]
fn launcher_override_dir() -> Result<PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|home| home.join(".local/share"))
        })
        .ok_or_else(|| Error::Config("cannot resolve the user data directory".into()))?;
    Ok(base.join("applications"))
}

#[cfg(target_os = "linux")]
fn rewrite_launcher(source: &str, backend_url: &str) -> Option<String> {
    if !source.lines().any(|line| line == "[Desktop Entry]")
        || !source.lines().any(|line| line.starts_with("Exec="))
    {
        return None;
    }
    let mut output = String::with_capacity(source.len() + 256);
    for line in source.lines() {
        if line == "[Desktop Entry]" {
            output.push_str(line);
            output.push('\n');
            output.push_str(LAUNCHER_MARKER);
            output.push('\n');
            continue;
        }
        if let Some(exec) = line.strip_prefix("Exec=") {
            let (program, args) = exec.split_once(' ').unwrap_or((exec, ""));
            output.push_str("Exec=env MOLTEN_GLASS_BACKEND_URL=");
            output.push_str(backend_url);
            output.push(' ');
            output.push_str(program);
            output.push_str(" --test-backend-url ");
            output.push_str(backend_url);
            if !args.is_empty() {
                output.push(' ');
                output.push_str(args);
            }
            output.push('\n');
            continue;
        }
        output.push_str(line);
        output.push('\n');
    }
    Some(output)
}

#[cfg(target_os = "linux")]
async fn launcher_override_platform(backend_url: &str) -> Result<()> {
    let target_dir = launcher_override_dir()?;
    for name in LAUNCHER_FILES {
        let source_path = PathBuf::from("/usr/share/applications").join(name);
        let Ok(source) = tokio::fs::read_to_string(&source_path).await else {
            continue;
        };
        let Some(rewritten) = rewrite_launcher(&source, backend_url) else {
            continue;
        };
        let target = target_dir.join(name);
        match tokio::fs::read_to_string(&target).await {
            Ok(existing) if !existing.contains(LAUNCHER_MARKER) => continue,
            Ok(existing) if existing == rewritten => continue,
            _ => {}
        }
        tokio::fs::create_dir_all(&target_dir).await?;
        let temporary = target.with_extension("tmp");
        tokio::fs::write(&temporary, rewritten.as_bytes()).await?;
        tokio::fs::rename(&temporary, &target).await?;
        tracing::info!(
            path = %target.display(),
            backend_url,
            "installed Cursor launcher override"
        );
    }
    Ok(())
}

#[cfg(target_os = "linux")]
async fn launcher_override_remove_platform() -> Result<()> {
    let target_dir = launcher_override_dir()?;
    for name in LAUNCHER_FILES {
        let target = target_dir.join(name);
        let Ok(existing) = tokio::fs::read_to_string(&target).await else {
            continue;
        };
        if existing.contains(LAUNCHER_MARKER) {
            tokio::fs::remove_file(&target).await?;
            tracing::info!(path = %target.display(), "removed Cursor launcher override");
        }
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
async fn launcher_override_platform(_backend_url: &str) -> Result<()> {
    Ok(())
}

#[cfg(not(target_os = "linux"))]
async fn launcher_override_remove_platform() -> Result<()> {
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows", test))]
fn version_from_package_json(text: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()?
        .get("version")?
        .as_str()
        .map(str::to_owned)
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
async fn read_package_version(path: PathBuf) -> Option<String> {
    let text = tokio::fs::read_to_string(path).await.ok()?;
    version_from_package_json(&text)
}

#[cfg(target_os = "macos")]
async fn cursor_version_platform() -> Result<Option<String>> {
    if let Ok(output) = Command::new("ps")
        .args(["-axo", "pid=,command="])
        .output()
        .await
    {
        if output.status.success() {
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                let mut parts = line.split_whitespace();
                let _pid = parts.next();
                let Some(executable) = parts.next() else {
                    continue;
                };
                let Some(bundle) = executable.strip_suffix("/Contents/MacOS/Cursor") else {
                    continue;
                };
                if let Some(version) = read_package_version(
                    PathBuf::from(bundle).join("Contents/Resources/app/package.json"),
                )
                .await
                {
                    return Ok(Some(version));
                }
            }
        }
    }
    Ok(read_package_version(PathBuf::from(
        "/Applications/Cursor.app/Contents/Resources/app/package.json",
    ))
    .await)
}

#[cfg(target_os = "linux")]
async fn cursor_version_platform() -> Result<Option<String>> {
    for candidate in [
        "/usr/share/cursor/resources/app/package.json",
        "/opt/Cursor/resources/app/package.json",
        "/opt/cursor/resources/app/package.json",
    ] {
        if let Some(version) = read_package_version(PathBuf::from(candidate)).await {
            return Ok(Some(version));
        }
    }
    if let Ok(output) = Command::new("ps")
        .args(["-axo", "pid=,command="])
        .output()
        .await
    {
        if output.status.success() {
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                let mut parts = line.split_whitespace();
                let _pid = parts.next();
                let Some(executable) = parts.next() else {
                    continue;
                };
                if !(executable.ends_with("/cursor") || executable.ends_with("/Cursor")) {
                    continue;
                }
                let Some(root) = PathBuf::from(executable)
                    .parent()
                    .map(|path| path.to_path_buf())
                else {
                    continue;
                };
                if let Some(version) =
                    read_package_version(root.join("resources/app/package.json")).await
                {
                    return Ok(Some(version));
                }
            }
        }
    }
    Ok(None)
}

#[cfg(target_os = "windows")]
async fn cursor_version_platform() -> Result<Option<String>> {
    let Some(executable) = windows_cursor_executable().filter(|path| path.exists()) else {
        return Ok(None);
    };
    let Some(root) = executable.parent() else {
        return Ok(None);
    };
    Ok(read_package_version(root.join("resources").join("app").join("package.json")).await)
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
async fn cursor_version_platform() -> Result<Option<String>> {
    Ok(None)
}

#[cfg(target_os = "macos")]
async fn molten_backend_platform(expected: &str) -> Result<Option<bool>> {
    let Some(pid) = cursor_pid_platform().await? else {
        return Ok(Some(false));
    };
    let output = Command::new("ps")
        .args(["eww", "-p", &pid.to_string()])
        .output()
        .await?;
    if !output.status.success() {
        return Err(Error::Config(
            "failed to inspect the Cursor environment".into(),
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(Some(
        parse_env_value(&text, "MOLTEN_GLASS_BACKEND_URL").as_deref() == Some(expected),
    ))
}

#[cfg(target_os = "linux")]
async fn molten_backend_platform(expected: &str) -> Result<Option<bool>> {
    let Some(pid) = cursor_pid_platform().await? else {
        return Ok(Some(false));
    };
    let data = tokio::fs::read(format!("/proc/{pid}/environ")).await?;
    let text = String::from_utf8_lossy(&data).replace('\0', " ");
    Ok(Some(
        parse_env_value(&text, "MOLTEN_GLASS_BACKEND_URL").as_deref() == Some(expected),
    ))
}

#[cfg(target_os = "windows")]
async fn molten_backend_platform(_expected: &str) -> Result<Option<bool>> {
    Ok(None)
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
async fn molten_backend_platform(_expected: &str) -> Result<Option<bool>> {
    Ok(None)
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
async fn cursor_pid_platform() -> Result<Option<u32>> {
    for name in ["Cursor", "cursor"] {
        let output = Command::new("pgrep").args(["-x", name]).output().await?;
        if output.status.success() {
            if let Some(pid) = String::from_utf8_lossy(&output.stdout)
                .lines()
                .next()
                .and_then(|line| line.trim().parse().ok())
            {
                return Ok(Some(pid));
            }
        }
    }
    Ok(None)
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn parse_env_value(output: &str, key: &str) -> Option<String> {
    let prefix = format!("{key}=");
    output.split_whitespace().find_map(|part| {
        part.strip_prefix(&prefix)
            .map(|value| value.trim_matches(['"', '\'']).to_owned())
    })
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
async fn backend_override_platform() -> Result<Option<String>> {
    let output = Command::new("ps")
        .args(["-axo", "pid=,command="])
        .output()
        .await?;
    if !output.status.success() {
        return Err(Error::Config(
            "failed to inspect the Cursor command line".into(),
        ));
    }
    Ok(parse_backend_override(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn parse_backend_override(output: &str) -> Option<String> {
    for line in output.lines() {
        let mut parts = line.split_whitespace();
        let Some(_pid) = parts.next() else {
            continue;
        };
        let Some(executable) = parts.next() else {
            continue;
        };
        if !matches!(executable, "Cursor" | "cursor")
            && !executable.ends_with("/Cursor")
            && !executable.ends_with("/cursor")
        {
            continue;
        }
        while let Some(part) = parts.next() {
            if part == "--test-backend-url" {
                return parts
                    .next()
                    .map(|value| value.trim_matches(['"', '\'']).to_owned());
            }
            if let Some(value) = part.strip_prefix("--test-backend-url=") {
                return Some(value.trim_matches(['"', '\'']).to_owned());
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
async fn backend_override_platform() -> Result<Option<String>> {
    // tasklist cannot expose the full command line. The startup reconciler
    // therefore treats Windows as "unknown" and leaves Cursor untouched.
    Ok(None)
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
async fn backend_override_platform() -> Result<Option<String>> {
    Err(Error::Config(format!(
        "inspecting the Cursor command line is unsupported on {}",
        std::env::consts::OS
    )))
}

async fn wait_for_cursor_exit(timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        if !cursor_running_platform().await? {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(Error::Config(
                "Cursor did not exit before the backend restart".into(),
            ));
        }
        sleep(Duration::from_millis(100)).await;
    }
}

#[cfg(target_os = "macos")]
async fn cursor_running_platform() -> Result<bool> {
    process_running("Cursor").await
}

#[cfg(target_os = "linux")]
async fn cursor_running_platform() -> Result<bool> {
    Ok(process_running("cursor").await? || process_running("Cursor").await?)
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
async fn process_running(name: &str) -> Result<bool> {
    let output = Command::new("pgrep").args(["-x", name]).output().await?;
    match output.status.code() {
        Some(0) => {
            for pid in String::from_utf8_lossy(&output.stdout).lines() {
                let Ok(pid) = pid.trim().parse::<u32>() else {
                    continue;
                };
                if pid_is_live(pid).await? {
                    return Ok(true);
                }
            }
            // `pgrep` still reports zombies until their parent reaps them.
            Ok(false)
        }
        Some(1) => Ok(false),
        _ => Err(Error::Config(format!(
            "failed to inspect the {name} process"
        ))),
    }
}

#[cfg(target_os = "linux")]
async fn pid_is_live(pid: u32) -> Result<bool> {
    let stat = match tokio::fs::read_to_string(format!("/proc/{pid}/stat")).await {
        Ok(stat) => stat,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Ok(true),
    };
    let state = stat
        .rsplit_once(')')
        .and_then(|(_, rest)| rest.split_whitespace().next());
    Ok(state != Some("Z"))
}

#[cfg(target_os = "macos")]
async fn pid_is_live(pid: u32) -> Result<bool> {
    let output = Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .await?;
    if !output.status.success() {
        return Ok(false);
    }
    let state = String::from_utf8_lossy(&output.stdout);
    let state = state.trim();
    Ok(!state.is_empty() && !state.starts_with('Z'))
}

#[cfg(target_os = "macos")]
async fn terminate_platform_cursor() -> Result<()> {
    terminate_unix_process("Cursor").await
}

#[cfg(target_os = "linux")]
async fn terminate_platform_cursor() -> Result<()> {
    terminate_unix_process("cursor").await?;
    terminate_unix_process("Cursor").await
}

#[cfg(target_os = "macos")]
async fn terminate_platform_cursor_forcefully() -> Result<()> {
    terminate_unix_process_forcefully("Cursor").await
}

#[cfg(target_os = "linux")]
async fn terminate_platform_cursor_forcefully() -> Result<()> {
    terminate_unix_process_forcefully("cursor").await?;
    terminate_unix_process_forcefully("Cursor").await
}

#[cfg(target_os = "windows")]
async fn terminate_platform_cursor_forcefully() -> Result<()> {
    terminate_platform_cursor().await
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
async fn terminate_unix_process_forcefully(name: &str) -> Result<()> {
    if !process_running(name).await? {
        return Ok(());
    }
    let terminated = Command::new("pkill")
        .args(["-KILL", "-x", name])
        .status()
        .await?;
    if terminated.success() || terminated.code() == Some(1) {
        Ok(())
    } else {
        Err(Error::Config(format!(
            "failed to force-terminate the {name} process"
        )))
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
async fn terminate_unix_process(name: &str) -> Result<()> {
    if !process_running(name).await? {
        return Ok(());
    }
    let terminated = Command::new("pkill").args(["-x", name]).status().await?;
    if terminated.success() || terminated.code() == Some(1) {
        Ok(())
    } else {
        Err(Error::Config(format!(
            "failed to terminate the {name} process"
        )))
    }
}

#[cfg(target_os = "macos")]
async fn launch_platform_cursor(backend_url: &str) -> Result<()> {
    // The glass Settings → Models page runs in a separate molten engine that
    // reads MOLTEN_GLASS_BACKEND_URL instead of --test-backend-url. Point both
    // at the local service so the settings catalog includes BYOK models.
    let molten_backend = format!("MOLTEN_GLASS_BACKEND_URL={backend_url}");
    let status = Command::new("open")
        .args([
            "--env",
            molten_backend.as_str(),
            "-a",
            "Cursor",
            "--args",
            "--test-backend-url",
            backend_url,
        ])
        .status()
        .await?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::Config(format!(
            "failed to launch Cursor with the local backend ({status})"
        )))
    }
}

#[cfg(target_os = "linux")]
async fn launch_platform_cursor(backend_url: &str) -> Result<()> {
    let mut child = Command::new("cursor")
        .env("MOLTEN_GLASS_BACKEND_URL", backend_url)
        .args(["--test-backend-url", backend_url])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| Error::Config(format!("failed to launch Cursor: {error}")))?;
    tokio::spawn(async move {
        let _ = child.wait().await;
    });
    Ok(())
}

#[cfg(target_os = "windows")]
async fn cursor_running_platform() -> Result<bool> {
    let mut list = Command::new("tasklist");
    hide_console(&mut list);
    let processes = list
        .args(["/FI", "IMAGENAME eq Cursor.exe", "/NH", "/FO", "CSV"])
        .output()
        .await?;
    if !processes.status.success() {
        return Err(Error::Config(
            "failed to inspect the Cursor.exe process".into(),
        ));
    }
    Ok(String::from_utf8_lossy(&processes.stdout)
        .to_ascii_lowercase()
        .contains("cursor.exe"))
}

#[cfg(target_os = "windows")]
async fn terminate_platform_cursor() -> Result<()> {
    if !cursor_running_platform().await? {
        return Ok(());
    }
    let mut last_failure = None;
    for attempt in 0..3 {
        let mut kill = Command::new("taskkill");
        hide_console(&mut kill);
        let output = kill
            .args(["/F", "/T", "/IM", "Cursor.exe"])
            .output()
            .await?;
        // taskkill returns non-zero when a child has already exited, when only
        // some instances matched, or when Cursor is elevated. The goal is that
        // no Cursor.exe remains, so re-check instead of trusting the code.
        if taskkill_outcome(output.status.success(), cursor_running_platform().await?)
            == KillOutcome::Done
        {
            return Ok(());
        }
        let detail = describe_process_failure(output.status.code(), &output.stdout, &output.stderr);
        tracing::debug!(
            attempt = attempt + 1,
            %detail,
            "taskkill did not stop Cursor"
        );
        last_failure = Some(detail);
        if attempt < 2 {
            sleep(Duration::from_millis(200)).await;
        }
    }
    Err(Error::Config(match last_failure {
        Some(detail) => format!(
            "failed to terminate the Cursor.exe process ({detail}); close Cursor manually or run Grok Build BYOK with the same privilege level"
        ),
        None => "failed to terminate the Cursor.exe process".into(),
    }))
}

#[cfg(any(target_os = "windows", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KillOutcome {
    Done,
    Retry,
}

/// A non-zero taskkill exit code is not fatal when Cursor is already gone.
/// Races with Cursor's own updater and partial child failures both produce
/// non-zero exits even though the stop succeeded.
#[cfg(any(target_os = "windows", test))]
fn taskkill_outcome(success: bool, still_running: bool) -> KillOutcome {
    if success || !still_running {
        KillOutcome::Done
    } else {
        KillOutcome::Retry
    }
}

#[cfg(any(target_os = "windows", test))]
fn describe_process_failure(exit_code: Option<i32>, stdout: &[u8], stderr: &[u8]) -> String {
    let mut detail = match exit_code {
        Some(code) => format!("taskkill exited with {code}"),
        None => "taskkill was terminated by a signal".to_string(),
    };
    for (label, bytes) in [("stdout", stdout), ("stderr", stderr)] {
        let text = String::from_utf8_lossy(bytes).replace(['\r', '\n'], " ");
        let text = text.trim();
        if !text.is_empty() {
            detail.push_str(&format!(
                "; {label}: {}",
                text.chars().take(300).collect::<String>()
            ));
        }
    }
    detail
}

#[cfg(target_os = "windows")]
async fn launch_platform_cursor(backend_url: &str) -> Result<()> {
    if let Some(executable) = windows_cursor_executable().filter(|path| path.exists()) {
        let mut child = Command::new(executable)
            .env("MOLTEN_GLASS_BACKEND_URL", backend_url)
            .args(["--test-backend-url", backend_url])
            .spawn()
            .map_err(|error| Error::Config(format!("failed to launch Cursor: {error}")))?;
        tokio::spawn(async move {
            let _ = child.wait().await;
        });
        return Ok(());
    }
    let mut command = Command::new("cmd");
    hide_console(&mut command);
    let status = command
        .env("MOLTEN_GLASS_BACKEND_URL", backend_url)
        .args([
            "/C",
            "start",
            "",
            "Cursor.exe",
            "--test-backend-url",
            backend_url,
        ])
        .status()
        .await?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::Config(format!(
            "failed to launch Cursor with the local backend ({status})"
        )))
    }
}

#[cfg(target_os = "windows")]
fn windows_cursor_executable() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|local| local.join("Programs").join("cursor").join("Cursor.exe"))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
async fn cursor_running_platform() -> Result<bool> {
    Err(Error::Config(format!(
        "controlling Cursor is unsupported on {}",
        std::env::consts::OS
    )))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
async fn terminate_platform_cursor() -> Result<()> {
    Err(Error::Config(format!(
        "terminating Cursor is unsupported on {}",
        std::env::consts::OS
    )))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
async fn launch_platform_cursor(_backend_url: &str) -> Result<()> {
    Err(Error::Config(format!(
        "launching Cursor is unsupported on {}",
        std::env::consts::OS
    )))
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::{parse_backend_override, parse_env_value};

    #[test]
    fn parses_test_backend_url_from_ps_output() {
        let output = "\
  123 /Applications/Cursor.app/Contents/MacOS/Cursor --test-backend-url http://127.0.0.1:59112
  124 /Applications/Cursor.app/Contents/Frameworks/Cursor Helper --type=renderer
";
        assert_eq!(
            parse_backend_override(output).as_deref(),
            Some("http://127.0.0.1:59112")
        );
    }

    #[test]
    fn parses_equals_form_and_ignores_unmanaged_processes() {
        let output = "\
  42 /usr/bin/cursor --test-backend-url=http://127.0.0.1:6000
  43 /usr/bin/other-app --test-backend-url http://127.0.0.1:7000
";
        assert_eq!(
            parse_backend_override(output).as_deref(),
            Some("http://127.0.0.1:6000")
        );
        assert_eq!(parse_backend_override("  44 /usr/bin/Cursor\n"), None);
    }

    #[test]
    fn parses_molten_backend_from_process_environment() {
        let output = "PID COMMAND MOLTEN_GLASS_BACKEND_URL=http://127.0.0.1:59112 OTHER=1";
        assert_eq!(
            parse_env_value(output, "MOLTEN_GLASS_BACKEND_URL").as_deref(),
            Some("http://127.0.0.1:59112")
        );
        assert_eq!(
            parse_env_value("PID COMMAND OTHER=1", "MOLTEN_GLASS_BACKEND_URL"),
            None
        );
    }
}

#[cfg(test)]
mod version_tests {
    use super::version_from_package_json;

    #[test]
    fn reads_version_from_cursor_package_json() {
        assert_eq!(
            version_from_package_json(r#"{"version":"3.31.15"}"#).as_deref(),
            Some("3.31.15")
        );
        assert_eq!(version_from_package_json("{}"), None);
        assert_eq!(version_from_package_json("not json"), None);
    }
}

#[cfg(test)]
mod process_failure_tests {
    use super::{describe_process_failure, taskkill_outcome, KillOutcome};

    #[test]
    fn taskkill_exit_code_does_not_override_the_process_state() {
        assert_eq!(taskkill_outcome(false, false), KillOutcome::Done);
        assert_eq!(taskkill_outcome(false, true), KillOutcome::Retry);
        assert_eq!(taskkill_outcome(true, false), KillOutcome::Done);
        assert_eq!(taskkill_outcome(true, true), KillOutcome::Done);
    }

    #[test]
    fn taskkill_failure_detail_keeps_exit_code_and_reason() {
        let detail = describe_process_failure(
            Some(128),
            b"",
            b"ERROR: The process \"Cursor.exe\" not found.\r\n",
        );
        assert!(detail.contains("128"));
        assert!(detail.contains("not found"));
        assert!(!detail.contains('\n'));
    }
}

#[cfg(all(test, target_os = "linux"))]
mod launcher_tests {
    use super::rewrite_launcher;

    const ENTRY: &str = "[Desktop Entry]\nName=Grok Build\nExec=/usr/share/cursor/cursor %F\nType=Application\n\n[Desktop Action new-empty-window]\nExec=/usr/share/cursor/cursor --new-window %F\n";

    #[test]
    fn launcher_override_adds_the_backend_switch_to_every_exec_line() {
        let rewritten = rewrite_launcher(ENTRY, "http://127.0.0.1:13293").unwrap();
        assert!(rewritten.contains("X-Grok-Build-Byok=true"));
        assert!(rewritten.contains(
            "Exec=env MOLTEN_GLASS_BACKEND_URL=http://127.0.0.1:13293 /usr/share/cursor/cursor --test-backend-url http://127.0.0.1:13293 %F"
        ));
        assert!(rewritten.contains(
            "Exec=env MOLTEN_GLASS_BACKEND_URL=http://127.0.0.1:13293 /usr/share/cursor/cursor --test-backend-url http://127.0.0.1:13293 --new-window %F"
        ));
        assert!(rewritten.contains("Name=Grok Build"));
    }

    #[test]
    fn launcher_override_ignores_entries_without_exec() {
        assert!(rewrite_launcher("[Desktop Entry]\nName=Empty\n", "http://127.0.0.1:1").is_none());
        assert!(
            rewrite_launcher("Name=No section\nExec=cursor %F\n", "http://127.0.0.1:1").is_none()
        );
    }
}
