//! Lugide extension SDK.
//!
//! Extensions are standalone Rust executables that communicate with the Lugide host over
//! a versioned JSON-RPC-style protocol on stdin/stdout. This crate hides the IPC details
//! and exposes a small trait-based API.
//!
//! Extensions are trusted local Rust programs, not sandboxed code. The host applies IPC
//! limits and lifecycle controls, but an extension runs with the same OS permissions as the
//! editor process.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::time::{Duration, Instant};
use thiserror::Error;

pub const PROTOCOL_VERSION: u32 = 1;
/// Protocol versions this SDK can speak. The host advertises its list during initialize;
/// the SDK checks that `PROTOCOL_VERSION` is present and replies with its chosen version.
pub const SUPPORTED_PROTOCOL_VERSIONS: &[u32] = &[PROTOCOL_VERSION];
/// Maximum size of a single NDJSON message body, excluding the trailing newline.
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;

const MAX_BUFFERED_MESSAGES: usize = 256;
const MALFORMED_LOG_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BufferInfo {
    pub id: usize,
    pub path: Option<String>,
    pub modified: bool,
    pub line_count: usize,
    /// 1-based line.
    pub cursor_line: usize,
    /// 1-based char column.
    pub cursor_col: usize,
    pub mode: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TextEdit {
    /// 1-based start line.
    pub start_line: usize,
    /// 1-based start char column.
    pub start_col: usize,
    /// 1-based end line (exclusive end position).
    pub end_line: usize,
    /// 1-based end char column (exclusive).
    pub end_col: usize,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EditorActionRequest {
    OpenFile { path: String },
    Save,
    Quit { bang: bool },
    SetOption { name: String, value: String },
    SetCursor { line: usize, col: usize },
    ShowMessage { text: String },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct EditorState {
    pub active_buffer: Option<BufferInfo>,
    pub mode: String,
    pub cwd: String,
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            active_buffer: None,
            mode: "normal".to_string(),
            cwd: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Event {
    pub name: String,
    pub data: serde_json::Value,
}

#[derive(Debug, Error)]
#[error("{0}")]
pub struct ExtError(pub String);

impl ExtError {
    pub fn msg(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl From<std::io::Error> for ExtError {
    fn from(value: std::io::Error) -> Self {
        Self(value.to_string())
    }
}

impl From<serde_json::Error> for ExtError {
    fn from(value: serde_json::Error) -> Self {
        Self(value.to_string())
    }
}

pub trait Extension {
    /// Called once after the host handshake; register commands, mappings, and event
    /// subscriptions here using the `Context` methods.
    fn setup(&mut self, ctx: &mut Context) -> Result<(), ExtError> {
        let _ = ctx;
        Ok(())
    }

    fn on_command(
        &mut self,
        ctx: &mut Context,
        name: &str,
        args: &[String],
    ) -> Result<(), ExtError>;

    fn on_event(&mut self, ctx: &mut Context, event: &Event) -> Result<(), ExtError> {
        let _ = (ctx, event);
        Ok(())
    }
}

#[derive(Debug)]
struct LogThrottle {
    last_logged: Option<Instant>,
    suppressed: u64,
}

impl LogThrottle {
    fn new() -> Self {
        Self {
            last_logged: None,
            suppressed: 0,
        }
    }

    fn log(&mut self, message: &str) {
        let now = Instant::now();
        let due = self
            .last_logged
            .map(|last| now.saturating_duration_since(last) >= MALFORMED_LOG_INTERVAL)
            .unwrap_or(true);
        if due {
            if self.suppressed > 0 {
                eprintln!(
                    "lugide extension: {message} ({} similar messages suppressed)",
                    self.suppressed
                );
            } else {
                eprintln!("lugide extension: {message}");
            }
            self.last_logged = Some(now);
            self.suppressed = 0;
        } else {
            self.suppressed = self.suppressed.saturating_add(1);
        }
    }
}

enum RawLine {
    Eof,
    Line(String),
}

pub struct Context {
    state: EditorState,
    input: BufReader<io::Stdin>,
    output: BufWriter<io::Stdout>,
    next_request_id: u64,
    buffered: VecDeque<Value>,
    write_error: Option<String>,
    log_throttle: LogThrottle,
}

impl Context {
    fn new_io() -> Self {
        Self {
            state: EditorState::default(),
            input: BufReader::new(io::stdin()),
            output: BufWriter::new(io::stdout()),
            next_request_id: 1,
            buffered: VecDeque::new(),
            write_error: None,
            log_throttle: LogThrottle::new(),
        }
    }

    pub fn register_command(&mut self, name: &str, description: &str) {
        let message = json!({
            "jsonrpc": "2.0",
            "method": "register_command",
            "params": { "name": name, "description": description }
        });
        self.emit_notification(message);
    }

    pub fn register_mapping(&mut self, mode: &str, lhs: &str, rhs: &str, recursive: bool) {
        let message = json!({
            "jsonrpc": "2.0",
            "method": "register_mapping",
            "params": { "mode": mode, "lhs": lhs, "rhs": rhs, "recursive": recursive }
        });
        self.emit_notification(message);
    }

    /// Subscribe to an editor event: "mode_changed", "buffer_changed", "buffer_saved",
    /// "buffer_opened", "buffer_closed", "cursor_moved".
    pub fn subscribe(&mut self, event: &str) {
        let message = json!({
            "jsonrpc": "2.0",
            "method": "subscribe",
            "params": { "event": event }
        });
        self.emit_notification(message);
    }

    pub fn editor_state(&self) -> &EditorState {
        &self.state
    }

    pub fn active_buffer(&self) -> Option<&BufferInfo> {
        self.editor_state().active_buffer.as_ref()
    }

    /// Fetch the active buffer's full text from the host.
    pub fn buffer_text(&mut self) -> Result<String, ExtError> {
        let result = self.call("get_active_buffer_text", json!({}))?;
        match result {
            Value::String(text) => Ok(text),
            _ => Err(ExtError::msg("host returned a non-string buffer text")),
        }
    }

    /// Apply edits to the active buffer. Returns after the host has applied them.
    pub fn apply_edits(&mut self, edits: Vec<TextEdit>) -> Result<(), ExtError> {
        self.call("apply_edits", json!({ "edits": edits }))?;
        Ok(())
    }

    pub fn notify(&mut self, level: LogLevel, message: &str) {
        let notification = json!({
            "jsonrpc": "2.0",
            "method": "notify",
            "params": { "level": level, "message": message }
        });
        self.emit_notification(notification);
    }

    /// Ask the host to perform an editor action.
    pub fn request_action(&mut self, action: EditorActionRequest) -> Result<(), ExtError> {
        self.call("request_action", json!({ "action": action }))?;
        Ok(())
    }

    fn emit_notification(&mut self, value: Value) {
        if self.write_error.is_some() {
            return;
        }
        if let Err(error) = self.write_value(&value) {
            self.write_error = Some(error.0);
        }
    }

    fn write_value(&mut self, value: &Value) -> Result<(), ExtError> {
        let line = serde_json::to_string(value)?;
        if line.len() > MAX_MESSAGE_BYTES {
            return Err(ExtError::msg(format!(
                "outgoing message exceeds maximum size of {MAX_MESSAGE_BYTES} bytes"
            )));
        }
        self.output.write_all(line.as_bytes())?;
        self.output.write_all(b"\n")?;
        self.output.flush()?;
        Ok(())
    }

    fn read_raw_line(&mut self) -> Result<RawLine, ExtError> {
        let mut bytes: Vec<u8> = Vec::new();
        let mut overflow = false;
        let mut saw_any = false;
        loop {
            let available = self.input.fill_buf()?;
            if available.is_empty() {
                if !saw_any {
                    return Ok(RawLine::Eof);
                }
                break;
            }
            saw_any = true;
            let newline = available.iter().position(|byte| *byte == b'\n');
            let segment_len = newline.unwrap_or(available.len());
            if !overflow {
                if bytes.len().saturating_add(segment_len) > MAX_MESSAGE_BYTES {
                    overflow = true;
                    bytes.clear();
                } else {
                    bytes.extend_from_slice(&available[..segment_len]);
                }
            }
            let consume = segment_len + usize::from(newline.is_some());
            self.input.consume(consume);
            if newline.is_some() {
                break;
            }
        }
        if overflow {
            return Err(ExtError::msg(format!(
                "message from host exceeds maximum size of {MAX_MESSAGE_BYTES} bytes"
            )));
        }
        let line = String::from_utf8(bytes)
            .map_err(|_| ExtError::msg("message from host is not valid UTF-8"))?;
        Ok(RawLine::Line(line))
    }

    fn read_line(&mut self) -> Result<Option<String>, ExtError> {
        loop {
            match self.read_raw_line()? {
                RawLine::Eof => return Ok(None),
                RawLine::Line(line) => {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    return Ok(Some(trimmed.to_string()));
                }
            }
        }
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, ExtError> {
        if let Some(error) = self.write_error.take() {
            return Err(ExtError::msg(error));
        }
        let id = self.next_request_id;
        self.next_request_id = self.next_request_id.saturating_add(1);
        let request = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        });
        self.write_value(&request)?;
        loop {
            let raw = match self.read_line()? {
                Some(line) => line,
                None => {
                    return Err(ExtError::msg(
                        "host closed the connection while waiting for a response",
                    ))
                }
            };
            let value: Value = match serde_json::from_str(&raw) {
                Ok(value) => value,
                Err(error) => {
                    self.log_throttle
                        .log(&format!("ignoring malformed line from host: {error}"));
                    continue;
                }
            };
            let is_response = value.get("method").is_none() && value.get("id").is_some();
            if is_response && value.get("id").and_then(Value::as_u64) == Some(id) {
                if let Some(error) = value.get("error") {
                    let message = error
                        .get("message")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .unwrap_or_else(|| error.to_string());
                    return Err(ExtError::msg(message));
                }
                return Ok(value.get("result").cloned().unwrap_or(Value::Null));
            }
            if self.buffered.len() >= MAX_BUFFERED_MESSAGES {
                return Err(ExtError::msg(
                    "too many buffered host messages while waiting for a response",
                ));
            }
            self.buffered.push_back(value);
        }
    }
}

fn error_response(id: &Value, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": -32000, "message": message }
    })
}

fn update_state(ctx: &mut Context, params: &Value) -> Result<(), ExtError> {
    if let Some(state_value) = params.get("state") {
        let state: EditorState = serde_json::from_value(state_value.clone())?;
        ctx.state = state;
    }
    Ok(())
}

fn next_inbound(ctx: &mut Context) -> Result<Option<Value>, ExtError> {
    if let Some(value) = ctx.buffered.pop_front() {
        return Ok(Some(value));
    }
    loop {
        let raw = match ctx.read_line()? {
            Some(line) => line,
            None => return Ok(None),
        };
        match serde_json::from_str::<Value>(&raw) {
            Ok(value) => return Ok(Some(value)),
            Err(error) => {
                ctx.log_throttle
                    .log(&format!("ignoring malformed line from host: {error}"));
            }
        }
    }
}

fn process_inbound<E: Extension>(
    ctx: &mut Context,
    ext: &mut E,
    value: Value,
) -> Result<(), ExtError> {
    let method = value
        .get("method")
        .and_then(Value::as_str)
        .map(str::to_string);
    let id = value.get("id").cloned();
    let params = value.get("params").cloned().unwrap_or(Value::Null);
    match method.as_deref() {
        Some("invoke_command") => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let args: Vec<String> = params
                .get("args")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let request_id = id.unwrap_or(Value::Null);
            if let Err(error) = update_state(ctx, &params) {
                let response =
                    error_response(&request_id, &format!("invalid editor state: {}", error.0));
                ctx.write_value(&response)?;
                return Ok(());
            }
            let result = ext.on_command(ctx, &name, &args);
            if let Some(error) = ctx.write_error.take() {
                return Err(ExtError::msg(error));
            }
            let response = match result {
                Ok(()) => json!({ "jsonrpc": "2.0", "id": request_id, "result": null }),
                Err(error) => error_response(&request_id, &error.0),
            };
            ctx.write_value(&response)?;
        }
        Some("event") => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let data = params.get("data").cloned().unwrap_or(Value::Null);
            if let Err(error) = update_state(ctx, &params) {
                ctx.log_throttle
                    .log(&format!("ignoring invalid state in event: {}", error.0));
            }
            let event = Event { name, data };
            if let Err(error) = ext.on_event(ctx, &event) {
                ctx.log_throttle
                    .log(&format!("event handler failed: {}", error.0));
            }
            if let Some(error) = ctx.write_error.take() {
                return Err(ExtError::msg(error));
            }
        }
        Some(other) => {
            if let Some(request_id) = id {
                let response = error_response(&request_id, &format!("unsupported method: {other}"));
                ctx.write_value(&response)?;
            }
        }
        None => {
            // Responses to supervisor-originated requests are not expected in the main loop.
        }
    }
    Ok(())
}

fn host_supported_versions(params: &Value) -> Vec<u32> {
    if let Some(versions) = params.get("protocol_versions").and_then(Value::as_array) {
        return versions
            .iter()
            .filter_map(Value::as_u64)
            .filter_map(|version| u32::try_from(version).ok())
            .collect();
    }
    params
        .get("protocol_version")
        .and_then(Value::as_u64)
        .and_then(|version| u32::try_from(version).ok())
        .into_iter()
        .collect()
}

/// Run an extension worker: performs the protocol handshake, calls `setup`, then serves
/// commands and events until the host closes stdin.
pub fn run_extension<E: Extension>(mut ext: E) -> Result<(), ExtError> {
    let mut ctx = Context::new_io();
    let raw = match ctx.read_line()? {
        Some(line) => line,
        None => return Err(ExtError::msg("connection closed before initialize")),
    };
    let message: Value = match serde_json::from_str(&raw) {
        Ok(value) => value,
        Err(error) => {
            let response =
                error_response(&Value::Null, &format!("invalid handshake JSON: {error}"));
            let _ = ctx.write_value(&response);
            eprintln!("lugide extension: invalid handshake JSON: {error}");
            return Err(ExtError::msg(format!("invalid handshake JSON: {error}")));
        }
    };
    let id = message.get("id").cloned().unwrap_or(Value::Null);
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    if method != "initialize" {
        let text = format!("expected initialize request, got method {method:?}");
        let _ = ctx.write_value(&error_response(&id, &text));
        eprintln!("lugide extension: {text}");
        return Err(ExtError::msg(text));
    }
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let host_versions = host_supported_versions(&params);
    if host_versions.is_empty() {
        let text = "initialize request did not advertise supported protocol versions".to_string();
        let _ = ctx.write_value(&error_response(&id, &text));
        eprintln!("lugide extension: {text}");
        return Err(ExtError::msg(text));
    }
    if !host_versions.contains(&PROTOCOL_VERSION) {
        let listed = host_versions
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let text = format!(
            "unsupported protocol version: extension requires {PROTOCOL_VERSION}, host supports [{listed}]"
        );
        let _ = ctx.write_value(&error_response(&id, &text));
        eprintln!("lugide extension: {text}");
        return Err(ExtError::msg(text));
    }
    if let Some(state_value) = params.get("state") {
        match serde_json::from_value::<EditorState>(state_value.clone()) {
            Ok(state) => ctx.state = state,
            Err(error) => {
                let text = format!("invalid editor state in initialize: {error}");
                let _ = ctx.write_value(&error_response(&id, &text));
                eprintln!("lugide extension: {text}");
                return Err(ExtError::msg(text));
            }
        }
    }
    if let Err(error) = ext.setup(&mut ctx) {
        let text = error.0;
        let _ = ctx.write_value(&error_response(&id, &text));
        eprintln!("lugide extension: setup failed: {text}");
        return Err(ExtError::msg(text));
    }
    if let Some(error) = ctx.write_error.take() {
        let text = format!("failed to write during setup: {error}");
        let _ = ctx.write_value(&error_response(&id, &text));
        eprintln!("lugide extension: {text}");
        return Err(ExtError::msg(text));
    }
    let ready = json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": { "protocol_version": PROTOCOL_VERSION }
    });
    ctx.write_value(&ready)?;
    loop {
        let value = match next_inbound(&mut ctx)? {
            Some(value) => value,
            None => return Ok(()),
        };
        process_inbound(&mut ctx, &mut ext, value)?;
    }
}
