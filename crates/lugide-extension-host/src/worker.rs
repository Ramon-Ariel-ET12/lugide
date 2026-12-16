use crate::{ExtensionCommandRegistration, ExtensionMappingRegistration};
use lugide_extension_sdk::Event;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const STDERR_LINE_LIMIT: usize = 40;
const RETIRE_GRACE: Duration = Duration::from_millis(500);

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

#[derive(Debug)]
pub(crate) struct Worker {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) binary: PathBuf,
    pub(crate) child: Child,
    stdin_tx: Option<Sender<String>>,
    writer_handle: Option<JoinHandle<()>>,
    reader_handle: Option<JoinHandle<()>>,
    stderr_handle: Option<JoinHandle<()>>,
    stderr_lines: Arc<Mutex<VecDeque<String>>>,
    pub(crate) phase: WorkerPhase,
    pub(crate) commands: Vec<ExtensionCommandRegistration>,
    pub(crate) mappings: Vec<ExtensionMappingRegistration>,
    pub(crate) subscriptions: Vec<String>,
    pub(crate) init_deadline: Instant,
    pub(crate) next_request_id: u64,
    pub(crate) pending_commands: HashMap<u64, PendingCommand>,
    pub(crate) pending_requests: HashMap<u64, PendingWorkerRequest>,
    pub(crate) deferred_events: Vec<Event>,
}

impl Worker {
    pub(crate) fn spawn(
        id: u64,
        name: String,
        binary: PathBuf,
        inbound_tx: Sender<WorkerInbound>,
        init_deadline: Instant,
    ) -> Result<Self, String> {
        let mut command = Command::new(&binary);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|error| format!("failed to launch {}: {error}", binary.display()))?;
        let (stdin, stdout, stderr) =
            match (child.stdin.take(), child.stdout.take(), child.stderr.take()) {
                (Some(stdin), Some(stdout), Some(stderr)) => (stdin, stdout, stderr),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("failed to capture pipes for {}", binary.display()));
                }
            };

        let (tx, rx) = mpsc::channel::<String>();
        let writer_handle = thread::spawn(move || {
            let mut stdin = stdin;
            while let Ok(line) = rx.recv() {
                if writeln!(stdin, "{line}").is_err() {
                    break;
                }
                if stdin.flush().is_err() {
                    break;
                }
            }
        });

        let reader_name = name.clone();
        let reader_handle = thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                let Ok(line) = line else {
                    let _ = inbound_tx.send(WorkerInbound::Closed {
                        worker_id: id,
                        extension: reader_name,
                        reason: "failed to read from extension process".to_string(),
                    });
                    return;
                };
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let inbound = match serde_json::from_str::<Value>(trimmed) {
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
                if inbound_tx.send(inbound).is_err() {
                    return;
                }
            }
            let _ = inbound_tx.send(WorkerInbound::Closed {
                worker_id: id,
                extension: reader_name,
                reason: "exited or closed stdout".to_string(),
            });
        });

        let stderr_lines: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::new()));
        let stderr_store = Arc::clone(&stderr_lines);
        let stderr_handle = thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines() {
                let Ok(line) = line else {
                    break;
                };
                if let Ok(mut lines) = stderr_store.lock() {
                    if lines.len() >= STDERR_LINE_LIMIT {
                        lines.pop_front();
                    }
                    lines.push_back(line);
                }
            }
        });

        Ok(Self {
            id,
            name,
            binary,
            child,
            stdin_tx: Some(tx),
            writer_handle: Some(writer_handle),
            reader_handle: Some(reader_handle),
            stderr_handle: Some(stderr_handle),
            stderr_lines,
            phase: WorkerPhase::Initializing,
            commands: Vec::new(),
            mappings: Vec::new(),
            subscriptions: Vec::new(),
            init_deadline,
            next_request_id: 2,
            pending_commands: HashMap::new(),
            pending_requests: HashMap::new(),
            deferred_events: Vec::new(),
        })
    }

    pub(crate) fn send_line(&self, line: String) -> bool {
        match &self.stdin_tx {
            Some(tx) => tx.send(line).is_ok(),
            None => false,
        }
    }

    pub(crate) fn stderr_tail(&self) -> String {
        match self.stderr_lines.lock() {
            Ok(lines) => lines.iter().cloned().collect::<Vec<_>>().join("; "),
            Err(_) => String::new(),
        }
    }

    fn join_threads(&mut self) {
        if let Some(handle) = self.writer_handle.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.reader_handle.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr_handle.take() {
            let _ = handle.join();
        }
    }

    pub(crate) fn terminate(mut self) {
        self.stdin_tx.take();
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        self.join_threads();
    }
}

#[derive(Debug)]
pub(crate) struct RetiringWorker {
    child: Child,
    writer_handle: Option<JoinHandle<()>>,
    reader_handle: Option<JoinHandle<()>>,
    stderr_handle: Option<JoinHandle<()>>,
    deadline: Instant,
}

impl RetiringWorker {
    pub(crate) fn retire(mut worker: Worker, now: Instant) -> Self {
        worker.stdin_tx.take();
        Self {
            child: worker.child,
            writer_handle: worker.writer_handle.take(),
            reader_handle: worker.reader_handle.take(),
            stderr_handle: worker.stderr_handle.take(),
            deadline: now + RETIRE_GRACE,
        }
    }

    /// Returns true once the process has exited and all helper threads have been joined.
    pub(crate) fn poll(&mut self, now: Instant) -> bool {
        match self.child.try_wait() {
            Ok(Some(_)) => {
                self.join_threads();
                true
            }
            Err(_) => {
                let _ = self.child.kill();
                let _ = self.child.wait();
                self.join_threads();
                true
            }
            Ok(None) => {
                if now >= self.deadline {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    self.join_threads();
                    true
                } else {
                    false
                }
            }
        }
    }

    pub(crate) fn force_finish(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.join_threads();
    }

    fn join_threads(&mut self) {
        if let Some(handle) = self.writer_handle.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.reader_handle.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr_handle.take() {
            let _ = handle.join();
        }
    }
}
