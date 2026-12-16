//! Host for Rust extensions: discovery, background Cargo builds, worker lifecycle,
//! versioned IPC, registration collection, and failure recovery.

mod build;
mod worker;

use build::{run_build, BuildResult};
use lugide_extension_sdk::{
    EditorActionRequest, EditorState, Event, LogLevel, TextEdit, PROTOCOL_VERSION,
};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};
use thiserror::Error;
use worker::{
    PendingCommand, PendingWorkerRequest, RetiringWorker, Worker, WorkerInbound, WorkerPhase,
};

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
    #[error("extension host I/O error: {0}")]
    Io(String),
    #[error("extension protocol error: {0}")]
    Protocol(String),
}

#[derive(Debug)]
pub struct ExtensionHost {
    workspace_dir: PathBuf,
    staging_dir: PathBuf,
    command_timeout: Duration,
    editor_state: EditorState,
    workers: HashMap<u64, Worker>,
    retiring: Vec<RetiringWorker>,
    inbound_tx: Sender<WorkerInbound>,
    inbound_rx: Receiver<WorkerInbound>,
    build_rx: Option<Receiver<BuildResult>>,
    events: VecDeque<HostEvent>,
    next_worker_id: u64,
    shutting_down: bool,
}

impl ExtensionHost {
    /// `workspace_dir` is the configured extension workspace (containing Cargo.toml).
    /// `staging_dir` is where extension binaries are built.
    pub fn new(workspace_dir: PathBuf, staging_dir: PathBuf, command_timeout: Duration) -> Self {
        let (inbound_tx, inbound_rx) = mpsc::channel();
        Self {
            workspace_dir,
            staging_dir,
            command_timeout,
            editor_state: EditorState::default(),
            workers: HashMap::new(),
            retiring: Vec::new(),
            inbound_tx,
            inbound_rx,
            build_rx: None,
            events: VecDeque::new(),
            next_worker_id: 1,
            shutting_down: false,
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
        let manifest = self.manifest_path();
        if !manifest.is_file() {
            return Err(HostError::NoWorkspace(manifest));
        }
        if self.shutting_down || self.build_rx.is_some() {
            return Ok(());
        }
        let (tx, rx) = mpsc::channel();
        self.build_rx = Some(rx);
        self.events.push_back(HostEvent::BuildStarted);
        let workspace_dir = self.workspace_dir.clone();
        let staging_dir = self.staging_dir.clone();
        thread::spawn(move || {
            let result = run_build(&workspace_dir, &staging_dir);
            let _ = tx.send(result);
        });
        Ok(())
    }

    /// Collect host events (non-blocking).
    pub fn poll(&mut self) -> Vec<HostEvent> {
        let mut out: Vec<HostEvent> = self.events.drain(..).collect();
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
        let Some(worker_id) = self
            .workers
            .values()
            .find(|worker| worker.name == extension)
            .map(|worker| worker.id)
        else {
            return;
        };
        let state = self.editor_state.clone();
        let Some(worker) = self.workers.get_mut(&worker_id) else {
            return;
        };
        worker.pending_requests.remove(&request_id);
        let line = match &result {
            Ok(value) => json!({ "jsonrpc": "2.0", "id": request_id, "result": value }).to_string(),
            Err(message) => response_error_line(request_id, message),
        };
        if !worker.send_line(line) {
            return;
        }
        flush_worker_events(worker, &state);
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
                matches!(worker.phase, WorkerPhase::Ready)
                    && worker.commands.iter().any(|item| item.name == command)
            })
            .map(|worker| (worker.name.clone(), worker.id))
            .collect();
        candidates.sort();
        let target = candidates.first().map(|(_, id)| *id);
        let Some(worker_id) = target else {
            return false;
        };
        let state = self.editor_state.clone();
        let timeout = self.command_timeout;
        let Some(worker) = self.workers.get_mut(&worker_id) else {
            return false;
        };
        let id = worker.next_request_id;
        worker.next_request_id = worker.next_request_id.wrapping_add(1);
        let line = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "invoke_command",
            "params": { "name": command, "args": args, "state": state }
        })
        .to_string();
        worker.pending_commands.insert(
            id,
            PendingCommand {
                name: command.to_string(),
                deadline: Instant::now() + timeout,
            },
        );
        let _ = worker.send_line(line);
        true
    }

    /// Dispatch an editor event to subscribed extensions. Never blocks.
    pub fn dispatch_event(&mut self, event: &Event) {
        if self.shutting_down {
            return;
        }
        let line = event_line(event, &self.editor_state);
        for worker in self.workers.values_mut() {
            if !matches!(worker.phase, WorkerPhase::Ready) {
                continue;
            }
            if !worker.subscriptions.iter().any(|name| name == &event.name) {
                continue;
            }
            if worker.pending_commands.is_empty() && worker.pending_requests.is_empty() {
                let _ = worker.send_line(line.clone());
            } else {
                worker.deferred_events.push(event.clone());
            }
        }
    }

    pub fn active_extensions(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .workers
            .values()
            .filter(|worker| matches!(worker.phase, WorkerPhase::Ready))
            .map(|worker| worker.name.clone())
            .collect();
        names.sort();
        names
    }

    /// Stop all workers. Any in-flight background build thread is detached
    /// and its result is discarded on exit.
    pub fn shutdown(&mut self) {
        if self.shutting_down {
            return;
        }
        self.shutting_down = true;
        let workers: Vec<Worker> = self.workers.drain().map(|(_, worker)| worker).collect();
        for worker in workers {
            worker.terminate();
        }
        for mut worker in self.retiring.drain(..) {
            worker.force_finish();
        }
        self.build_rx = None;
        self.events.clear();
    }

    fn manifest_path(&self) -> PathBuf {
        self.workspace_dir.join("Cargo.toml")
    }

    fn drain_build(&mut self, out: &mut Vec<HostEvent>) {
        let received = match &self.build_rx {
            Some(rx) => match rx.try_recv() {
                Ok(result) => Some(Some(result)),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(None),
            },
            None => None,
        };
        let Some(received) = received else {
            return;
        };
        self.build_rx = None;
        match received {
            Some(result) => self.finish_build(result, out),
            None => {
                let message = "extension build thread terminated unexpectedly".to_string();
                out.push(HostEvent::BuildFinished(RebuildOutcome {
                    success: false,
                    output: message.clone(),
                    errors: vec![message],
                }));
            }
        }
    }

    fn finish_build(&mut self, result: BuildResult, out: &mut Vec<HostEvent>) {
        let success = result.outcome.success;
        let binaries = result.binaries;
        out.push(HostEvent::BuildFinished(result.outcome));
        if !success {
            return;
        }
        let now = Instant::now();
        let ids: Vec<u64> = self.workers.keys().copied().collect();
        for id in ids {
            if let Some(worker) = self.workers.remove(&id) {
                self.retiring.push(RetiringWorker::retire(worker, now));
            }
        }
        out.push(HostEvent::Registrations(Vec::new()));
        for binary in binaries {
            self.spawn_worker(binary, out);
        }
    }

    fn spawn_worker(&mut self, binary: PathBuf, out: &mut Vec<HostEvent>) {
        let Some(name) = binary
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(str::to_string)
        else {
            out.push(HostEvent::Log {
                message: format!(
                    "ignoring extension binary with non-UTF-8 name: {}",
                    binary.display()
                ),
            });
            return;
        };
        if self.workers.values().any(|worker| worker.name == name) {
            out.push(HostEvent::Log {
                message: format!("ignoring duplicate extension binary name: {name}"),
            });
            return;
        }
        let id = self.next_worker_id;
        self.next_worker_id = self.next_worker_id.wrapping_add(1);
        let init_deadline = Instant::now() + self.command_timeout;
        let worker = match Worker::spawn(
            id,
            name.clone(),
            binary,
            self.inbound_tx.clone(),
            init_deadline,
        ) {
            Ok(worker) => worker,
            Err(message) => {
                out.push(HostEvent::ExtensionCrashed {
                    extension: name,
                    message,
                });
                return;
            }
        };
        let initialize = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocol_version": PROTOCOL_VERSION, "state": self.editor_state }
        })
        .to_string();
        if !worker.send_line(initialize) {
            worker.terminate();
            out.push(HostEvent::ExtensionCrashed {
                extension: name,
                message: "failed to send initialize request".to_string(),
            });
            return;
        }
        self.workers.insert(id, worker);
    }

    fn drain_inbound(&mut self, out: &mut Vec<HostEvent>) {
        let mut processed = 0;
        while processed < 1024 {
            match self.inbound_rx.try_recv() {
                Ok(message) => {
                    processed += 1;
                    self.handle_inbound(message, out);
                }
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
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
                    out.push(HostEvent::Log {
                        message: format!(
                            "extension {extension}: ignoring malformed message: {error}"
                        ),
                    });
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
                if self.workers.contains_key(&worker_id) {
                    self.handle_worker_closed(worker_id, &extension, &reason, out);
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
        let method = value
            .get("method")
            .and_then(Value::as_str)
            .map(str::to_string);
        let id = value.get("id").cloned();
        match method {
            Some(method) => {
                let params = value.get("params").cloned().unwrap_or(Value::Null);
                match method.as_str() {
                    "register_command" => self.handle_register_command(worker_id, &params, out),
                    "register_mapping" => self.handle_register_mapping(worker_id, &params, out),
                    "subscribe" => self.handle_subscribe(worker_id, &params, out),
                    "notify" => self.handle_notify(extension, &params, out),
                    "get_active_buffer_text" | "apply_edits" | "request_action" => self
                        .handle_worker_request(
                            worker_id,
                            extension,
                            &method,
                            &params,
                            id.as_ref(),
                            out,
                        ),
                    other => {
                        if let Some(request_id) = id.as_ref().and_then(Value::as_u64) {
                            if let Some(worker) = self.workers.get_mut(&worker_id) {
                                let line = response_error_line(
                                    request_id,
                                    &format!("unknown method: {other}"),
                                );
                                let _ = worker.send_line(line);
                            }
                        }
                    }
                }
            }
            None => {
                if id.is_some() {
                    self.handle_worker_response(worker_id, extension, &value, out);
                } else {
                    out.push(HostEvent::Log {
                        message: format!(
                            "extension {extension}: ignoring message without method or id"
                        ),
                    });
                }
            }
        }
    }

    fn handle_register_command(
        &mut self,
        worker_id: u64,
        params: &Value,
        out: &mut Vec<HostEvent>,
    ) {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let description = params
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if name.is_empty() {
            out.push(HostEvent::Log {
                message: "ignoring command registration with empty name".to_string(),
            });
            return;
        }
        let ready = {
            let Some(worker) = self.workers.get_mut(&worker_id) else {
                return;
            };
            let registration = ExtensionCommandRegistration {
                extension: worker.name.clone(),
                name: name.clone(),
                description,
            };
            if let Some(existing) = worker.commands.iter_mut().find(|item| item.name == name) {
                *existing = registration;
            } else {
                worker.commands.push(registration);
            }
            matches!(worker.phase, WorkerPhase::Ready)
        };
        if ready {
            out.push(HostEvent::Registrations(self.registrations_snapshot()));
        }
    }

    fn handle_register_mapping(
        &mut self,
        worker_id: u64,
        params: &Value,
        out: &mut Vec<HostEvent>,
    ) {
        let mode = params
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let lhs = params
            .get("lhs")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let rhs = params
            .get("rhs")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let recursive = params
            .get("recursive")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if lhs.is_empty() {
            out.push(HostEvent::Log {
                message: "ignoring mapping registration with empty lhs".to_string(),
            });
            return;
        }
        let ready = {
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
            } else {
                worker.mappings.push(registration);
            }
            matches!(worker.phase, WorkerPhase::Ready)
        };
        if ready {
            out.push(HostEvent::Registrations(self.registrations_snapshot()));
        }
    }

    fn handle_subscribe(&mut self, worker_id: u64, params: &Value, out: &mut Vec<HostEvent>) {
        let event = params
            .get("event")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if event.is_empty() {
            return;
        }
        let ready = {
            let Some(worker) = self.workers.get_mut(&worker_id) else {
                return;
            };
            if !worker.subscriptions.iter().any(|item| item == &event) {
                worker.subscriptions.push(event);
            }
            matches!(worker.phase, WorkerPhase::Ready)
        };
        if ready {
            out.push(HostEvent::Registrations(self.registrations_snapshot()));
        }
    }

    fn handle_notify(&mut self, extension: &str, params: &Value, out: &mut Vec<HostEvent>) {
        let level =
            serde_json::from_value::<LogLevel>(params.get("level").cloned().unwrap_or(Value::Null))
                .unwrap_or(LogLevel::Info);
        let message = params
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        out.push(HostEvent::Notification {
            extension: extension.to_string(),
            level,
            message,
        });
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
        let Some(request_id) = id.and_then(Value::as_u64) else {
            out.push(HostEvent::Log {
                message: format!(
                    "extension {extension}: request {method} without numeric id ignored"
                ),
            });
            return;
        };
        let timeout = self.command_timeout;
        let parsed = match method {
            "get_active_buffer_text" => Ok(HostRequest::GetActiveBufferText),
            "apply_edits" => serde_json::from_value::<Vec<TextEdit>>(
                params.get("edits").cloned().unwrap_or(Value::Null),
            )
            .map(|edits| HostRequest::ApplyEdits { edits })
            .map_err(|error| format!("invalid apply_edits params: {error}")),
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
                if let Some(worker) = self.workers.get_mut(&worker_id) {
                    let _ = worker.send_line(response_error_line(request_id, &message));
                }
                return;
            }
        };
        let deadline = Instant::now() + timeout;
        let worker_name = {
            let Some(worker) = self.workers.get_mut(&worker_id) else {
                return;
            };
            worker
                .pending_requests
                .insert(request_id, PendingWorkerRequest { deadline });
            worker.name.clone()
        };
        out.push(HostEvent::Request {
            extension: worker_name,
            request_id,
            request,
        });
    }

    fn handle_worker_response(
        &mut self,
        worker_id: u64,
        extension: &str,
        value: &Value,
        out: &mut Vec<HostEvent>,
    ) {
        let Some(response_id) = value.get("id").and_then(Value::as_u64) else {
            out.push(HostEvent::Log {
                message: format!("extension {extension}: ignoring response without numeric id"),
            });
            return;
        };
        let error_message = value.get("error").map(|error| {
            error
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| error.to_string())
        });
        let result_value = value.get("result").cloned().unwrap_or(Value::Null);
        let Some(worker_name) = self.workers.get(&worker_id).map(|item| item.name.clone()) else {
            return;
        };
        let initializing = self
            .workers
            .get(&worker_id)
            .map(|item| matches!(item.phase, WorkerPhase::Initializing))
            .unwrap_or(false);
        if initializing {
            if response_id == 1 {
                if let Some(message) = error_message {
                    self.fail_worker(
                        worker_id,
                        format!("extension failed to initialize: {message}"),
                        out,
                    );
                    return;
                }
                let reported = result_value.get("protocol_version").and_then(Value::as_u64);
                match reported {
                    Some(version) if version == u64::from(PROTOCOL_VERSION) => {}
                    Some(version) => {
                        self.fail_worker(
                            worker_id,
                            format!(
                                "incompatible extension protocol version {version} (expected {PROTOCOL_VERSION})"
                            ),
                            out,
                        );
                        return;
                    }
                    None => {
                        self.fail_worker(
                            worker_id,
                            "extension initialize response omitted protocol_version".to_string(),
                            out,
                        );
                        return;
                    }
                }
                if let Some(worker) = self.workers.get_mut(&worker_id) {
                    worker.phase = WorkerPhase::Ready;
                }
                out.push(HostEvent::Registrations(self.registrations_snapshot()));
                return;
            }
            out.push(HostEvent::Log {
                message: format!(
                    "extension {worker_name}: unexpected response id {response_id} during initialization"
                ),
            });
            return;
        }
        let pending_command = self
            .workers
            .get_mut(&worker_id)
            .and_then(|worker| worker.pending_commands.remove(&response_id))
            .map(|pending| pending.name);
        let Some(command) = pending_command else {
            return;
        };
        let result = match error_message {
            Some(message) => Err(message),
            None => Ok(()),
        };
        out.push(HostEvent::CommandFinished {
            extension: worker_name,
            command,
            result,
        });
        self.flush_worker_deferred(worker_id);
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
        out.push(HostEvent::ExtensionCrashed {
            extension: name.clone(),
            message: detail,
        });
        for command in pending {
            out.push(HostEvent::CommandFinished {
                extension: name.clone(),
                command,
                result: Err("extension exited".to_string()),
            });
        }
        out.push(HostEvent::Registrations(self.registrations_snapshot()));
    }

    fn fail_worker(&mut self, worker_id: u64, message: String, out: &mut Vec<HostEvent>) {
        let Some(mut worker) = self.workers.remove(&worker_id) else {
            return;
        };
        let name = worker.name.clone();
        let pending: Vec<String> = std::mem::take(&mut worker.pending_commands)
            .into_values()
            .map(|pending| pending.name)
            .collect();
        worker.terminate();
        out.push(HostEvent::ExtensionCrashed {
            extension: name.clone(),
            message,
        });
        for command in pending {
            out.push(HostEvent::CommandFinished {
                extension: name.clone(),
                command,
                result: Err("extension terminated".to_string()),
            });
        }
        out.push(HostEvent::Registrations(self.registrations_snapshot()));
    }

    fn check_deadlines(&mut self, out: &mut Vec<HostEvent>) {
        let now = Instant::now();
        let mut timed_out_init: Vec<u64> = Vec::new();
        let mut timed_out_commands: Vec<(u64, Vec<u64>)> = Vec::new();
        let mut expired_requests: Vec<(u64, Vec<u64>)> = Vec::new();
        for (id, worker) in &self.workers {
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
                .map(|worker| matches!(worker.phase, WorkerPhase::Initializing))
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
            out.push(HostEvent::ExtensionCrashed {
                extension: name.clone(),
                message: "command timed out".to_string(),
            });
            for command in timed_out_names {
                out.push(HostEvent::CommandFinished {
                    extension: name.clone(),
                    command,
                    result: Err("timed out".to_string()),
                });
            }
            for command in other_names {
                out.push(HostEvent::CommandFinished {
                    extension: name.clone(),
                    command,
                    result: Err("extension terminated".to_string()),
                });
            }
            out.push(HostEvent::Registrations(self.registrations_snapshot()));
        }
        let state = self.editor_state.clone();
        for (id, request_ids) in expired_requests {
            let Some(worker) = self.workers.get_mut(&id) else {
                continue;
            };
            let mut removed_any = false;
            for request_id in request_ids {
                if worker.pending_requests.remove(&request_id).is_some() {
                    removed_any = true;
                    let line = response_error_line(request_id, "host request timed out");
                    let _ = worker.send_line(line);
                }
            }
            if removed_any {
                flush_worker_events(worker, &state);
            }
        }
    }

    fn flush_worker_deferred(&mut self, worker_id: u64) {
        let state = self.editor_state.clone();
        if let Some(worker) = self.workers.get_mut(&worker_id) {
            flush_worker_events(worker, &state);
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
            .filter(|worker| matches!(worker.phase, WorkerPhase::Ready))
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

fn flush_worker_events(worker: &mut Worker, state: &EditorState) {
    if !worker.pending_commands.is_empty() || !worker.pending_requests.is_empty() {
        return;
    }
    if worker.deferred_events.is_empty() {
        return;
    }
    let events: Vec<Event> = std::mem::take(&mut worker.deferred_events);
    for event in events {
        let line = event_line(&event, state);
        if !worker.send_line(line) {
            break;
        }
    }
}
