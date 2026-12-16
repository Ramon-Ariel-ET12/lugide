//! Host for Rust extensions: discovery, background Cargo builds, worker lifecycle,
//! versioned IPC, registration collection, and failure recovery.
//!
//! Extensions are trusted local Rust programs and are not sandboxed. The host applies
//! protocol, size, queue, and lifecycle limits, but spawned binaries run with the user's
//! permissions.

mod build;
mod worker;

use build::{run_build, BuildResult};
use lugide_extension_sdk::{
    EditorActionRequest, EditorState, Event, LogLevel, TextEdit, PROTOCOL_VERSION,
    SUPPORTED_PROTOCOL_VERSIONS,
};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use thiserror::Error;
use worker::{
    truncate_utf8, InboundQueue, PendingCommand, PendingWorkerRequest, RateWindow, RetiringWorker,
    Worker, WorkerInbound, WorkerPhase, WorkerSendError, MAX_MESSAGE_BYTES,
};

const MAX_INBOUND_MESSAGES_PER_POLL: usize = 256;
const MAX_INBOUND_BYTES_PER_POLL: usize = 2 * 1024 * 1024;
const MAX_COMMANDS_PER_WORKER: usize = 128;
const MAX_MAPPINGS_PER_WORKER: usize = 128;
const MAX_SUBSCRIPTIONS_PER_WORKER: usize = 64;
const MAX_PENDING_REQUESTS_PER_WORKER: usize = 32;
const MAX_PENDING_COMMANDS_PER_WORKER: usize = 16;
const MAX_DEFERRED_EVENTS: usize = 64;
const MAX_REQUEST_PARAMS_BYTES: usize = 512 * 1024;
const MAX_EDITS_PER_REQUEST: usize = 1024;
const MAX_NOTIFY_BYTES: usize = 8 * 1024;
const MAX_HOST_EVENTS: usize = 2048;
const MAX_EXTENSION_BINARIES: usize = 32;
const LOG_LIMIT_PER_WINDOW: u32 = 8;
const RATE_WINDOW: Duration = Duration::from_secs(1);
const INITIALIZE_REQUEST_ID: u64 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionCommandRegistration {
    pub extension: String,
    pub name: String,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionMappingRegistration {
    pub extension: String,
    pub mode: String,
    pub lhs: String,
    pub rhs: String,
    pub recursive: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionRegistration {
    pub extension: String,
    pub binary: PathBuf,
    pub commands: Vec<ExtensionCommandRegistration>,
    pub mappings: Vec<ExtensionMappingRegistration>,
    pub subscriptions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct RebuildOutcome {
    pub success: bool,
    pub output: String,
    pub errors: Vec<String>,
}

#[derive(Clone, Debug)]
pub enum HostRequest {
    GetActiveBufferText,
    ApplyEdits { edits: Vec<TextEdit> },
    RequestAction { action: EditorActionRequest },
}

#[derive(Clone, Debug)]
pub enum HostEvent {
    /// Full snapshot of active extension registrations after any load/unload.
    Registrations(Vec<ExtensionRegistration>),
    Notification {
        extension: String,
        level: LogLevel,
        message: String,
    },
    Request {
        extension: String,
        request_id: u64,
        request: HostRequest,
    },
    CommandFinished {
        extension: String,
        command: String,
        result: Result<(), String>,
    },
    ExtensionCrashed {
        extension: String,
        message: String,
    },
    BuildStarted,
    BuildFinished(RebuildOutcome),
    Log {
        message: String,
    },
}

#[derive(Debug, Error)]
pub enum HostError {
    #[error("no extension workspace at {0}")]
    NoWorkspace(PathBuf),
    #[error("extension host is busy: {0}")]
    Busy(String),
    #[error("extension host I/O error: {0}")]
    Io(String),
    #[error("extension protocol error: {0}")]
    Protocol(String),
}

#[derive(Debug)]
struct PendingBuild {
    rx: Receiver<BuildResult>,
    workspace_dir: PathBuf,
    generation: u64,
    cancel: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

#[derive(Debug)]
struct CandidateGeneration {
    generation: u64,
    workspace_dir: PathBuf,
    worker_ids: Vec<u64>,
    deadline: Instant,
    outcome: RebuildOutcome,
}

#[derive(Debug)]
pub struct ExtensionHost {
    workspace_dir: PathBuf,
    staging_dir: PathBuf,
    command_timeout: Duration,
    editor_state: EditorState,
    workers: HashMap<u64, Worker>,
    retiring: Vec<RetiringWorker>,
    inbound: Arc<InboundQueue>,
    pending_build: Option<PendingBuild>,
    candidate: Option<CandidateGeneration>,
    events: Vec<HostEvent>,
    next_worker_id: u64,
    next_build_generation: u64,
    shutting_down: bool,
    log_limiter: RateWindow,
}

impl ExtensionHost {
    /// `workspace_dir` is the configured extension workspace (containing Cargo.toml).
    /// `staging_dir` is where extension binaries are built.
    pub fn new(workspace_dir: PathBuf, staging_dir: PathBuf, command_timeout: Duration) -> Self {
        Self {
            workspace_dir,
            staging_dir,
            command_timeout,
            editor_state: EditorState::default(),
            workers: HashMap::new(),
            retiring: Vec::new(),
            inbound: InboundQueue::new(),
            pending_build: None,
            candidate: None,
            events: Vec::new(),
            next_worker_id: 1,
            next_build_generation: 1,
            shutting_down: false,
            log_limiter: RateWindow::new(LOG_LIMIT_PER_WINDOW, RATE_WINDOW),
        }
    }

    pub fn workspace_dir(&self) -> &Path {
        &self.workspace_dir
    }

    pub fn staging_dir(&self) -> &Path {
        &self.staging_dir
    }

    pub fn set_editor_state(&mut self, state: EditorState) {
        self.editor_state = state;
    }

    /// True while a Cargo build or candidate-generation initialization is in flight.
    pub fn is_building(&self) -> bool {
        self.pending_build.is_some() || self.candidate.is_some()
    }

    /// Begin loading extensions in the background at startup (if a workspace exists).
    /// Never blocks.
    pub fn start_startup(&mut self) {
        if !self.manifest_path().is_file() {
            return;
        }
        let _ = self.begin_rebuild();
    }

    /// Compile the extension workspace in a background thread, then swap workers on
    /// success. Previous workers stay active if compilation fails. Never blocks.
    pub fn begin_rebuild(&mut self) -> Result<(), HostError> {
        let workspace_dir = self.workspace_dir.clone();
        self.begin_rebuild_with_workspace(workspace_dir)
    }

    /// Compile `workspace_dir` as a candidate extension environment. The configured
    /// workspace and active workers change only after all candidate workers initialize.
    /// A missing manifest is rejected immediately; a concurrent build is ignored.
    pub fn begin_rebuild_with_workspace(
        &mut self,
        workspace_dir: PathBuf,
    ) -> Result<(), HostError> {
        let manifest = workspace_dir.join("Cargo.toml");
        if !manifest.is_file() {
            return Err(HostError::NoWorkspace(manifest));
        }
        if self.shutting_down {
            return Err(HostError::Busy(
                "extension host is shutting down".to_string(),
            ));
        }
        if self.pending_build.is_some() || self.candidate.is_some() {
            return Err(HostError::Busy(
                "an extension build or candidate initialization is already in progress".to_string(),
            ));
        }
        let generation = self.next_build_generation;
        self.next_build_generation = self.next_build_generation.wrapping_add(1);
        let (tx, rx) = mpsc::sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_flag = Arc::clone(&cancel);
        let build_workspace = workspace_dir.clone();
        let staging_dir = self.staging_dir.clone();
        let spawn_result = thread::Builder::new()
            .name(format!("lugide-ext-build-{generation}"))
            .spawn(move || {
                let result = run_build(&build_workspace, &staging_dir, generation, cancel_flag);
                let _ = tx.send(result);
            });
        let handle = match spawn_result {
            Ok(handle) => handle,
            Err(error) => {
                return Err(HostError::Io(format!(
                    "failed to spawn extension build thread: {error}"
                )))
            }
        };
        self.pending_build = Some(PendingBuild {
            rx,
            workspace_dir,
            generation,
            cancel,
            handle: Some(handle),
        });
        push_host_event(&mut self.events, HostEvent::BuildStarted);
        Ok(())
    }

    /// Collect host events (non-blocking).
    pub fn poll(&mut self) -> Vec<HostEvent> {
        let mut out = std::mem::take(&mut self.events);
        if self.shutting_down {
            return out;
        }
        self.drain_build(&mut out);
        self.drain_inbound(&mut out);
        self.check_deadlines(&mut out);
        self.poll_retiring();
        out
    }

    /// Answer a `HostRequest` previously emitted with the same extension/request_id.
    pub fn respond(
        &mut self,
        extension: &str,
        request_id: u64,
        result: Result<serde_json::Value, String>,
    ) {
        if self.shutting_down {
            return;
        }
        let mut out = std::mem::take(&mut self.events);
        self.respond_inner(extension, request_id, result, &mut out);
        self.events = out;
    }

    fn respond_inner(
        &mut self,
        extension: &str,
        request_id: u64,
        result: Result<serde_json::Value, String>,
        out: &mut Vec<HostEvent>,
    ) {
        let worker_id = self
            .workers
            .values()
            .find(|worker| {
                worker.committed
                    && matches!(worker.phase, WorkerPhase::Ready)
                    && worker.name == extension
                    && worker.pending_requests.contains_key(&request_id)
            })
            .map(|worker| worker.id);
        let Some(worker_id) = worker_id else {
            return;
        };
        if let Some(worker) = self.workers.get_mut(&worker_id) {
            worker.pending_requests.remove(&request_id);
        }
        let line = match result {
            Ok(value) => json!({ "jsonrpc": "2.0", "id": request_id, "result": value }).to_string(),
            Err(message) => response_error_line(request_id, &message),
        };
        self.send_response(worker_id, line, out);
    }

    /// Invoke an extension command by name. Returns false if no extension owns it.
    /// Completion is reported asynchronously via `HostEvent::CommandFinished`.
    pub fn invoke_command(&mut self, command: &str, args: &[String]) -> bool {
        if self.shutting_down {
            return false;
        }
        let mut candidates: Vec<(String, u64)> = self
            .workers
            .values()
            .filter(|worker| {
                worker.committed
                    && matches!(worker.phase, WorkerPhase::Ready)
                    && worker.commands.iter().any(|item| item.name == command)
            })
            .map(|worker| (worker.name.clone(), worker.id))
            .collect();
        candidates.sort();
        let Some(worker_id) = candidates.first().map(|(_, id)| *id) else {
            return false;
        };
        let mut out = std::mem::take(&mut self.events);
        let state = self.editor_state.clone();
        let timeout = self.command_timeout;
        let prepared = {
            let Some(worker) = self.workers.get_mut(&worker_id) else {
                self.events = out;
                return false;
            };
            if worker.pending_commands.len() >= MAX_PENDING_COMMANDS_PER_WORKER {
                let name = worker.name.clone();
                push_host_event(
                    &mut out,
                    HostEvent::CommandFinished {
                        extension: name,
                        command: command.to_string(),
                        result: Err("extension is busy: too many pending commands".to_string()),
                    },
                );
                self.events = out;
                return true;
            }
            let id = worker.next_request_id;
            worker.next_request_id = worker.next_request_id.wrapping_add(1);
            if worker.next_request_id < 2 {
                worker.next_request_id = 2;
            }
            let line = json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "invoke_command",
                "params": { "name": command, "args": args, "state": state }
            })
            .to_string();
            if line.len() > MAX_MESSAGE_BYTES {
                let name = worker.name.clone();
                push_host_event(
                    &mut out,
                    HostEvent::CommandFinished {
                        extension: name,
                        command: command.to_string(),
                        result: Err("command arguments exceed maximum message size".to_string()),
                    },
                );
                self.events = out;
                return true;
            }
            worker.pending_commands.insert(
                id,
                PendingCommand {
                    name: command.to_string(),
                    deadline: Instant::now() + timeout,
                },
            );
            line
        };
        self.send_critical(worker_id, prepared, &mut out);
        self.events = out;
        true
    }

    /// Dispatch an editor event to subscribed extensions. Never blocks.
    pub fn dispatch_event(&mut self, event: &Event) {
        if self.shutting_down {
            return;
        }
        let line = event_line(event, &self.editor_state);
        let mut out = std::mem::take(&mut self.events);
        let worker_ids: Vec<u64> = self
            .workers
            .values()
            .filter(|worker| {
                worker.committed
                    && matches!(worker.phase, WorkerPhase::Ready)
                    && worker.subscriptions.iter().any(|name| name == &event.name)
            })
            .map(|worker| worker.id)
            .collect();
        for worker_id in worker_ids {
            let Some((has_pending, committed)) = self.workers.get(&worker_id).map(|worker| {
                (
                    !worker.pending_commands.is_empty() || !worker.pending_requests.is_empty(),
                    worker.committed,
                )
            }) else {
                continue;
            };
            if !committed {
                continue;
            }
            if has_pending {
                self.push_deferred_event(worker_id, event.clone(), &mut out);
                continue;
            }
            let result = match self.workers.get(&worker_id) {
                Some(worker) => worker.send_event_line(line.clone()),
                None => continue,
            };
            match result {
                Ok(()) => {}
                Err(WorkerSendError::Closed) => {
                    // The reader/writer closure path reports the closed worker.
                }
                Err(error) => {
                    let name = self
                        .workers
                        .get(&worker_id)
                        .map(|worker| worker.name.clone())
                        .unwrap_or_default();
                    self.push_log(
                        &mut out,
                        format!(
                            "extension {name}: dropped event '{}' ({})",
                            event.name,
                            error.describe()
                        ),
                    );
                }
            }
        }
        self.events = out;
    }

    pub fn active_extensions(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .workers
            .values()
            .filter(|worker| worker.committed && matches!(worker.phase, WorkerPhase::Ready))
            .map(|worker| worker.name.clone())
            .collect();
        names.sort();
        names
    }

    /// Stop all workers. Any in-flight background build is cancelled and its thread is
    /// detached; its result is discarded on exit.
    pub fn shutdown(&mut self) {
        if self.shutting_down {
            return;
        }
        self.shutting_down = true;
        self.inbound.close();
        if let Some(mut pending) = self.pending_build.take() {
            pending.cancel.store(true, Ordering::Relaxed);
            // Wait for the build thread to observe cancellation and terminate
            // its Cargo process group within a bounded shutdown budget.
            let finished = matches!(
                pending.rx.recv_timeout(Duration::from_millis(1200)),
                Ok(_) | Err(RecvTimeoutError::Disconnected)
            );
            if finished {
                if let Some(handle) = pending.handle.take() {
                    let _ = handle.join();
                }
            }
        }
        self.candidate = None;
        let workers: Vec<Worker> = self.workers.drain().map(|(_, worker)| worker).collect();
        for worker in workers {
            worker.terminate();
        }
        for mut worker in self.retiring.drain(..) {
            worker.force_finish();
        }
        self.events.clear();
    }

    fn manifest_path(&self) -> PathBuf {
        self.workspace_dir.join("Cargo.toml")
    }

    fn push_log(&mut self, out: &mut Vec<HostEvent>, message: String) {
        let now = Instant::now();
        if let Some(suppressed) = self.log_limiter.allow(now) {
            let message = if suppressed > 0 {
                format!("{message} ({suppressed} similar log message(s) suppressed)")
            } else {
                message
            };
            push_host_event(out, HostEvent::Log { message });
        }
    }

    fn drain_build(&mut self, out: &mut Vec<HostEvent>) {
        let received = match &self.pending_build {
            Some(pending) => match pending.rx.try_recv() {
                Ok(result) => Some(Some(result)),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(None),
            },
            None => None,
        };
        let Some(received) = received else {
            return;
        };
        let mut pending = self.pending_build.take();
        if let Some(pending) = pending.as_mut() {
            if let Some(handle) = pending.handle.take() {
                let _ = handle.join();
            }
        }
        match received {
            Some(result) => {
                if let Some(pending) = pending {
                    if pending.generation != result.generation
                        || pending.workspace_dir != result.workspace_dir
                    {
                        let message = "extension build result did not match the requested workspace/generation".to_string();
                        push_host_event(
                            out,
                            HostEvent::BuildFinished(RebuildOutcome {
                                success: false,
                                output: message.clone(),
                                errors: vec![message],
                            }),
                        );
                        return;
                    }
                }
                self.finish_build(result, out);
            }
            None => {
                let message = match pending {
                    Some(pending) => format!(
                        "extension build thread terminated unexpectedly while building {}",
                        pending.workspace_dir.display()
                    ),
                    None => "extension build thread terminated unexpectedly".to_string(),
                };
                push_host_event(
                    out,
                    HostEvent::BuildFinished(RebuildOutcome {
                        success: false,
                        output: message.clone(),
                        errors: vec![message],
                    }),
                );
            }
        }
    }

    fn finish_build(&mut self, result: BuildResult, out: &mut Vec<HostEvent>) {
        let BuildResult {
            outcome,
            binaries,
            warnings,
            workspace_dir,
            generation,
        } = result;
        for warning in warnings {
            self.push_log(out, warning);
        }
        if !outcome.success {
            push_host_event(out, HostEvent::BuildFinished(outcome));
            return;
        }
        let mut binaries = binaries;
        binaries.sort();
        if binaries.len() > MAX_EXTENSION_BINARIES {
            let extra = binaries.len() - MAX_EXTENSION_BINARIES;
            binaries.truncate(MAX_EXTENSION_BINARIES);
            self.push_log(
                out,
                format!(
                    "extension binary limit ({MAX_EXTENSION_BINARIES}) exceeded; ignoring {extra} additional binaries"
                ),
            );
        }
        if binaries.is_empty() {
            self.commit_generation(workspace_dir, &[], outcome, out);
            return;
        }
        let deadline = Instant::now() + self.command_timeout;
        self.candidate = Some(CandidateGeneration {
            generation,
            workspace_dir,
            worker_ids: Vec::new(),
            deadline,
            outcome,
        });
        for binary in binaries {
            match self.spawn_candidate_worker(binary, generation, out) {
                Ok(Some(worker_id)) => {
                    if let Some(candidate) = self.candidate.as_mut() {
                        candidate.worker_ids.push(worker_id);
                    }
                }
                Ok(None) => {}
                Err((extension, message)) => {
                    self.fail_candidate_generation(None, &extension, message, out);
                    return;
                }
            }
        }
        if self.candidate_workers_all_ready() {
            self.commit_candidate(out);
        }
    }

    fn spawn_candidate_worker(
        &mut self,
        binary: PathBuf,
        generation: u64,
        out: &mut Vec<HostEvent>,
    ) -> Result<Option<u64>, (String, String)> {
        let Some(name) = binary
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(str::to_string)
        else {
            self.push_log(
                out,
                format!(
                    "ignoring extension binary with non-UTF-8 name: {}",
                    binary.display()
                ),
            );
            return Ok(None);
        };
        if self
            .workers
            .values()
            .any(|worker| worker.generation == generation && worker.name == name)
        {
            self.push_log(
                out,
                format!("ignoring duplicate extension binary name: {name}"),
            );
            return Ok(None);
        }
        let id = self.next_worker_id;
        self.next_worker_id = self.next_worker_id.wrapping_add(1);
        let init_deadline = Instant::now() + self.command_timeout;
        let worker = match Worker::spawn(
            id,
            name.clone(),
            binary,
            generation,
            Arc::clone(&self.inbound),
            init_deadline,
        ) {
            Ok(worker) => worker,
            Err(message) => return Err((name, message)),
        };
        let initialize = json!({
            "jsonrpc": "2.0",
            "id": INITIALIZE_REQUEST_ID,
            "method": "initialize",
            "params": {
                "protocol_version": PROTOCOL_VERSION,
                "protocol_versions": SUPPORTED_PROTOCOL_VERSIONS,
                "state": &self.editor_state
            }
        })
        .to_string();
        if let Err(error) = worker.send_critical_line(initialize) {
            worker.terminate();
            return Err((
                name.clone(),
                format!(
                    "failed to send initialize request to extension {name}: {}",
                    error.describe()
                ),
            ));
        }
        self.workers.insert(id, worker);
        Ok(Some(id))
    }

    fn candidate_workers_all_ready(&self) -> bool {
        match &self.candidate {
            Some(candidate) => candidate.worker_ids.iter().all(|id| {
                self.workers
                    .get(id)
                    .map(|worker| matches!(worker.phase, WorkerPhase::Ready))
                    .unwrap_or(false)
            }),
            None => false,
        }
    }

    fn commit_candidate(&mut self, out: &mut Vec<HostEvent>) {
        let Some(candidate) = self.candidate.take() else {
            return;
        };
        let CandidateGeneration {
            generation: _generation,
            workspace_dir,
            worker_ids,
            deadline: _,
            outcome,
        } = candidate;
        self.commit_generation(workspace_dir, &worker_ids, outcome, out);
    }

    fn commit_generation(
        &mut self,
        workspace_dir: PathBuf,
        worker_ids: &[u64],
        outcome: RebuildOutcome,
        out: &mut Vec<HostEvent>,
    ) {
        self.candidate = None;
        let now = Instant::now();
        let candidate_ids: HashSet<u64> = worker_ids.iter().copied().collect();
        let stale_ids: Vec<u64> = self
            .workers
            .keys()
            .filter(|id| !candidate_ids.contains(id))
            .copied()
            .collect();
        for id in stale_ids {
            let Some(mut worker) = self.workers.remove(&id) else {
                continue;
            };
            if worker.committed {
                let name = worker.name.clone();
                let pending: Vec<PendingCommand> = std::mem::take(&mut worker.pending_commands)
                    .into_values()
                    .collect();
                for pending in pending {
                    push_host_event(
                        out,
                        HostEvent::CommandFinished {
                            extension: name.clone(),
                            command: pending.name,
                            result: Err("extension reloaded".to_string()),
                        },
                    );
                }
                self.retiring.push(worker.retire(now));
            } else {
                worker.terminate();
            }
        }
        for id in worker_ids {
            if let Some(worker) = self.workers.get_mut(id) {
                worker.committed = true;
            }
        }
        self.workspace_dir = workspace_dir;
        let snapshot = self.registrations_snapshot();
        push_host_event(out, HostEvent::Registrations(snapshot));
        push_host_event(out, HostEvent::BuildFinished(outcome));
    }

    fn fail_candidate_generation(
        &mut self,
        failed_worker_id: Option<u64>,
        extension: &str,
        message: String,
        out: &mut Vec<HostEvent>,
    ) {
        let Some(candidate) = self.candidate.take() else {
            if let Some(id) = failed_worker_id {
                if let Some(worker) = self.workers.remove(&id) {
                    worker.terminate();
                }
            }
            push_host_event(
                out,
                HostEvent::ExtensionCrashed {
                    extension: extension.to_string(),
                    message: message.clone(),
                },
            );
            push_host_event(
                out,
                HostEvent::BuildFinished(RebuildOutcome {
                    success: false,
                    output: message.clone(),
                    errors: vec![message],
                }),
            );
            return;
        };
        let generation = candidate.generation;
        let mut terminated = 0usize;
        for id in candidate.worker_ids {
            if let Some(worker) = self.workers.remove(&id) {
                worker.terminate();
                terminated += 1;
            }
        }
        if let Some(id) = failed_worker_id {
            if let Some(worker) = self.workers.remove(&id) {
                worker.terminate();
                terminated += 1;
            }
        }
        push_host_event(
            out,
            HostEvent::ExtensionCrashed {
                extension: extension.to_string(),
                message: message.clone(),
            },
        );
        self.push_log(
            out,
            format!(
                "extension candidate generation {generation} failed; terminated {terminated} candidate worker(s); previous extensions remain active"
            ),
        );
        let mut final_output = candidate.outcome.output;
        if !final_output.is_empty() && !final_output.ends_with('\n') {
            final_output.push('\n');
        }
        final_output.push_str(&format!(
            "Candidate extension initialization failed: {}\n",
            message
        ));
        push_host_event(
            out,
            HostEvent::BuildFinished(RebuildOutcome {
                success: false,
                output: final_output,
                errors: vec![message],
            }),
        );
    }

    fn drain_inbound(&mut self, out: &mut Vec<HostEvent>) {
        let mut batch = Vec::with_capacity(MAX_INBOUND_MESSAGES_PER_POLL);
        self.inbound.try_pop_bounded(
            MAX_INBOUND_MESSAGES_PER_POLL,
            MAX_INBOUND_BYTES_PER_POLL,
            &mut batch,
        );
        for message in batch {
            self.handle_inbound(message, out);
        }
    }

    fn handle_inbound(&mut self, message: WorkerInbound, out: &mut Vec<HostEvent>) {
        match message {
            WorkerInbound::Malformed {
                worker_id,
                extension,
                error,
            } => {
                if self.workers.contains_key(&worker_id) {
                    self.push_log(
                        out,
                        format!("extension {extension}: ignoring malformed message: {error}"),
                    );
                }
            }
            WorkerInbound::Message {
                worker_id,
                extension,
                value,
            } => {
                if self.workers.contains_key(&worker_id) {
                    self.handle_worker_message(worker_id, &extension, value, out);
                }
            }
            WorkerInbound::Closed {
                worker_id,
                extension,
                reason,
            } => {
                let Some(committed) = self.workers.get(&worker_id).map(|worker| worker.committed)
                else {
                    return;
                };
                if committed {
                    self.handle_worker_closed(worker_id, &extension, &reason, out);
                } else {
                    let name = self
                        .workers
                        .get(&worker_id)
                        .map(|worker| worker.name.clone())
                        .unwrap_or(extension);
                    self.fail_candidate_generation(
                        Some(worker_id),
                        &name,
                        format!("extension process exited during initialization ({reason})"),
                        out,
                    );
                }
            }
        }
    }

    fn handle_worker_message(
        &mut self,
        worker_id: u64,
        extension: &str,
        value: Value,
        out: &mut Vec<HostEvent>,
    ) {
        if !value.is_object() {
            self.push_log(
                out,
                format!("extension {extension}: ignoring non-object message"),
            );
            return;
        }
        let id = value.get("id").cloned();
        let method = match value.get("method") {
            None => None,
            Some(Value::String(method)) => Some(method.clone()),
            Some(_) => {
                self.push_log(
                    out,
                    format!("extension {extension}: ignoring message with non-string method"),
                );
                return;
            }
        };
        match method.as_deref() {
            Some(method) => {
                let params = value.get("params").cloned().unwrap_or(Value::Null);
                match method {
                    "register_command" => self.handle_register_command(worker_id, &params, out),
                    "register_mapping" => self.handle_register_mapping(worker_id, &params, out),
                    "subscribe" => self.handle_subscribe(worker_id, &params, out),
                    "notify" => self.handle_notify(worker_id, &params, out),
                    "get_active_buffer_text" | "apply_edits" | "request_action" => self
                        .handle_worker_request(
                            worker_id,
                            extension,
                            method,
                            &params,
                            id.as_ref(),
                            out,
                        ),
                    other => {
                        if let Some(request_id) = id.as_ref().and_then(Value::as_u64) {
                            let line = response_error_line(
                                request_id,
                                &format!("unknown method: {other}"),
                            );
                            self.send_response(worker_id, line, out);
                        } else {
                            self.push_log(
                                out,
                                format!(
                                    "extension {extension}: ignoring request for unknown method '{other}' without numeric id"
                                ),
                            );
                        }
                    }
                }
            }
            None => match id {
                Some(id) if id.is_u64() => {
                    self.handle_worker_response(worker_id, extension, &value, out)
                }
                Some(_) => self.push_log(
                    out,
                    format!("extension {extension}: ignoring response with non-numeric id"),
                ),
                None => self.push_log(
                    out,
                    format!("extension {extension}: ignoring message without method or id"),
                ),
            },
        }
    }

    fn handle_register_command(
        &mut self,
        worker_id: u64,
        params: &Value,
        out: &mut Vec<HostEvent>,
    ) {
        let Some(worker_name) = self
            .workers
            .get(&worker_id)
            .map(|worker| worker.name.clone())
        else {
            return;
        };
        let Some(params) = params.as_object() else {
            self.push_log(
                out,
                format!(
                    "extension {worker_name}: ignoring register_command with non-object params"
                ),
            );
            return;
        };
        let name = match field_str(params, "name") {
            Ok(value) => value,
            Err(error) => {
                self.push_log(
                    out,
                    format!("extension {worker_name}: ignoring register_command: {error}"),
                );
                return;
            }
        };
        let description = match field_str(params, "description") {
            Ok(value) => value.to_string(),
            Err(error) => {
                self.push_log(
                    out,
                    format!("extension {worker_name}: ignoring register_command: {error}"),
                );
                return;
            }
        };
        if name.is_empty() {
            self.push_log(
                out,
                "ignoring command registration with empty name".to_string(),
            );
            return;
        }
        let mut limit_reached = false;
        let ready;
        {
            let Some(worker) = self.workers.get_mut(&worker_id) else {
                return;
            };
            let registration = ExtensionCommandRegistration {
                extension: worker.name.clone(),
                name: name.to_string(),
                description,
            };
            if let Some(existing) = worker.commands.iter_mut().find(|item| item.name == name) {
                *existing = registration;
            } else if worker.commands.len() >= MAX_COMMANDS_PER_WORKER {
                limit_reached = true;
            } else {
                worker.commands.push(registration);
            }
            ready = worker.committed && matches!(worker.phase, WorkerPhase::Ready);
        }
        if limit_reached {
            self.push_log(
                out,
                format!(
                    "extension {worker_name}: command registration limit ({MAX_COMMANDS_PER_WORKER}) reached; ignoring '{name}'"
                ),
            );
            return;
        }
        if ready {
            let snapshot = self.registrations_snapshot();
            push_host_event(out, HostEvent::Registrations(snapshot));
        }
    }

    fn handle_register_mapping(
        &mut self,
        worker_id: u64,
        params: &Value,
        out: &mut Vec<HostEvent>,
    ) {
        let Some(worker_name) = self
            .workers
            .get(&worker_id)
            .map(|worker| worker.name.clone())
        else {
            return;
        };
        let Some(params) = params.as_object() else {
            self.push_log(
                out,
                format!(
                    "extension {worker_name}: ignoring register_mapping with non-object params"
                ),
            );
            return;
        };
        let mode = match field_str(params, "mode") {
            Ok(value) => value.to_string(),
            Err(error) => {
                self.push_log(
                    out,
                    format!("extension {worker_name}: ignoring register_mapping: {error}"),
                );
                return;
            }
        };
        let lhs = match field_str(params, "lhs") {
            Ok(value) => value.to_string(),
            Err(error) => {
                self.push_log(
                    out,
                    format!("extension {worker_name}: ignoring register_mapping: {error}"),
                );
                return;
            }
        };
        let rhs = match field_str(params, "rhs") {
            Ok(value) => value.to_string(),
            Err(error) => {
                self.push_log(
                    out,
                    format!("extension {worker_name}: ignoring register_mapping: {error}"),
                );
                return;
            }
        };
        let recursive = match field_bool(params, "recursive") {
            Ok(value) => value,
            Err(error) => {
                self.push_log(
                    out,
                    format!("extension {worker_name}: ignoring register_mapping: {error}"),
                );
                return;
            }
        };
        if lhs.is_empty() {
            self.push_log(
                out,
                "ignoring mapping registration with empty lhs".to_string(),
            );
            return;
        }
        let mut limit_reached = false;
        let ready;
        {
            let Some(worker) = self.workers.get_mut(&worker_id) else {
                return;
            };
            let registration = ExtensionMappingRegistration {
                extension: worker.name.clone(),
                mode: mode.clone(),
                lhs: lhs.clone(),
                rhs,
                recursive,
            };
            if let Some(existing) = worker
                .mappings
                .iter_mut()
                .find(|item| item.mode == mode && item.lhs == lhs)
            {
                *existing = registration;
            } else if worker.mappings.len() >= MAX_MAPPINGS_PER_WORKER {
                limit_reached = true;
            } else {
                worker.mappings.push(registration);
            }
            ready = worker.committed && matches!(worker.phase, WorkerPhase::Ready);
        }
        if limit_reached {
            self.push_log(
                out,
                format!(
                    "extension {worker_name}: mapping registration limit ({MAX_MAPPINGS_PER_WORKER}) reached; ignoring '{mode} {lhs}'"
                ),
            );
            return;
        }
        if ready {
            let snapshot = self.registrations_snapshot();
            push_host_event(out, HostEvent::Registrations(snapshot));
        }
    }

    fn handle_subscribe(&mut self, worker_id: u64, params: &Value, out: &mut Vec<HostEvent>) {
        let Some(worker_name) = self
            .workers
            .get(&worker_id)
            .map(|worker| worker.name.clone())
        else {
            return;
        };
        let Some(params) = params.as_object() else {
            self.push_log(
                out,
                format!("extension {worker_name}: ignoring subscribe with non-object params"),
            );
            return;
        };
        let event = match field_str(params, "event") {
            Ok(value) => value.to_string(),
            Err(error) => {
                self.push_log(
                    out,
                    format!("extension {worker_name}: ignoring subscribe: {error}"),
                );
                return;
            }
        };
        if event.is_empty() {
            return;
        }
        let mut changed = false;
        let mut limit_reached = false;
        let ready;
        {
            let Some(worker) = self.workers.get_mut(&worker_id) else {
                return;
            };
            if !worker.subscriptions.iter().any(|item| item == &event) {
                if worker.subscriptions.len() >= MAX_SUBSCRIPTIONS_PER_WORKER {
                    limit_reached = true;
                } else {
                    worker.subscriptions.push(event.clone());
                    changed = true;
                }
            }
            ready = worker.committed && matches!(worker.phase, WorkerPhase::Ready);
        }
        if limit_reached {
            self.push_log(
                out,
                format!(
                    "extension {worker_name}: subscription limit ({MAX_SUBSCRIPTIONS_PER_WORKER}) reached; ignoring '{event}'"
                ),
            );
            return;
        }
        if ready && changed {
            let snapshot = self.registrations_snapshot();
            push_host_event(out, HostEvent::Registrations(snapshot));
        }
    }

    fn handle_notify(&mut self, worker_id: u64, params: &Value, out: &mut Vec<HostEvent>) {
        let (name, committed_ready, allowed) = {
            let Some(worker) = self.workers.get_mut(&worker_id) else {
                return;
            };
            let name = worker.name.clone();
            let committed_ready = worker.committed && matches!(worker.phase, WorkerPhase::Ready);
            let allowed = if committed_ready {
                worker.notify_limiter.allow(Instant::now())
            } else {
                None
            };
            (name, committed_ready, allowed)
        };
        if !committed_ready {
            return;
        }
        let Some(suppressed) = allowed else {
            return;
        };
        if suppressed > 0 {
            self.push_log(
                out,
                format!("extension {name}: {suppressed} notification(s) suppressed by rate limit"),
            );
        }
        let Some(params) = params.as_object() else {
            self.push_log(
                out,
                format!("extension {name}: ignoring notify with non-object params"),
            );
            return;
        };
        let level = match params.get("level") {
            Some(value) => match serde_json::from_value::<LogLevel>(value.clone()) {
                Ok(level) => level,
                Err(_) => {
                    self.push_log(out, format!("extension {name}: invalid notify level"));
                    LogLevel::Info
                }
            },
            None => LogLevel::Info,
        };
        let message = match params.get("message") {
            Some(Value::String(value)) => value.clone(),
            None => String::new(),
            Some(_) => {
                self.push_log(
                    out,
                    format!("extension {name}: ignoring notify with non-string message"),
                );
                return;
            }
        };
        let message = truncate_utf8(&message, MAX_NOTIFY_BYTES);
        push_host_event(
            out,
            HostEvent::Notification {
                extension: name,
                level,
                message,
            },
        );
    }

    fn handle_worker_request(
        &mut self,
        worker_id: u64,
        extension: &str,
        method: &str,
        params: &Value,
        id: Option<&Value>,
        out: &mut Vec<HostEvent>,
    ) {
        let Some((committed, worker_name)) = self
            .workers
            .get(&worker_id)
            .map(|worker| (worker.committed, worker.name.clone()))
        else {
            return;
        };
        if !committed {
            if let Some(request_id) = id.and_then(Value::as_u64) {
                let line = response_error_line(request_id, "extension is still initializing");
                self.send_response(worker_id, line, out);
            } else {
                self.push_log(
                    out,
                    format!(
                        "extension {worker_name}: request {method} during initialization without numeric id ignored"
                    ),
                );
            }
            return;
        }
        let Some(request_id) = id.and_then(Value::as_u64) else {
            self.push_log(
                out,
                format!("extension {extension}: request {method} without numeric id ignored"),
            );
            return;
        };
        let duplicate = self
            .workers
            .get(&worker_id)
            .map(|worker| worker.pending_requests.contains_key(&request_id))
            .unwrap_or(false);
        if duplicate {
            let line =
                response_error_line(request_id, &format!("duplicate request id {request_id}"));
            self.send_response(worker_id, line, out);
            return;
        }
        let params_bytes = serde_json::to_string(params)
            .map(|text| text.len())
            .unwrap_or(usize::MAX);
        if params_bytes > MAX_REQUEST_PARAMS_BYTES {
            let line = response_error_line(request_id, "request params exceed maximum size");
            self.send_response(worker_id, line, out);
            return;
        }
        let parsed = match method {
            "get_active_buffer_text" => Ok(HostRequest::GetActiveBufferText),
            "apply_edits" => {
                let edits_value = params.get("edits").cloned().unwrap_or(Value::Null);
                match edits_value.as_array() {
                    Some(items) if items.len() > MAX_EDITS_PER_REQUEST => {
                        Err(format!("too many edits (maximum {MAX_EDITS_PER_REQUEST})"))
                    }
                    None => Err("invalid apply_edits params: edits must be an array".to_string()),
                    Some(_) => serde_json::from_value::<Vec<TextEdit>>(edits_value)
                        .map(|edits| HostRequest::ApplyEdits { edits })
                        .map_err(|error| format!("invalid apply_edits params: {error}")),
                }
            }
            "request_action" => serde_json::from_value::<EditorActionRequest>(
                params.get("action").cloned().unwrap_or(Value::Null),
            )
            .map(|action| HostRequest::RequestAction { action })
            .map_err(|error| format!("invalid request_action params: {error}")),
            other => Err(format!("unknown method: {other}")),
        };
        let request = match parsed {
            Ok(request) => request,
            Err(message) => {
                let message = truncate_utf8(&message, MAX_NOTIFY_BYTES);
                let line = response_error_line(request_id, &message);
                self.send_response(worker_id, line, out);
                return;
            }
        };
        let at_cap = self
            .workers
            .get(&worker_id)
            .map(|worker| worker.pending_requests.len() >= MAX_PENDING_REQUESTS_PER_WORKER)
            .unwrap_or(true);
        if at_cap {
            let line = response_error_line(request_id, "too many pending host requests");
            self.send_response(worker_id, line, out);
            return;
        }
        let deadline = Instant::now() + self.command_timeout;
        let Some(worker) = self.workers.get_mut(&worker_id) else {
            return;
        };
        worker
            .pending_requests
            .insert(request_id, PendingWorkerRequest { deadline });
        let worker_name = worker.name.clone();
        push_host_event(
            out,
            HostEvent::Request {
                extension: worker_name,
                request_id,
                request,
            },
        );
    }

    fn handle_worker_response(
        &mut self,
        worker_id: u64,
        extension: &str,
        value: &Value,
        out: &mut Vec<HostEvent>,
    ) {
        let Some(response_id) = value.get("id").and_then(Value::as_u64) else {
            self.push_log(
                out,
                format!("extension {extension}: ignoring response without numeric id"),
            );
            return;
        };
        let error_value = value.get("error").filter(|error| !error.is_null());
        let has_result = value.get("result").is_some();
        let has_error = error_value.is_some();
        if !has_result && !has_error {
            self.push_log(
                out,
                format!("extension {extension}: ignoring response without result or error"),
            );
            return;
        }
        let error_message = error_value.map(|error| {
            error
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| error.to_string())
        });
        let result_value = value.get("result").cloned().unwrap_or(Value::Null);
        let Some((worker_name, committed, initializing, init_request_id)) =
            self.workers.get(&worker_id).map(|worker| {
                (
                    worker.name.clone(),
                    worker.committed,
                    matches!(worker.phase, WorkerPhase::Initializing),
                    worker.init_request_id,
                )
            })
        else {
            return;
        };
        if initializing {
            if response_id != init_request_id {
                self.push_log(
                    out,
                    format!(
                        "extension {worker_name}: unexpected response id {response_id} during initialization"
                    ),
                );
                return;
            }
            if let Some(message) = error_message {
                let message = format!("extension failed to initialize: {message}");
                if committed {
                    self.fail_worker(worker_id, message, out);
                } else {
                    self.fail_candidate_generation(Some(worker_id), &worker_name, message, out);
                }
                return;
            }
            let reported = result_value.get("protocol_version").and_then(Value::as_u64);
            match reported {
                Some(version) if version == u64::from(PROTOCOL_VERSION) => {}
                Some(version) => {
                    let supported = SUPPORTED_PROTOCOL_VERSIONS
                        .iter()
                        .map(|item| item.to_string())
                        .collect::<Vec<_>>()
                        .join(", ");
                    let is_supported = u32::try_from(version)
                        .ok()
                        .map(|version| SUPPORTED_PROTOCOL_VERSIONS.contains(&version))
                        .unwrap_or(false);
                    let message = if is_supported {
                        format!(
                            "extension selected protocol version {version}, but host expects {PROTOCOL_VERSION}"
                        )
                    } else {
                        format!(
                            "incompatible extension protocol version {version} (host supports: [{supported}])"
                        )
                    };
                    if committed {
                        self.fail_worker(worker_id, message, out);
                    } else {
                        self.fail_candidate_generation(Some(worker_id), &worker_name, message, out);
                    }
                    return;
                }
                None => {
                    let message =
                        "extension initialize response omitted protocol_version".to_string();
                    if committed {
                        self.fail_worker(worker_id, message, out);
                    } else {
                        self.fail_candidate_generation(Some(worker_id), &worker_name, message, out);
                    }
                    return;
                }
            }
            if let Some(worker) = self.workers.get_mut(&worker_id) {
                worker.phase = WorkerPhase::Ready;
            }
            if committed {
                let snapshot = self.registrations_snapshot();
                push_host_event(out, HostEvent::Registrations(snapshot));
            } else if self.candidate_workers_all_ready() {
                self.commit_candidate(out);
            }
            return;
        }
        if !committed {
            self.push_log(
                out,
                format!(
                    "extension {worker_name}: ignoring response id {response_id} from uncommitted candidate"
                ),
            );
            return;
        }
        let pending_command = self
            .workers
            .get_mut(&worker_id)
            .and_then(|worker| worker.pending_commands.remove(&response_id))
            .map(|pending| pending.name);
        let Some(command) = pending_command else {
            self.push_log(
                out,
                format!("extension {worker_name}: ignoring unexpected response id {response_id}"),
            );
            return;
        };
        let result = match error_message {
            Some(message) => Err(message),
            None => Ok(()),
        };
        push_host_event(
            out,
            HostEvent::CommandFinished {
                extension: worker_name,
                command,
                result,
            },
        );
        let idle = self
            .workers
            .get(&worker_id)
            .map(|worker| worker.pending_commands.is_empty() && worker.pending_requests.is_empty())
            .unwrap_or(false);
        if idle {
            self.flush_deferred_events(worker_id, out);
        }
    }

    fn handle_worker_closed(
        &mut self,
        worker_id: u64,
        extension: &str,
        reason: &str,
        out: &mut Vec<HostEvent>,
    ) {
        let Some(mut worker) = self.workers.remove(&worker_id) else {
            return;
        };
        let name = worker.name.clone();
        let tail = worker.stderr_tail();
        let pending: Vec<String> = std::mem::take(&mut worker.pending_commands)
            .into_values()
            .map(|pending| pending.name)
            .collect();
        worker.terminate();
        let mut detail = format!("extension process exited unexpectedly ({reason})");
        if !tail.is_empty() {
            detail.push_str(&format!("; stderr: {tail}"));
        }
        let _ = extension;
        push_host_event(
            out,
            HostEvent::ExtensionCrashed {
                extension: name.clone(),
                message: detail,
            },
        );
        for command in pending {
            push_host_event(
                out,
                HostEvent::CommandFinished {
                    extension: name.clone(),
                    command,
                    result: Err("extension exited".to_string()),
                },
            );
        }
        let snapshot = self.registrations_snapshot();
        push_host_event(out, HostEvent::Registrations(snapshot));
    }

    fn fail_worker(&mut self, worker_id: u64, message: String, out: &mut Vec<HostEvent>) {
        if let Some(worker) = self.workers.get(&worker_id) {
            if !worker.committed && self.candidate.is_some() {
                let name = worker.name.clone();
                self.fail_candidate_generation(Some(worker_id), &name, message, out);
                return;
            }
        }
        let Some(mut worker) = self.workers.remove(&worker_id) else {
            return;
        };
        let name = worker.name.clone();
        let pending: Vec<String> = std::mem::take(&mut worker.pending_commands)
            .into_values()
            .map(|pending| pending.name)
            .collect();
        worker.terminate();
        push_host_event(
            out,
            HostEvent::ExtensionCrashed {
                extension: name.clone(),
                message,
            },
        );
        for command in pending {
            push_host_event(
                out,
                HostEvent::CommandFinished {
                    extension: name.clone(),
                    command,
                    result: Err("extension terminated".to_string()),
                },
            );
        }
        let snapshot = self.registrations_snapshot();
        push_host_event(out, HostEvent::Registrations(snapshot));
    }

    fn fail_worker_after_send(
        &mut self,
        worker_id: u64,
        message: String,
        out: &mut Vec<HostEvent>,
    ) {
        let is_candidate = self
            .workers
            .get(&worker_id)
            .map(|worker| !worker.committed)
            .unwrap_or(false);
        if is_candidate {
            let extension = self
                .workers
                .get(&worker_id)
                .map(|worker| worker.name.clone())
                .unwrap_or_default();
            self.fail_candidate_generation(Some(worker_id), &extension, message, out);
        } else {
            self.fail_worker(worker_id, message, out);
        }
    }

    fn enqueue_critical(&mut self, worker_id: u64, line: String, out: &mut Vec<HostEvent>) -> bool {
        let result = match self.workers.get(&worker_id) {
            Some(worker) => worker.send_critical_line(line),
            None => return false,
        };
        match result {
            Ok(()) => true,
            Err(error) => {
                let message = format!(
                    "failed to send critical message to extension: {}",
                    error.describe()
                );
                self.fail_worker_after_send(worker_id, message, out);
                false
            }
        }
    }

    /// Send a command/control line. Deferred events dispatched before the new
    /// command are flushed first so the new command cannot overtake them.
    fn send_critical(&mut self, worker_id: u64, line: String, out: &mut Vec<HostEvent>) -> bool {
        self.flush_deferred_events(worker_id, out);
        self.enqueue_critical(worker_id, line, out)
    }

    /// Send a response/error line. Deferred events follow the response once the
    /// worker becomes idle instead of being placed ahead of it.
    fn send_response(&mut self, worker_id: u64, line: String, out: &mut Vec<HostEvent>) -> bool {
        if !self.enqueue_critical(worker_id, line, out) {
            return false;
        }
        let idle = self
            .workers
            .get(&worker_id)
            .map(|worker| worker.pending_commands.is_empty() && worker.pending_requests.is_empty())
            .unwrap_or(false);
        if idle {
            self.flush_deferred_events(worker_id, out);
        }
        true
    }

    fn flush_deferred_events(&mut self, worker_id: u64, out: &mut Vec<HostEvent>) {
        let events: Vec<Event> = match self.workers.get_mut(&worker_id) {
            Some(worker) => std::mem::take(&mut worker.deferred_events),
            None => return,
        };
        if events.is_empty() {
            return;
        }
        let state = self.editor_state.clone();
        let name = self
            .workers
            .get(&worker_id)
            .map(|worker| worker.name.clone())
            .unwrap_or_default();
        for event in events {
            let line = event_line(&event, &state);
            let result = match self.workers.get(&worker_id) {
                Some(worker) => worker.send_event_line(line),
                None => break,
            };
            match result {
                Ok(()) => {}
                Err(WorkerSendError::Closed) => break,
                Err(error) => {
                    self.push_log(
                        out,
                        format!(
                            "extension {name}: dropped deferred event '{}' ({})",
                            event.name,
                            error.describe()
                        ),
                    );
                }
            }
        }
    }

    fn push_deferred_event(&mut self, worker_id: u64, event: Event, out: &mut Vec<HostEvent>) {
        let coalescable = is_coalescable_event(&event.name);
        let mut dropped_name: Option<String> = None;
        let name;
        {
            let Some(worker) = self.workers.get_mut(&worker_id) else {
                return;
            };
            name = worker.name.clone();
            if coalescable {
                if let Some(existing) = worker
                    .deferred_events
                    .iter_mut()
                    .find(|item| item.name == event.name)
                {
                    *existing = event;
                    return;
                }
            }
            if worker.deferred_events.len() >= MAX_DEFERRED_EVENTS {
                let dropped = worker.deferred_events.remove(0);
                dropped_name = Some(dropped.name);
            }
            worker.deferred_events.push(event);
        }
        if let Some(dropped) = dropped_name {
            self.push_log(
                out,
                format!(
                    "extension {name}: deferred event queue full; dropped oldest event '{dropped}'"
                ),
            );
        }
    }

    fn check_deadlines(&mut self, out: &mut Vec<HostEvent>) {
        let now = Instant::now();
        let mut candidate_timeout: Option<(Option<u64>, String, String)> = None;
        if let Some(candidate) = &self.candidate {
            let expired = now >= candidate.deadline;
            let mut timed_out_worker: Option<(u64, String)> = None;
            for id in &candidate.worker_ids {
                if let Some(worker) = self.workers.get(id) {
                    if matches!(worker.phase, WorkerPhase::Initializing)
                        && now >= worker.init_deadline
                    {
                        timed_out_worker = Some((*id, worker.name.clone()));
                        break;
                    }
                }
            }
            if let Some((id, name)) = timed_out_worker {
                let message = format!("extension {name} initialization timed out during staging");
                candidate_timeout = Some((Some(id), name, message));
            } else if expired {
                let name = candidate
                    .worker_ids
                    .iter()
                    .find_map(|id| self.workers.get(id).map(|worker| worker.name.clone()))
                    .unwrap_or_else(|| "extensions".to_string());
                let message =
                    "candidate extension generation timed out during initialization".to_string();
                candidate_timeout = Some((None, name, message));
            }
        }
        if let Some((failed_id, name, message)) = candidate_timeout {
            self.fail_candidate_generation(failed_id, &name, message, out);
        }

        let mut timed_out_init: Vec<u64> = Vec::new();
        let mut timed_out_commands: Vec<(u64, Vec<u64>)> = Vec::new();
        let mut expired_requests: Vec<(u64, Vec<u64>)> = Vec::new();
        for (id, worker) in &self.workers {
            if !worker.committed {
                continue;
            }
            if matches!(worker.phase, WorkerPhase::Initializing) && now >= worker.init_deadline {
                timed_out_init.push(*id);
            }
            let expired: Vec<u64> = worker
                .pending_commands
                .iter()
                .filter(|(_, pending)| now >= pending.deadline)
                .map(|(request_id, _)| *request_id)
                .collect();
            if !expired.is_empty() {
                timed_out_commands.push((*id, expired));
            }
            let expired_reqs: Vec<u64> = worker
                .pending_requests
                .iter()
                .filter(|(_, pending)| now >= pending.deadline)
                .map(|(request_id, _)| *request_id)
                .collect();
            if !expired_reqs.is_empty() {
                expired_requests.push((*id, expired_reqs));
            }
        }
        for id in timed_out_init {
            let still_initializing = self
                .workers
                .get(&id)
                .map(|worker| worker.committed && matches!(worker.phase, WorkerPhase::Initializing))
                .unwrap_or(false);
            if still_initializing {
                self.fail_worker(id, "extension initialization timed out".to_string(), out);
            }
        }
        for (id, expired_ids) in timed_out_commands {
            let Some(mut worker) = self.workers.remove(&id) else {
                continue;
            };
            let name = worker.name.clone();
            let mut timed_out_names = Vec::new();
            let mut other_names = Vec::new();
            for (request_id, pending) in std::mem::take(&mut worker.pending_commands) {
                if expired_ids.contains(&request_id) {
                    timed_out_names.push(pending.name);
                } else {
                    other_names.push(pending.name);
                }
            }
            worker.terminate();
            push_host_event(
                out,
                HostEvent::ExtensionCrashed {
                    extension: name.clone(),
                    message: "command timed out".to_string(),
                },
            );
            for command in timed_out_names {
                push_host_event(
                    out,
                    HostEvent::CommandFinished {
                        extension: name.clone(),
                        command,
                        result: Err("timed out".to_string()),
                    },
                );
            }
            for command in other_names {
                push_host_event(
                    out,
                    HostEvent::CommandFinished {
                        extension: name.clone(),
                        command,
                        result: Err("extension terminated".to_string()),
                    },
                );
            }
            let snapshot = self.registrations_snapshot();
            push_host_event(out, HostEvent::Registrations(snapshot));
        }
        'requests: for (id, request_ids) in expired_requests {
            for request_id in request_ids {
                let removed = self
                    .workers
                    .get_mut(&id)
                    .and_then(|worker| worker.pending_requests.remove(&request_id))
                    .is_some();
                if !removed {
                    continue;
                }
                let line = response_error_line(request_id, "host request timed out");
                if !self.send_response(id, line, out) {
                    continue 'requests;
                }
            }
        }
    }

    fn poll_retiring(&mut self) {
        let now = Instant::now();
        let mut remaining = Vec::new();
        for mut worker in self.retiring.drain(..) {
            if !worker.poll(now) {
                remaining.push(worker);
            }
        }
        self.retiring = remaining;
    }

    fn registrations_snapshot(&self) -> Vec<ExtensionRegistration> {
        let mut result: Vec<ExtensionRegistration> = self
            .workers
            .values()
            .filter(|worker| worker.committed && matches!(worker.phase, WorkerPhase::Ready))
            .map(|worker| {
                let mut commands = worker.commands.clone();
                commands.sort_by(|left, right| left.name.cmp(&right.name));
                let mut mappings = worker.mappings.clone();
                mappings.sort_by(|left, right| {
                    left.mode
                        .cmp(&right.mode)
                        .then_with(|| left.lhs.cmp(&right.lhs))
                });
                let mut subscriptions = worker.subscriptions.clone();
                subscriptions.sort();
                ExtensionRegistration {
                    extension: worker.name.clone(),
                    binary: worker.binary.clone(),
                    commands,
                    mappings,
                    subscriptions,
                }
            })
            .collect();
        result.sort_by(|left, right| left.extension.cmp(&right.extension));
        result
    }
}

impl Drop for ExtensionHost {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn is_coalescable_event(name: &str) -> bool {
    matches!(name, "cursor_moved" | "buffer_changed")
}

fn field_str<'a>(params: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    match params.get(key) {
        Some(Value::String(value)) => Ok(value.as_str()),
        None => Ok(""),
        Some(_) => Err(format!("field '{key}' must be a string")),
    }
}

fn field_bool(params: &Map<String, Value>, key: &str) -> Result<bool, String> {
    match params.get(key) {
        Some(Value::Bool(value)) => Ok(*value),
        None => Ok(false),
        Some(_) => Err(format!("field '{key}' must be a boolean")),
    }
}

fn push_host_event(out: &mut Vec<HostEvent>, event: HostEvent) {
    if matches!(event, HostEvent::Registrations(_)) {
        if let Some(position) = out
            .iter()
            .rposition(|item| matches!(item, HostEvent::Registrations(_)))
        {
            out.remove(position);
            out.push(event);
            return;
        }
    }
    if out.len() < MAX_HOST_EVENTS {
        out.push(event);
        return;
    }
    let is_soft =
        |item: &HostEvent| matches!(item, HostEvent::Log { .. } | HostEvent::Notification { .. });
    if matches!(
        event,
        HostEvent::Log { .. } | HostEvent::Notification { .. }
    ) {
        if let Some(position) = out.iter().position(is_soft) {
            out.remove(position);
            out.push(event);
        }
        return;
    }
    if let Some(position) = out.iter().position(is_soft) {
        out.remove(position);
        out.push(event);
    } else {
        // Preserve critical events even if a pathological critical flood exceeds the soft cap.
        out.push(event);
    }
}

fn response_error_line(id: u64, message: &str) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": -32000, "message": message }
    })
    .to_string()
}

fn event_line(event: &Event, state: &EditorState) -> String {
    json!({
        "jsonrpc": "2.0",
        "method": "event",
        "params": { "name": &event.name, "data": &event.data, "state": state }
    })
    .to_string()
}
