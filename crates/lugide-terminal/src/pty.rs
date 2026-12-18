//! PTY session management using `portable-pty`, with dedicated reader, writer,
//! and child-waiter threads so UI calls never block on PTY I/O.

use crate::screen::TerminalScreen;
use crate::{
    SessionId, TerminalError, TerminalGeometry, TerminalSpawnOptions, MAX_PENDING_INPUT_BYTES,
    MAX_PENDING_OUTPUT_BYTES,
};
use portable_pty::{native_pty_system, Child, CommandBuilder, ExitStatus, MasterPty, PtySize};
use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const READ_BUFFER_BYTES: usize = 16 * 1024;
const MAX_OUTPUT_CHUNK_BYTES: usize = 16 * 1024;
const KILL_GRACE: Duration = Duration::from_millis(300);
const WAIT_POLL_INTERVAL: Duration = Duration::from_millis(10);
const READER_DRAIN_GRACE: Duration = Duration::from_millis(100);
const SHUTDOWN_WAIT_TIMEOUT: Duration = Duration::from_millis(1000);
const SHUTDOWN_JOIN_TIMEOUT: Duration = Duration::from_millis(400);

const STALE_TERMINAL_ENV: &[&str] = &[
    "TMUX",
    "TMUX_PANE",
    "TMUX_PLUGIN_MANAGER_PATH",
    "KITTY_WINDOW_ID",
    "KITTY_PID",
    "KITTY_LISTEN_ON",
    "KITTY_INSTALLATION_DIR",
    "TERM_PROGRAM",
    "TERM_PROGRAM_VERSION",
    "TERM_SESSION_ID",
    "LC_TERMINAL",
    "LC_TERMINAL_VERSION",
    "ITERM_SESSION_ID",
    "ITERM_PROFILE",
    "WEZTERM_EXECUTABLE",
    "WEZTERM_PANE",
    "WEZTERM_UNIX_SOCKET",
    "WT_SESSION",
    "WT_PROFILE_ID",
    "GHOSTTY_RESOURCES_DIR",
    "GHOSTTY_BIN_DIR",
    "ALACRITTY_SOCKET",
    "ALACRITTY_WINDOW_ID",
    "KONSOLE_VERSION",
    "GNOME_TERMINAL_SCREEN",
    "GNOME_TERMINAL_SERVICE",
    "DEBUG_TERM",
    "VTE_VERSION",
    "STY",
    "WINDOW",
    "GHOSTTY_SHELL_FEATURES",
    "WEZTERM_PANE",
];

struct OutputState {
    chunks: VecDeque<Vec<u8>>,
    bytes: usize,
    closed: bool,
    reader_done: bool,
    exit_status: Option<Option<i32>>,
    exit_reported: bool,
}

struct OutputQueue {
    state: Mutex<OutputState>,
    cv: Condvar,
}

impl OutputQueue {
    fn new() -> Self {
        Self {
            state: Mutex::new(OutputState {
                chunks: VecDeque::new(),
                bytes: 0,
                closed: false,
                reader_done: false,
                exit_status: None,
                exit_reported: false,
            }),
            cv: Condvar::new(),
        }
    }

    fn push(&self, chunk: Vec<u8>) -> bool {
        if chunk.is_empty() {
            return true;
        }
        let mut state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        while !state.closed
            && state.bytes > 0
            && state.bytes.saturating_add(chunk.len()) > MAX_PENDING_OUTPUT_BYTES
        {
            state = match self.cv.wait(state) {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
        }
        if state.closed {
            return false;
        }

        let coalesced = if let Some(last) = state.chunks.back_mut() {
            if last.len().saturating_add(chunk.len()) <= MAX_OUTPUT_CHUNK_BYTES {
                last.extend_from_slice(&chunk);
                true
            } else {
                false
            }
        } else {
            false
        };
        if coalesced {
            state.bytes = state.bytes.saturating_add(chunk.len());
            return true;
        }

        state.bytes = state.bytes.saturating_add(chunk.len());
        state.chunks.push_back(chunk);
        true
    }

    fn drain(&self, max_bytes: usize, max_chunks: usize) -> (Vec<Vec<u8>>, usize, usize) {
        let mut out = Vec::new();
        if max_bytes == 0 || max_chunks == 0 {
            return (out, 0, 0);
        }
        let mut state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let mut bytes = 0usize;
        while out.len() < max_chunks && bytes < max_bytes {
            let Some(front_len) = state.chunks.front().map(Vec::len) else {
                break;
            };
            if front_len == 0 {
                let _ = state.chunks.pop_front();
                continue;
            }
            let budget = max_bytes - bytes;
            if front_len <= budget {
                let Some(chunk) = state.chunks.pop_front() else {
                    break;
                };
                bytes += chunk.len();
                state.bytes = state.bytes.saturating_sub(chunk.len());
                out.push(chunk);
            } else {
                let take = budget;
                let chunk = {
                    let Some(front) = state.chunks.front_mut() else {
                        break;
                    };
                    let taken: Vec<u8> = front.drain(..take).collect();
                    if front.is_empty() {
                        let _ = state.chunks.pop_front();
                    }
                    taken
                };
                bytes += chunk.len();
                state.bytes = state.bytes.saturating_sub(chunk.len());
                out.push(chunk);
            }
        }
        if bytes > 0 {
            self.cv.notify_all();
        }
        let count = out.len();
        (out, bytes, count)
    }

    fn mark_reader_done(&self) {
        let mut state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        state.reader_done = true;
        self.cv.notify_all();
    }

    fn wait_reader_done(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        loop {
            if state.reader_done || state.closed {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let remaining = deadline.saturating_duration_since(now);
            let (guard, _) = match self.cv.wait_timeout(state, remaining) {
                Ok(result) => result,
                Err(poisoned) => poisoned.into_inner(),
            };
            state = guard;
        }
    }

    fn set_exit(&self, code: Option<i32>) {
        let mut state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if state.exit_status.is_none() {
            state.exit_status = Some(code);
        }
        self.cv.notify_all();
    }

    fn take_ready_exit(&self) -> Option<Option<i32>> {
        let mut state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if !state.exit_reported && state.exit_status.is_some() && state.chunks.is_empty() {
            state.exit_reported = true;
            state.exit_status
        } else {
            None
        }
    }

    fn has_pending(&self) -> bool {
        let state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        !state.chunks.is_empty() || (state.exit_status.is_some() && !state.exit_reported)
    }

    fn has_exited(&self) -> bool {
        let state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        state.exit_status.is_some()
    }

    fn close(&self) {
        let mut state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        state.closed = true;
        state.chunks.clear();
        state.bytes = 0;
        self.cv.notify_all();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PushError {
    Closed,
    Backpressure,
}

struct InputState {
    pending: VecDeque<Vec<u8>>,
    pending_bytes: usize,
    closed: bool,
    failed: bool,
}

struct InputQueue {
    state: Mutex<InputState>,
    cv: Condvar,
}

impl InputQueue {
    fn new() -> Self {
        Self {
            state: Mutex::new(InputState {
                pending: VecDeque::new(),
                pending_bytes: 0,
                closed: false,
                failed: false,
            }),
            cv: Condvar::new(),
        }
    }

    fn push(&self, bytes: &[u8]) -> Result<(), PushError> {
        if bytes.is_empty() {
            return Ok(());
        }
        let mut state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if state.closed || state.failed {
            return Err(PushError::Closed);
        }
        if state.pending_bytes.saturating_add(bytes.len()) > MAX_PENDING_INPUT_BYTES {
            return Err(PushError::Backpressure);
        }
        state.pending.push_back(bytes.to_vec());
        state.pending_bytes = state.pending_bytes.saturating_add(bytes.len());
        self.cv.notify_one();
        Ok(())
    }

    fn take_chunks(&self) -> Option<Vec<Vec<u8>>> {
        let mut state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        loop {
            if !state.pending.is_empty() {
                let chunks: Vec<Vec<u8>> = state.pending.drain(..).collect();
                state.pending_bytes = 0;
                self.cv.notify_all();
                return Some(chunks);
            }
            if state.closed || state.failed {
                return None;
            }
            state = match self.cv.wait(state) {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
        }
    }

    fn close(&self) {
        let mut state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        state.closed = true;
        state.pending.clear();
        state.pending_bytes = 0;
        self.cv.notify_all();
    }

    fn fail(&self) {
        let mut state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        state.failed = true;
        state.pending.clear();
        state.pending_bytes = 0;
        self.cv.notify_all();
    }
}

struct ControlState {
    kill_requested: bool,
    done: bool,
}

struct ProcessControl {
    state: Mutex<ControlState>,
    cv: Condvar,
}

impl ProcessControl {
    fn new() -> Self {
        Self {
            state: Mutex::new(ControlState {
                kill_requested: false,
                done: false,
            }),
            cv: Condvar::new(),
        }
    }

    fn request_kill(&self) {
        let mut state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        state.kill_requested = true;
        self.cv.notify_all();
    }

    fn kill_requested(&self) -> bool {
        let state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        state.kill_requested
    }

    fn mark_done(&self) {
        let mut state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        state.done = true;
        self.cv.notify_all();
    }

    fn wait_done(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        loop {
            if state.done {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let remaining = deadline.saturating_duration_since(now);
            let (guard, _) = match self.cv.wait_timeout(state, remaining) {
                Ok(result) => result,
                Err(poisoned) => poisoned.into_inner(),
            };
            state = guard;
        }
    }
}

struct Completion {
    done: Mutex<bool>,
    cv: Condvar,
}

impl Completion {
    fn new() -> Self {
        Self {
            done: Mutex::new(false),
            cv: Condvar::new(),
        }
    }

    fn signal(&self) {
        let mut done = match self.done.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        *done = true;
        self.cv.notify_all();
    }

    fn wait(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut done = match self.done.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        loop {
            if *done {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let remaining = deadline.saturating_duration_since(now);
            let (guard, _) = match self.cv.wait_timeout(done, remaining) {
                Ok(result) => result,
                Err(poisoned) => poisoned.into_inner(),
            };
            done = guard;
        }
    }
}

struct CompletionGuard(Arc<Completion>);

impl CompletionGuard {
    fn new(completion: Arc<Completion>) -> Self {
        Self(completion)
    }
}

impl Drop for CompletionGuard {
    fn drop(&mut self) {
        self.0.signal();
    }
}

enum KillPhase {
    Hup { at: Instant },
    Kill,
}

pub(crate) struct Session {
    master: Box<dyn MasterPty + Send>,
    output: Arc<OutputQueue>,
    input: Arc<InputQueue>,
    control: Arc<ProcessControl>,
    reader_done: Arc<Completion>,
    writer_done: Arc<Completion>,
    waiter_done: Arc<Completion>,
    reader_handle: Option<JoinHandle<()>>,
    writer_handle: Option<JoinHandle<()>>,
    waiter_handle: Option<JoinHandle<()>>,
    screen: TerminalScreen,
    geometry: TerminalGeometry,
    pid: Option<u32>,
    shutdown_started: bool,
    shutdown_finished: bool,
}

impl Session {
    pub(crate) fn spawn(id: SessionId, opts: TerminalSpawnOptions) -> Result<Self, TerminalError> {
        let TerminalSpawnOptions {
            program,
            args,
            cwd,
            geometry,
            env,
        } = opts;
        let geometry = normalize_geometry(geometry);
        let rows = geometry.rows;
        let cols = geometry.cols;

        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(pty_size_from(geometry))
            .map_err(|err| TerminalError::Spawn(err.to_string()))?;

        let mut command = CommandBuilder::new(&program);
        command.args(&args);
        if !cwd.as_os_str().is_empty() {
            command.cwd(&cwd);
        }
        for key in STALE_TERMINAL_ENV {
            command.env_remove(*key);
        }
        for (key, value) in &env {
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
        let pid = child.process_id();

        let reader = match master.try_clone_reader() {
            Ok(reader) => reader,
            Err(err) => {
                kill_and_reap_child(&mut child, pid);
                return Err(TerminalError::Spawn(err.to_string()));
            }
        };
        let writer = match master.take_writer() {
            Ok(writer) => writer,
            Err(err) => {
                kill_and_reap_child(&mut child, pid);
                return Err(TerminalError::Spawn(err.to_string()));
            }
        };

        let output = Arc::new(OutputQueue::new());
        let input = Arc::new(InputQueue::new());
        let control = Arc::new(ProcessControl::new());
        let reader_done = Arc::new(Completion::new());
        let writer_done = Arc::new(Completion::new());
        let waiter_done = Arc::new(Completion::new());

        let output_bg = output.clone();
        let reader_done_bg = reader_done.clone();
        let reader_thread = std::thread::Builder::new()
            .name(format!("lugide-term-{id}-reader"))
            .spawn(move || {
                let _done = CompletionGuard::new(reader_done_bg);
                let mut reader = reader;
                let mut buf = [0u8; READ_BUFFER_BYTES];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            let Some(slice) = buf.get(..n) else {
                                break;
                            };
                            if !output_bg.push(slice.to_vec()) {
                                break;
                            }
                        }
                        Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
                output_bg.mark_reader_done();
            });
        let reader_thread = match reader_thread {
            Ok(handle) => handle,
            Err(err) => {
                output.close();
                input.close();
                kill_and_reap_child(&mut child, pid);
                return Err(TerminalError::Spawn(format!(
                    "failed to spawn reader thread: {err}"
                )));
            }
        };

        let input_bg = input.clone();
        let writer_done_bg = writer_done.clone();
        let writer_thread = std::thread::Builder::new()
            .name(format!("lugide-term-{id}-writer"))
            .spawn(move || {
                let _done = CompletionGuard::new(writer_done_bg);
                let mut writer = writer;
                'outer: while let Some(chunks) = input_bg.take_chunks() {
                    for chunk in chunks {
                        let mut remaining = chunk.as_slice();
                        while !remaining.is_empty() {
                            match writer.write(remaining) {
                                Ok(0) => {
                                    input_bg.fail();
                                    break 'outer;
                                }
                                Ok(written) if written <= remaining.len() => {
                                    remaining = &remaining[written..];
                                }
                                Ok(_) => {
                                    input_bg.fail();
                                    break 'outer;
                                }
                                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                                Err(_) => {
                                    input_bg.fail();
                                    break 'outer;
                                }
                            }
                        }
                    }
                    if writer.flush().is_err() {
                        input_bg.fail();
                        break;
                    }
                }
            });
        let writer_thread = match writer_thread {
            Ok(handle) => handle,
            Err(err) => {
                output.close();
                input.close();
                kill_and_reap_child(&mut child, pid);
                join_thread_bounded(Some(reader_thread), &reader_done, SHUTDOWN_JOIN_TIMEOUT);
                return Err(TerminalError::Spawn(format!(
                    "failed to spawn writer thread: {err}"
                )));
            }
        };

        let child_slot = Arc::new(Mutex::new(Some(child)));
        let child_slot_bg = child_slot.clone();
        let control_bg = control.clone();
        let output_bg = output.clone();
        let waiter_done_bg = waiter_done.clone();
        let waiter_thread = std::thread::Builder::new()
            .name(format!("lugide-term-{id}-waiter"))
            .spawn(move || {
                let _done = CompletionGuard::new(waiter_done_bg);
                let child = match child_slot_bg.lock() {
                    Ok(mut guard) => guard.take(),
                    Err(poisoned) => poisoned.into_inner().take(),
                };
                let Some(mut child) = child else {
                    control_bg.mark_done();
                    return;
                };

                let mut kill_phase: Option<KillPhase> = None;
                let status_code = loop {
                    match child.try_wait() {
                        Ok(Some(status)) => break exit_code(&status),
                        Ok(None) => {}
                        Err(_) => break None,
                    }

                    if control_bg.kill_requested() {
                        let now = Instant::now();
                        match kill_phase {
                            None => {
                                if let Some(pid) = pid {
                                    signal_process_tree(pid, libc::SIGHUP);
                                }
                                kill_phase = Some(KillPhase::Hup { at: now });
                            }
                            Some(KillPhase::Hup { at })
                                if now.saturating_duration_since(at) >= KILL_GRACE =>
                            {
                                if let Some(pid) = pid {
                                    signal_process_tree(pid, libc::SIGKILL);
                                }
                                let _ = child.kill();
                                kill_phase = Some(KillPhase::Kill);
                            }
                            Some(KillPhase::Kill) => {
                                if let Some(pid) = pid {
                                    signal_process_tree(pid, libc::SIGKILL);
                                }
                                let _ = child.kill();
                            }
                            _ => {}
                        }
                    }

                    std::thread::sleep(WAIT_POLL_INTERVAL);
                };

                // The direct child has been reaped. If shutdown was requested,
                // terminate any remaining session members (job-control children
                // can outlive a shell that exits quickly on SIGHUP) by session
                // scan so no process keeps the PTY slave open.
                if control_bg.kill_requested() {
                    if let Some(pid) = pid {
                        signal_session_members(pid, libc::SIGKILL);
                    }
                }
                output_bg.wait_reader_done(READER_DRAIN_GRACE);
                output_bg.set_exit(status_code);
                control_bg.mark_done();
            });
        let waiter_thread = match waiter_thread {
            Ok(handle) => handle,
            Err(err) => {
                output.close();
                input.close();
                control.request_kill();
                let taken = match child_slot.lock() {
                    Ok(mut guard) => guard.take(),
                    Err(poisoned) => poisoned.into_inner().take(),
                };
                if let Some(mut child) = taken {
                    kill_and_reap_child(&mut child, pid);
                }
                join_thread_bounded(Some(reader_thread), &reader_done, SHUTDOWN_JOIN_TIMEOUT);
                join_thread_bounded(Some(writer_thread), &writer_done, SHUTDOWN_JOIN_TIMEOUT);
                return Err(TerminalError::Spawn(format!(
                    "failed to spawn waiter thread: {err}"
                )));
            }
        };

        let mut screen = TerminalScreen::new(rows, cols);
        screen.set_geometry(geometry);

        Ok(Self {
            master,
            output,
            input,
            control,
            reader_done,
            writer_done,
            waiter_done,
            reader_handle: Some(reader_thread),
            writer_handle: Some(writer_thread),
            waiter_handle: Some(waiter_thread),
            screen,
            geometry,
            pid,
            shutdown_started: false,
            shutdown_finished: false,
        })
    }

    pub(crate) fn write_bytes(&self, bytes: &[u8]) -> Result<(), TerminalError> {
        match self.input.push(bytes) {
            Ok(()) => Ok(()),
            Err(PushError::Closed) => Err(TerminalError::Io("terminal writer closed".to_string())),
            Err(PushError::Backpressure) => Err(TerminalError::Backpressure(format!(
                "terminal input buffer is full (limit {MAX_PENDING_INPUT_BYTES} bytes)"
            ))),
        }
    }

    pub(crate) fn write_response(&self, bytes: &[u8]) {
        if !bytes.is_empty() {
            let _ = self.input.push(bytes);
        }
    }

    pub(crate) fn resize(&mut self, geometry: TerminalGeometry) -> Result<(), TerminalError> {
        let geometry = normalize_geometry(geometry);
        self.geometry = geometry;
        self.screen.set_geometry(self.geometry);
        self.master
            .resize(pty_size_from(self.geometry))
            .map_err(|err| TerminalError::Io(err.to_string()))
    }

    pub(crate) fn drain_output(
        &self,
        max_bytes: usize,
        max_chunks: usize,
        out: &mut Vec<Vec<u8>>,
    ) -> (usize, usize) {
        let (mut chunks, bytes, count) = self.output.drain(max_bytes, max_chunks);
        out.append(&mut chunks);
        (bytes, count)
    }

    pub(crate) fn take_ready_exit(&self) -> Option<Option<i32>> {
        self.output.take_ready_exit()
    }

    pub(crate) fn has_pending(&self) -> bool {
        self.output.has_pending()
    }

    pub(crate) fn begin_shutdown(&mut self) {
        if self.shutdown_started {
            return;
        }
        self.shutdown_started = true;
        // Once the waiter reaped the direct child its PID may have been
        // reused, so never signal a session id derived from a reaped child.
        if !self.output.has_exited() {
            if let Some(pid) = self.pid {
                signal_session_members(pid, libc::SIGHUP);
            }
        }
        self.input.close();
        self.output.close();
        self.control.request_kill();
    }

    pub(crate) fn finish_shutdown(&mut self) {
        if self.shutdown_finished {
            return;
        }
        self.begin_shutdown();
        self.shutdown_finished = true;
        let _ = self.control.wait_done(SHUTDOWN_WAIT_TIMEOUT);
        // Escalate any remaining session descendants only while the direct
        // child is still live (its PID is not safe to signal after reaping).
        if !self.output.has_exited() {
            if let Some(pid) = self.pid {
                signal_session_members(pid, libc::SIGKILL);
            }
        }
        let deadline = Instant::now() + SHUTDOWN_JOIN_TIMEOUT;
        join_thread_bounded(
            self.waiter_handle.take(),
            &self.waiter_done,
            remaining_until(deadline),
        );
        join_thread_bounded(
            self.reader_handle.take(),
            &self.reader_done,
            remaining_until(deadline),
        );
        join_thread_bounded(
            self.writer_handle.take(),
            &self.writer_done,
            remaining_until(deadline),
        );
    }

    pub(crate) fn kill(&mut self) {
        self.begin_shutdown();
        self.finish_shutdown();
    }

    pub(crate) fn screen(&self) -> &TerminalScreen {
        &self.screen
    }

    pub(crate) fn screen_mut(&mut self) -> &mut TerminalScreen {
        &mut self.screen
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.begin_shutdown();
        self.finish_shutdown();
    }
}

fn normalize_geometry(geometry: TerminalGeometry) -> TerminalGeometry {
    TerminalGeometry {
        rows: geometry.rows.max(1),
        cols: geometry.cols.max(1),
        ..geometry
    }
}

fn pty_size_from(geometry: TerminalGeometry) -> PtySize {
    PtySize {
        rows: geometry.rows,
        cols: geometry.cols,
        pixel_width: geometry.pixel_width,
        pixel_height: geometry.pixel_height,
    }
}

fn exit_code(status: &ExitStatus) -> Option<i32> {
    if status.signal().is_none() {
        i32::try_from(status.exit_code()).ok()
    } else {
        None
    }
}

fn remaining_until(deadline: Instant) -> Duration {
    deadline.saturating_duration_since(Instant::now())
}

fn join_thread_bounded(handle: Option<JoinHandle<()>>, completion: &Completion, timeout: Duration) {
    let Some(handle) = handle else {
        return;
    };
    if completion.wait(timeout) {
        let _ = handle.join();
    } else {
        // Detach rather than blocking the UI indefinitely on a stuck thread.
        drop(handle);
    }
}

fn kill_and_reap_child(child: &mut Box<dyn Child + Send + Sync>, pid: Option<u32>) {
    if let Some(pid) = pid {
        signal_process_tree(pid, libc::SIGKILL);
    }
    let _ = child.kill();
    let deadline = Instant::now() + Duration::from_millis(500);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) => {
                if Instant::now() >= deadline {
                    return;
                }
                let _ = child.kill();
                std::thread::sleep(WAIT_POLL_INTERVAL);
            }
            Err(_) => return,
        }
    }
}

fn signal_session_members(session_id: u32, sig: i32) {
    let Ok(session_id) = i32::try_from(session_id) else {
        return;
    };
    if session_id <= 1 {
        return;
    }
    let own_pid = unsafe { libc::getpid() };
    #[cfg(target_os = "linux")]
    {
        let mut found = false;
        if let Ok(entries) = std::fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                let Ok(proc_pid) = name.parse::<i32>() else {
                    continue;
                };
                if proc_pid <= 1 || proc_pid == own_pid {
                    continue;
                }
                let stat_path = entry.path().join("stat");
                let Ok(stat) = std::fs::read_to_string(stat_path) else {
                    continue;
                };
                let Some(close) = stat.rfind(')') else {
                    continue;
                };
                let Some(rest) = stat.get(close + 1..) else {
                    continue;
                };
                let mut fields = rest.split_whitespace();
                let _state = fields.next();
                let _ppid = fields.next();
                let pgrp = fields.next().and_then(|value| value.parse::<i32>().ok());
                let session = fields.next().and_then(|value| value.parse::<i32>().ok());
                if session == Some(session_id) || pgrp == Some(session_id) {
                    found = true;
                    unsafe {
                        libc::kill(proc_pid, sig);
                    }
                }
            }
        }
        let _ = found;
    }
    #[cfg(not(target_os = "linux"))]
    {
        unsafe {
            libc::kill(-session_id, sig);
        }
    }
}

fn signal_process_tree(pid: u32, sig: i32) {
    let Ok(pid_i) = i32::try_from(pid) else {
        return;
    };
    if pid_i <= 1 {
        return;
    }
    let own_pid = unsafe { libc::getpid() };
    let own_pgid = unsafe { libc::getpgrp() };
    if pid_i == own_pid || pid_i == own_pgid {
        return;
    }

    // The child is a session leader via setsid(), so its process group id
    // equals its pid. Signal the whole process group first.
    unsafe {
        libc::kill(-pid_i, sig);
    }

    #[cfg(target_os = "linux")]
    {
        let session_id = pid_i;
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let Ok(proc_pid) = name.parse::<i32>() else {
                continue;
            };
            if proc_pid <= 1 || proc_pid == own_pid || proc_pid == own_pgid {
                continue;
            }
            let stat_path = entry.path().join("stat");
            let Ok(stat) = std::fs::read_to_string(stat_path) else {
                continue;
            };
            let Some(close) = stat.rfind(')') else {
                continue;
            };
            let Some(rest) = stat.get(close + 1..) else {
                continue;
            };
            let mut fields = rest.split_whitespace();
            let _state = fields.next();
            let _ppid = fields.next();
            let pgrp = fields.next().and_then(|value| value.parse::<i32>().ok());
            let session = fields.next().and_then(|value| value.parse::<i32>().ok());
            if (session == Some(session_id) || pgrp == Some(session_id)) && proc_pid != own_pid {
                unsafe {
                    libc::kill(proc_pid, sig);
                }
            }
        }
    }
}
