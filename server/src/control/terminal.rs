//! 手机端终端：在桌面端开一个 PTY，输出按十六进制帧推给手机。
//!
//! 终端只属于打开它的那条 WebSocket 连接；连接断开即结束进程。

use std::io::{Read, Write};

use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};

use crate::{Error, Result};

pub struct Terminal {
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
}

impl Terminal {
    pub fn open(
        id: u64,
        cols: u16,
        rows: u16,
        output: tokio::sync::mpsc::Sender<String>,
    ) -> Result<Self> {
        let system = native_pty_system();
        let pair = system
            .openpty(PtySize {
                rows: rows.max(4),
                cols: cols.max(20),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|error| Error::Config(format!("终端创建失败: {error}")))?;
        let mut command = CommandBuilder::new(default_shell());
        command.env("TERM", "xterm-256color");
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|error| Error::Config(format!("终端启动失败: {error}")))?;
        drop(pair.slave);
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|error| Error::Config(format!("终端读取失败: {error}")))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|error| Error::Config(format!("终端写入失败: {error}")))?;

        std::thread::spawn(move || {
            let mut buffer = [0_u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => {
                        let frame = output_frame(id, &buffer[..read]);
                        if output.blocking_send(frame).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = output.blocking_send(format!(
                "{{\"type\":\"terminal_exit\",\"data\":{{\"terminal_id\":{id}}}}}"
            ));
        });

        Ok(Self {
            writer,
            master: pair.master,
            child,
        })
    }

    pub fn write(&mut self, data: &str) -> Result<()> {
        self.writer
            .write_all(data.as_bytes())
            .and_then(|()| self.writer.flush())
            .map_err(|error| Error::Config(format!("终端写入失败: {error}")))
    }

    pub fn resize(&mut self, cols: u16, rows: u16) -> Result<()> {
        self.master
            .resize(PtySize {
                rows: rows.max(4),
                cols: cols.max(20),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|error| Error::Config(format!("终端尺寸调整失败: {error}")))
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

fn output_frame(id: u64, bytes: &[u8]) -> String {
    format!(
        "{{\"type\":\"terminal_output\",\"data\":{{\"terminal_id\":{id},\"data\":\"{}\"}}}}",
        hex::encode(bytes)
    )
}

fn default_shell() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|shell| !shell.trim().is_empty())
        .unwrap_or_else(|| {
            if cfg!(windows) {
                "powershell.exe".into()
            } else {
                "/bin/sh".into()
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_frames_are_hex_and_escaped() {
        let frame = output_frame(3, b"hi\x1b");
        assert_eq!(
            frame,
            "{\"type\":\"terminal_output\",\"data\":{\"terminal_id\":3,\"data\":\"68691b\"}}"
        );
    }

    #[test]
    fn default_shell_falls_back_to_sh() {
        assert!(!default_shell().is_empty());
    }
}
