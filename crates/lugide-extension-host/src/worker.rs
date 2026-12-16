use crate::{ExtensionCommandRegistration, ExtensionMappingRegistration};
use lugide_extension_sdk::Event;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::io::{self, BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub(crate) const MAX_MESSAGE_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_STDERR_LINE_BYTES: usize = 64 * 1024;
pub(crate) const MAX_STDERR_BYTES: usize = 64 * 1024;
pub(crate) const MAX_STDERR_LINES: usize = 40;
pub(crate) const MAX_OUTBOUND_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const MAX_OUTBOUND_MESSAGES: usize = 512;
pub(crate) const MAX_INBOUND_QUEUE_MESSAGES: usize = 1024;
pub(crate) const MAX_INBOUND_QUEUE_BYTES: usize = 8 * 1024 * 1024;

const RETIRE_GRACE: Duration = Duration::from_millis(500);
const THREAD_JOIN_TIMEOUT: Duration = Duration::from_millis(300);
const REAP_TIMEOUT: Duration = Duration::from_millis(300);
const REAP_POLL: Duration = Duration::from_millis(5);

#[derive(Debug)]
pub(crate) enum WorkerInbound {
    Message {
        worker_id: u64,
        extension: String,
        value: Value,
    },
    Malformed {
        worker_id: u64,
        extension: String,
        error: String,
    },
    Closed {
        worker_id: u64,
        extension: String,
        reason: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorkerPhase {
    Initializing,
    Ready,
}

#[derive(Debug)]
pub(crate) struct PendingCommand {
    pub(crate) name: String,
    pub(crate) deadline: Instant,
}

#[derive(Debug)]
pub(crate) struct PendingWorkerRequest {
    pub(crate) deadline: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorkerSendError {
    Closed,
    Full,
    TooLarge,
}

impl WorkerSendError {
    pub(crate) fn describe(self) -> &'static str {
        match self {
            Self::Closed => "outbound queue is closed",
            Self::Full => "outbound queue is full",
            Self::TooLarge => "message exceeds maximum size",
        }
    }
}

#[derive(Debug)]
pub(crate) struct RateWindow {
    window: Duration,
    limit: u32,
    started: Instant,
    count: u32,
    suppressed: u32,
}

impl RateWindow {
    pub(crate) fn new(limit: u32, window: Duration) -> Self {
        Self {
            window,
            limit,
            started: Instant::now(),
            count: 0,
            suppressed: 0,
        }
    }

    /// Returns `Some(suppressed_since_last_allowed)` when the message is allowed.
    pub(crate) fn allow(&mut self, now: Instant) -> Option<u32> {
        if now.saturating_duration_since(self.started) >= self.window {
            self.started = now;
            self.count = 0;
        }
        if self.count < self.limit {
            self.count = self.count.saturating_add(1);
            let suppressed = std::mem::take(&mut self.suppressed);
            Some(suppressed)
        } else {
            self.suppressed = self.suppressed.saturating_add(1);
            None
        }
    }
}

#[derive(Debug)]
pub(crate) struct InboundQueue {
    state: Mutex<InboundState>,
    not_empty: Condvar,
    not_full: Condvar,
}

#[derive(Debug)]
struct InboundState {
    queue: VecDeque<(WorkerInbound, usize)>,
    bytes: usize,
    closed: bool,
}

impl InboundQueue {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(InboundState {
                queue: VecDeque::new(),
                bytes: 0,
                closed: false,
            }),
            not_empty: Condvar::new(),
            not_full: Condvar::new(),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, InboundState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Enqueue with backpressure; blocks while the queue is full until the host drains it
    /// or the queue is closed.
    pub(crate) fn send(&self, message: WorkerInbound, cost: usize) -> bool {
        let mut state = self.lock();
        loop {
            if state.closed {
                return false;
            }
            if state.queue.len() < MAX_INBOUND_QUEUE_MESSAGES
                && state.bytes.saturating_add(cost) <= MAX_INBOUND_QUEUE_BYTES
            {
                state.queue.push_back((message, cost));
                state.bytes = state.bytes.saturating_add(cost);
                self.not_empty.notify_one();
                return true;
            }
            state = self
                .not_full
                .wait(state)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    /// Used only for the final Closed signal so closure is not blocked by a full queue.
    pub(crate) fn send_urgent(&self, message: WorkerInbound, cost: usize) -> bool {
        let mut state = self.lock();
        if state.closed {
            return false;
        }
        state.queue.push_back((message, cost));
        state.bytes = state.bytes.saturating_add(cost);
        self.not_empty.notify_one();
        true
    }

    pub(crate) fn try_pop_bounded(
        &self,
        max_messages: usize,
        max_bytes: usize,
        out: &mut Vec<WorkerInbound>,
    ) -> usize {
        let mut state = self.lock();
        let mut popped = 0usize;
        let mut bytes = 0usize;
        while popped < max_messages {
            let cost = match state.queue.front() {
                Some((_, cost)) => *cost,
                None => break,
            };
            if popped > 0 && bytes.saturating_add(cost) > max_bytes {
                break;
            }
            let Some((message, cost)) = state.queue.pop_front() else {
                break;
            };
            state.bytes = state.bytes.saturating_sub(cost);
            bytes = bytes.saturating_add(cost);
            out.push(message);
            popped += 1;
        }
        if popped > 0 {
            self.not_full.notify_all();
        }
        popped
    }

    pub(crate) fn close(&self) {
        let mut state = self.lock();
        state.closed = true;
        state.queue.clear();
        state.bytes = 0;
        self.not_empty.notify_all();
        self.not_full.notify_all();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutboundKind {
    Critical,
    Event,
}

#[derive(Debug)]
struct QueuedLine {
    line: String,
    kind: OutboundKind,
}

#[derive(Debug)]
struct OutboundState {
    queue: VecDeque<QueuedLine>,
    bytes: usize,
    closed_for_enqueue: bool,
    abort: bool,
}

#[derive(Debug)]
struct OutboundQueue {
    state: Mutex<OutboundState>,
    available: Condvar,
}

impl OutboundQueue {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(OutboundState {
                queue: VecDeque::new(),
                bytes: 0,
                closed_for_enqueue: false,
                abort: false,
            }),
            available: Condvar::new(),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, OutboundState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn enqueue(&self, line: String, kind: OutboundKind) -> Result<(), WorkerSendError> {
        let len = line.len();
        if len > MAX_MESSAGE_BYTES {
            return Err(WorkerSendError::TooLarge);
        }
        let mut state = self.lock();
        if state.abort || state.closed_for_enqueue {
            return Err(WorkerSendError::Closed);
        }
        let over = |state: &OutboundState| {
            state.queue.len() >= MAX_OUTBOUND_MESSAGES
                || state.bytes.saturating_add(len) > MAX_OUTBOUND_BYTES
        };
        match kind {
            OutboundKind::Critical => {
                if over(&state) {
                    return Err(WorkerSendError::Full);
                }
                state.queue.push_back(QueuedLine { line, kind });
                state.bytes = state.bytes.saturating_add(len);
                self.available.notify_one();
                Ok(())
            }
            OutboundKind::Event => {
                while over(&state) {
                    let Some(position) = state
                        .queue
                        .iter()
                        .position(|item| item.kind == OutboundKind::Event)
                    else {
                        break;
                    };
                    if let Some(removed) = state.queue.remove(position) {
                        state.bytes = state.bytes.saturating_sub(removed.line.len());
                    }
                }
                if over(&state) {
                    return Err(WorkerSendError::Full);
                }
                state.queue.push_back(QueuedLine { line, kind });
                state.bytes = state.bytes.saturating_add(len);
                self.available.notify_one();
                Ok(())
            }
        }
    }

    fn dequeue(&self) -> Option<String> {
        let mut state = self.lock();
        loop {
            if state.abort {
                return None;
            }
            if let Some(item) = state.queue.pop_front() {
                state.bytes = state.bytes.saturating_sub(item.line.len());
                return Some(item.line);
            }
            if state.closed_for_enqueue {
                return None;
            }
            state = self
                .available
                .wait(state)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    fn close_graceful(&self) {
        let mut state = self.lock();
        state.closed_for_enqueue = true;
        self.available.notify_all();
    }

    fn abort(&self) {
        let mut state = self.lock();
        state.closed_for_enqueue = true;
        state.abort = true;
        state.queue.clear();
        state.bytes = 0;
        self.available.notify_all();
    }

    fn mark_failed(&self) {
        let mut state = self.lock();
        state.closed_for_enqueue = true;
        state.abort = true;
        state.queue.clear();
        state.bytes = 0;
        self.available.notify_all();
    }
}

pub(crate) fn truncate_utf8(value: &str, max_bytes: usize) -> String {
    if value.len() <= max_bytes {
        return value.to_string();
    }
    let marker = "...[truncated]";
    if max_bytes <= marker.len() {
        let mut end = max_bytes.min(value.len());
        while end > 0 && !value.is_char_boundary(end) {
            end -= 1;
        }
        return value[..end].to_string();
    }
    let mut end = (max_bytes - marker.len()).min(value.len());
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{}", &value[..end], marker)
}

pub(crate) enum LineRead {
    Line(String),
    Oversized,
    InvalidUtf8,
}

pub(crate) fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
) -> io::Result<Option<LineRead>> {
    let mut bytes: Vec<u8> = Vec::new();
    let mut overflow = false;
    let mut saw_any = false;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            if !saw_any {
                return Ok(None);
            }
            break;
        }
        saw_any = true;
        let newline = available.iter().position(|byte| *byte == b'\n');
        let segment_len = newline.unwrap_or(available.len());
        if !overflow {
            if bytes.len().saturating_add(segment_len) > max_bytes {
                overflow = true;
                bytes.clear();
            } else {
                bytes.extend_from_slice(&available[..segment_len]);
            }
        }
        let consume = segment_len + usize::from(newline.is_some());
        reader.consume(consume);
        if newline.is_some() {
            break;
        }
    }
    if overflow {
        return Ok(Some(LineRead::Oversized));
    }
    match String::from_utf8(bytes) {
        Ok(line) => Ok(Some(LineRead::Line(line))),
        Err(_) => Ok(Some(LineRead::InvalidUtf8)),
    }
}

pub(crate) struct BoundedThread {
    handle: Option<JoinHandle<()>>,
    done: Receiver<()>,
}

impl fmt::Debug for BoundedThread {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("BoundedThread").finish()
    }
}

impl BoundedThread {
    pub(crate) fn spawn<F: FnOnce() + Send + 'static>(function: F) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel();
        let handle = thread::Builder::new()
            .spawn(move || {
                function();
                let _ = tx.send(());
            })
            .map_err(|error| error.to_string())?;
        Ok(Self {
            handle: Some(handle),
            done: rx,
        })
    }

    /// Wait until `deadline`; on timeout detach the thread instead of blocking forever.
    pub(crate) fn join_within(&mut self, deadline: Instant) -> bool {
        let Some(handle) = self.handle.take() else {
            return true;
        };
        let now = Instant::now();
        if now >= deadline {
            match self.done.try_recv() {
                Ok(()) | Err(TryRecvError::Disconnected) => {
                    let _ = handle.join();
                    return true;
                }
                Err(TryRecvError::Empty) => {
                    drop(handle);
                    return false;
                }
            }
        }
        let remaining = deadline.saturating_duration_since(now);
        match self.done.recv_timeout(remaining) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                let _ = handle.join();
                true
            }
            Err(RecvTimeoutError::Timeout) => {
                drop(handle);
                false
            }
        }
    }
}

#[derive(Debug)]
struct StderrStore {
    lines: VecDeque<String>,
    bytes: usize,
}

impl StderrStore {
    fn new() -> Self {
        Self {
            lines: VecDeque::new(),
            bytes: 0,
        }
    }

    fn push(&mut self, mut line: String) {
        if line.len() > MAX_STDERR_BYTES {
            line = truncate_utf8(&line, MAX_STDERR_BYTES);
        }
        while self.lines.len() >= MAX_STDERR_LINES {
            if let Some(front) = self.lines.pop_front() {
                self.bytes = self.bytes.saturating_sub(front.len());
            } else {
                break;
            }
        }
        while self.bytes.saturating_add(line.len()) > MAX_STDERR_BYTES {
            if let Some(front) = self.lines.pop_front() {
                self.bytes = self.bytes.saturating_sub(front.len());
            } else {
                break;
            }
        }
        if self.bytes.saturating_add(line.len()) <= MAX_STDERR_BYTES {
            self.bytes = self.bytes.saturating_add(line.len());
            self.lines.push_back(line);
        }
    }

    fn tail(&self) -> String {
        let joined = self.lines.iter().cloned().collect::<Vec<_>>().join("; ");
        truncate_utf8(&joined, MAX_STDERR_BYTES)
    }
}

fn configure_process_group(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
}

fn terminate_process(child: &mut Child) -> bool {
    #[cfg(unix)]
    {
        let pid = child.id() as i32;
        if pid > 0 {
            // SAFETY: negative pid targets the process group created by process_group(0).
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
        }
    }
    let _ = child.kill();
    let deadline = Instant::now() + REAP_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Err(_) => return false,
            Ok(None) => {
                if Instant::now() >= deadline {
                    return false;
                }
                thread::sleep(REAP_POLL);
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct Worker {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) binary: PathBuf,
    pub(crate) generation: u64,
    pub(crate) committed: bool,
    child: Child,
    outbound: Arc<OutboundQueue>,
    writer_thread: Option<BoundedThread>,
    reader_thread: Option<BoundedThread>,
    stderr_thread: Option<BoundedThread>,
    stderr_store: Arc<Mutex<StderrStore>>,
    pub(crate) phase: WorkerPhase,
    pub(crate) commands: Vec<ExtensionCommandRegistration>,
    pub(crate) mappings: Vec<ExtensionMappingRegistration>,
    pub(crate) subscriptions: Vec<String>,
    pub(crate) init_deadline: Instant,
    pub(crate) init_request_id: u64,
    pub(crate) next_request_id: u64,
    pub(crate) pending_commands: HashMap<u64, PendingCommand>,
    pub(crate) pending_requests: HashMap<u64, PendingWorkerRequest>,
    pub(crate) deferred_events: Vec<Event>,
    pub(crate) notify_limiter: RateWindow,
}

impl Worker {
    pub(crate) fn spawn(
        id: u64,
        name: String,
        binary: PathBuf,
        generation: u64,
        inbound: Arc<InboundQueue>,
        init_deadline: Instant,
    ) -> Result<Self, String> {
        let mut command = Command::new(&binary);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        configure_process_group(&mut command);
        let mut child = command
            .spawn()
            .map_err(|error| format!("failed to launch {}: {error}", binary.display()))?;
        let (stdin, stdout, stderr) =
            match (child.stdin.take(), child.stdout.take(), child.stderr.take()) {
                (Some(stdin), Some(stdout), Some(stderr)) => (stdin, stdout, stderr),
                _ => {
                    terminate_process(&mut child);
                    return Err(format!("failed to capture pipes for {}", binary.display()));
                }
            };
        let outbound = OutboundQueue::new();

        let writer_outbound = Arc::clone(&outbound);
        let writer_queue = Arc::clone(&inbound);
        let writer_name = name.clone();
        let mut writer_thread = match BoundedThread::spawn(move || {
            let mut stdin = stdin;
            while let Some(line) = writer_outbound.dequeue() {
                let write_result = stdin
                    .write_all(line.as_bytes())
                    .and_then(|_| stdin.write_all(b"\n"))
                    .and_then(|_| stdin.flush());
                if write_result.is_err() {
                    writer_outbound.mark_failed();
                    let _ = writer_queue.send_urgent(
                        WorkerInbound::Closed {
                            worker_id: id,
                            extension: writer_name,
                            reason: "failed to write to extension process".to_string(),
                        },
                        64,
                    );
                    break;
                }
            }
        }) {
            Ok(thread) => thread,
            Err(error) => {
                terminate_process(&mut child);
                return Err(format!("failed to spawn extension writer thread: {error}"));
            }
        };

        let reader_queue = Arc::clone(&inbound);
        let reader_name = name.clone();
        let mut reader_thread = match BoundedThread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                match read_bounded_line(&mut reader, MAX_MESSAGE_BYTES) {
                    Ok(Some(LineRead::Line(line))) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let cost = trimmed.len().saturating_add(64);
                        let inbound_message = match serde_json::from_str::<Value>(trimmed) {
                            Ok(value) => WorkerInbound::Message {
                                worker_id: id,
                                extension: reader_name.clone(),
                                value,
                            },
                            Err(error) => WorkerInbound::Malformed {
                                worker_id: id,
                                extension: reader_name.clone(),
                                error: error.to_string(),
                            },
                        };
                        if !reader_queue.send(inbound_message, cost) {
                            return;
                        }
                    }
                    Ok(Some(LineRead::Oversized)) => {
                        let error =
                            format!("message exceeded maximum size of {MAX_MESSAGE_BYTES} bytes");
                        if !reader_queue.send(
                            WorkerInbound::Malformed {
                                worker_id: id,
                                extension: reader_name.clone(),
                                error,
                            },
                            128,
                        ) {
                            return;
                        }
                    }
                    Ok(Some(LineRead::InvalidUtf8)) => {
                        let error = "message is not valid UTF-8".to_string();
                        if !reader_queue.send(
                            WorkerInbound::Malformed {
                                worker_id: id,
                                extension: reader_name.clone(),
                                error,
                            },
                            128,
                        ) {
                            return;
                        }
                    }
                    Ok(None) => {
                        let _ = reader_queue.send_urgent(
                            WorkerInbound::Closed {
                                worker_id: id,
                                extension: reader_name,
                                reason: "exited or closed stdout".to_string(),
                            },
                            64,
                        );
                        return;
                    }
                    Err(_) => {
                        let _ = reader_queue.send_urgent(
                            WorkerInbound::Closed {
                                worker_id: id,
                                extension: reader_name,
                                reason: "failed to read from extension process".to_string(),
                            },
                            64,
                        );
                        return;
                    }
                }
            }
        }) {
            Ok(thread) => thread,
            Err(error) => {
                outbound.abort();
                terminate_process(&mut child);
                writer_thread.join_within(Instant::now() + Duration::from_millis(400));
                return Err(format!("failed to spawn extension reader thread: {error}"));
            }
        };

        let stderr_store: Arc<Mutex<StderrStore>> = Arc::new(Mutex::new(StderrStore::new()));
        let stderr_reader_store = Arc::clone(&stderr_store);
        let stderr_thread = match BoundedThread::spawn(move || {
            let mut reader = BufReader::new(stderr);
            loop {
                match read_bounded_line(&mut reader, MAX_STDERR_LINE_BYTES) {
                    Ok(Some(LineRead::Line(line))) => {
                        let line = line.trim_end().to_string();
                        if line.is_empty() {
                            continue;
                        }
                        let mut store = stderr_reader_store
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        store.push(line);
                    }
                    Ok(Some(LineRead::Oversized)) | Ok(Some(LineRead::InvalidUtf8)) => continue,
                    Ok(None) | Err(_) => break,
                }
            }
        }) {
            Ok(thread) => thread,
            Err(error) => {
                outbound.abort();
                terminate_process(&mut child);
                let deadline = Instant::now() + Duration::from_millis(400);
                writer_thread.join_within(deadline);
                reader_thread.join_within(deadline);
                return Err(format!("failed to spawn extension stderr thread: {error}"));
            }
        };

        Ok(Self {
            id,
            name,
            binary,
            generation,
            committed: false,
            child,
            outbound,
            writer_thread: Some(writer_thread),
            reader_thread: Some(reader_thread),
            stderr_thread: Some(stderr_thread),
            stderr_store,
            phase: WorkerPhase::Initializing,
            commands: Vec::new(),
            mappings: Vec::new(),
            subscriptions: Vec::new(),
            init_deadline,
            init_request_id: 1,
            next_request_id: 2,
            pending_commands: HashMap::new(),
            pending_requests: HashMap::new(),
            deferred_events: Vec::new(),
            notify_limiter: RateWindow::new(8, Duration::from_secs(1)),
        })
    }

    pub(crate) fn send_critical_line(&self, line: String) -> Result<(), WorkerSendError> {
        self.outbound.enqueue(line, OutboundKind::Critical)
    }

    pub(crate) fn send_event_line(&self, line: String) -> Result<(), WorkerSendError> {
        self.outbound.enqueue(line, OutboundKind::Event)
    }

    pub(crate) fn stderr_tail(&self) -> String {
        match self.stderr_store.lock() {
            Ok(store) => store.tail(),
            Err(poisoned) => poisoned.into_inner().tail(),
        }
    }

    fn join_threads_within(&mut self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        if let Some(mut thread) = self.writer_thread.take() {
            thread.join_within(deadline);
        }
        if let Some(mut thread) = self.reader_thread.take() {
            thread.join_within(deadline);
        }
        if let Some(mut thread) = self.stderr_thread.take() {
            thread.join_within(deadline);
        }
    }

    pub(crate) fn terminate(mut self) {
        self.outbound.abort();
        terminate_process(&mut self.child);
        self.join_threads_within(THREAD_JOIN_TIMEOUT);
    }

    pub(crate) fn retire(mut self, now: Instant) -> RetiringWorker {
        self.outbound.close_graceful();
        let outbound = Arc::clone(&self.outbound);
        let writer_thread = self.writer_thread.take();
        let reader_thread = self.reader_thread.take();
        let stderr_thread = self.stderr_thread.take();
        let child = self.child;
        RetiringWorker {
            child,
            outbound,
            writer_thread,
            reader_thread,
            stderr_thread,
            deadline: now + RETIRE_GRACE,
        }
    }
}

#[derive(Debug)]
pub(crate) struct RetiringWorker {
    child: Child,
    outbound: Arc<OutboundQueue>,
    writer_thread: Option<BoundedThread>,
    reader_thread: Option<BoundedThread>,
    stderr_thread: Option<BoundedThread>,
    deadline: Instant,
}

impl RetiringWorker {
    /// Returns true once the process has exited and all helper threads have been joined
    /// (or detached after a bounded wait).
    pub(crate) fn poll(&mut self, now: Instant) -> bool {
        match self.child.try_wait() {
            Ok(Some(_)) => {
                self.outbound.abort();
                self.join_threads();
                true
            }
            Err(_) => {
                self.kill_and_join();
                true
            }
            Ok(None) => {
                if now >= self.deadline {
                    self.kill_and_join();
                    true
                } else {
                    false
                }
            }
        }
    }

    pub(crate) fn force_finish(&mut self) {
        self.kill_and_join();
    }

    fn kill_and_join(&mut self) {
        self.outbound.abort();
        terminate_process(&mut self.child);
        self.join_threads();
    }

    fn join_threads(&mut self) {
        let deadline = Instant::now() + THREAD_JOIN_TIMEOUT;
        if let Some(mut thread) = self.writer_thread.take() {
            thread.join_within(deadline);
        }
        if let Some(mut thread) = self.reader_thread.take() {
            thread.join_within(deadline);
        }
        if let Some(mut thread) = self.stderr_thread.take() {
            thread.join_within(deadline);
        }
    }
}
