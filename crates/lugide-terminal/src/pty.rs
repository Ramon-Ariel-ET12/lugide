//! PTY session management using `portable-pty`, with dedicated reader, writer,
//! and child-waiter threads so UI calls never block on PTY I/O.

use crate::screen::TerminalScreen;
use crate::{SessionId, TerminalError, TerminalSpawnOptions};
use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtySize};
use std::io::{Read, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Debug)]
pub(crate) enum ThreadMessage {
    Output(SessionId, Vec<u8>),
    Exit(SessionId, Option<i32>),
}

pub(crate) struct Session {
    master: Box<dyn MasterPty + Send>,
    writer_tx: Option<mpsc::Sender<Vec<u8>>>,
    kill_tx: Option<mpsc::Sender<()>>,
    screen: TerminalScreen,
    exited: bool,
}

impl Session {
    pub(crate) fn spawn(
        id: SessionId,
        opts: TerminalSpawnOptions,
        event_tx: mpsc::Sender<ThreadMessage>,
    ) -> Result<Self, TerminalError> {
        let rows = opts.rows.max(1);
        let cols = opts.cols.max(1);

        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|err| TerminalError::Spawn(err.to_string()))?;

        let mut command = CommandBuilder::new(&opts.program);
        command.args(&opts.args);
        if !opts.cwd.as_os_str().is_empty() {
            command.cwd(&opts.cwd);
        }
        for (key, value) in &opts.env {
            command.env(key, value);
        }
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");

        let mut child = pair
            .slave
            .spawn_command(command)
            .map_err(|err| TerminalError::Spawn(err.to_string()))?;
        drop(pair.slave);
        let master = pair.master;

        let reader = match master.try_clone_reader() {
            Ok(reader) => reader,
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(TerminalError::Spawn(err.to_string()));
            }
        };
        let writer = match master.take_writer() {
            Ok(writer) => writer,
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(TerminalError::Spawn(err.to_string()));
            }
        };

        let (writer_tx, writer_rx) = mpsc::channel::<Vec<u8>>();
        let (kill_tx, kill_rx) = mpsc::channel::<()>();

        let event_tx_reader = event_tx.clone();
        let reader_thread = std::thread::Builder::new()
            .name(format!("lugide-term-{id}-reader"))
            .spawn(move || {
                let mut reader = reader;
                let mut buf = [0u8; 8192];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            let Some(chunk) = buf.get(..n) else {
                                break;
                            };
                            if event_tx_reader
                                .send(ThreadMessage::Output(id, chunk.to_vec()))
                                .is_err()
                            {
                                break;
                            }
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
            });
        let reader_thread = match reader_thread {
            Ok(handle) => handle,
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(TerminalError::Spawn(format!(
                    "failed to spawn reader thread: {err}"
                )));
            }
        };

        let writer_thread = std::thread::Builder::new()
            .name(format!("lugide-term-{id}-writer"))
            .spawn(move || {
                let mut writer = writer;
                for bytes in writer_rx {
                    let mut remaining = bytes.as_slice();
                    let mut failed = false;
                    while !remaining.is_empty() {
                        match writer.write(remaining) {
                            Ok(0) => {
                                failed = true;
                                break;
                            }
                            Ok(written) if written <= remaining.len() => {
                                remaining = &remaining[written..];
                            }
                            Ok(_) => {
                                failed = true;
                                break;
                            }
                            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                            Err(_) => {
                                failed = true;
                                break;
                            }
                        }
                    }
                    if failed {
                        break;
                    }
                    let _ = writer.flush();
                }
            });
        if let Err(err) = writer_thread {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader_thread;
            return Err(TerminalError::Spawn(format!(
                "failed to spawn writer thread: {err}"
            )));
        }

        let event_tx_waiter = event_tx.clone();
        let mut killer = child.clone_killer();
        let waiter_thread = std::thread::Builder::new()
            .name(format!("lugide-term-{id}-waiter"))
            .spawn(move || {
                let mut child = child;
                let pid = child.process_id();
                let mut kill_sent_at: Option<Instant> = None;
                let mut force_sent = false;
                let code;
                loop {
                    match child.try_wait() {
                        Ok(Some(status)) => {
                            code = if status.signal().is_none() {
                                i32::try_from(status.exit_code()).ok()
                            } else {
                                None
                            };
                            break;
                        }
                        Ok(None) => {}
                        Err(_) => {
                            code = None;
                            break;
                        }
                    }
                    if kill_sent_at.is_none() {
                        if kill_rx.try_recv().is_ok() {
                            let _ = child.kill();
                            kill_sent_at = Some(Instant::now());
                        }
                    } else if !force_sent
                        && kill_sent_at.is_some_and(|t| t.elapsed() >= Duration::from_millis(300))
                    {
                        force_sent = true;
                        if let Some(pid) = pid {
                            // SAFETY: the child has not been reaped (try_wait
                            // returned None above), so its PID still belongs
                            // to this process and SIGKILL is a valid signal.
                            unsafe {
                                libc::kill(pid as i32, libc::SIGKILL);
                            }
                        }
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                let _ = event_tx_waiter.send(ThreadMessage::Exit(id, code));
            });
        if let Err(err) = waiter_thread {
            let _ = killer.kill();
            let _ = reader_thread;
            return Err(TerminalError::Spawn(format!(
                "failed to spawn waiter thread: {err}"
            )));
        }

        Ok(Self {
            master,
            writer_tx: Some(writer_tx),
            kill_tx: Some(kill_tx),
            screen: TerminalScreen::new(rows, cols),
            exited: false,
        })
    }

    pub(crate) fn write_bytes(&self, bytes: &[u8]) -> Result<(), TerminalError> {
        if bytes.is_empty() {
            return Ok(());
        }
        let Some(writer_tx) = &self.writer_tx else {
            return Err(TerminalError::Io("terminal writer closed".to_string()));
        };
        writer_tx
            .send(bytes.to_vec())
            .map_err(|_| TerminalError::Io("terminal writer closed".to_string()))
    }

    pub(crate) fn write_raw(&self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if let Some(writer_tx) = &self.writer_tx {
            let _ = writer_tx.send(bytes.to_vec());
        }
    }

    pub(crate) fn resize(&mut self, cols: u16, rows: u16) -> Result<(), TerminalError> {
        let cols = cols.max(1);
        let rows = rows.max(1);
        self.master
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|err| TerminalError::Io(err.to_string()))?;
        self.screen.set_size(cols, rows);
        Ok(())
    }

    pub(crate) fn kill(&mut self) {
        if !self.exited {
            if let Some(kill_tx) = self.kill_tx.take() {
                let _ = kill_tx.send(());
            }
        }
        self.writer_tx = None;
    }

    pub(crate) fn screen(&self) -> &TerminalScreen {
        &self.screen
    }

    pub(crate) fn screen_mut(&mut self) -> &mut TerminalScreen {
        &mut self.screen
    }

    pub(crate) fn is_exited(&self) -> bool {
        self.exited
    }

    pub(crate) fn mark_exited(&mut self) {
        self.exited = true;
    }
}
