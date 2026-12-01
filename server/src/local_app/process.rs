//! Terminates the Cursor desktop process before an explicit takeover.

use tokio::process::Command;

use crate::{Error, Result};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
fn hide_console(command: &mut Command) {
    command.creation_flags(CREATE_NO_WINDOW);
}

pub async fn terminate_cursor() -> Result<()> {
    terminate_platform_cursor().await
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

#[cfg(any(target_os = "macos", target_os = "linux"))]
async fn terminate_unix_process(name: &str) -> Result<()> {
    let running = Command::new("pgrep").args(["-x", name]).status().await?;
    if !running.success() {
        return match running.code() {
            Some(1) => Ok(()),
            _ => Err(Error::Config(format!(
                "failed to inspect the {name} process"
            ))),
        };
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
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
    }
    Err(Error::Config(match last_failure {
        Some(detail) => format!(
            "failed to terminate the Cursor.exe process ({detail}); close Cursor manually or run Cursor BYOK with the same privilege level"
        ),
        None => "failed to terminate the Cursor.exe process".into(),
    }))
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

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
async fn terminate_platform_cursor() -> Result<()> {
    Err(Error::Config(format!(
        "terminating Cursor is unsupported on {}",
        std::env::consts::OS
    )))
}

#[cfg(test)]
mod process_failure_tests {
    use super::{describe_process_failure, taskkill_outcome, KillOutcome};

    #[test]
    fn taskkill_exit_code_does_not_override_the_process_state() {
        assert_eq!(taskkill_outcome(false, false), KillOutcome::Done);
        assert_eq!(taskkill_outcome(false, true), KillOutcome::Retry);
        assert_eq!(taskkill_outcome(true, true), KillOutcome::Done);
    }

    #[test]
    fn process_failure_detail_reports_code_and_output() {
        let detail = describe_process_failure(Some(128), b"partial\r\n", b"denied\n");
        assert!(detail.contains("128"));
        assert!(detail.contains("partial"));
        assert!(detail.contains("denied"));
    }
}
