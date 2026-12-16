use crate::worker::{read_bounded_line, truncate_utf8, BoundedThread, LineRead};
use crate::RebuildOutcome;
use serde_json::Value;
use std::collections::HashSet;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

const BUILD_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_EXTENSION_BINARIES: usize = 32;
const MAX_DIAGNOSTIC_BYTES: usize = 512 * 1024;
const MAX_STDOUT_DIAGNOSTIC_BYTES: usize = 256 * 1024;
const MAX_STDERR_DIAGNOSTIC_BYTES: usize = 256 * 1024;
const MAX_DIAGNOSTIC_LINES: usize = 4096;
const MAX_BUILD_LINE_BYTES: usize = 1024 * 1024;
const MAX_STDERR_LINE_BYTES: usize = 256 * 1024;
const MAX_BUILD_ERRORS: usize = 32;
const MAX_ERROR_SUMMARY_BYTES: usize = 512;
const REAP_TIMEOUT: Duration = Duration::from_millis(500);
const REAP_POLL: Duration = Duration::from_millis(10);
const THREAD_JOIN_TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Debug)]
pub(crate) struct BuildResult {
    pub(crate) outcome: RebuildOutcome,
    pub(crate) binaries: Vec<PathBuf>,
    pub(crate) warnings: Vec<String>,
    pub(crate) workspace_dir: PathBuf,
    pub(crate) generation: u64,
}

#[derive(Default)]
struct StdoutParsed {
    binaries: Vec<PathBuf>,
    diagnostics: String,
    errors: Vec<String>,
    warnings: Vec<String>,
}

struct Diagnostics {
    text: String,
    lines: usize,
    limit: usize,
    line_limit: usize,
    truncated: bool,
}

impl Diagnostics {
    fn new(limit: usize, line_limit: usize) -> Self {
        Self {
            text: String::new(),
            lines: 0,
            limit,
            line_limit,
            truncated: false,
        }
    }

    fn push_raw(&mut self, value: &str) {
        if self.truncated {
            return;
        }
        let remaining = self.limit.saturating_sub(self.text.len());
        if value.len() <= remaining {
            self.text.push_str(value);
        } else {
            let mut end = remaining;
            while end > 0 && !value.is_char_boundary(end) {
                end -= 1;
            }
            self.text.push_str(&value[..end]);
            self.truncated = true;
        }
    }

    fn push_line(&mut self, line: &str) {
        if self.truncated {
            return;
        }
        if self.lines >= self.line_limit {
            self.truncated = true;
            return;
        }
        self.lines += 1;
        self.push_raw(line);
        self.push_raw("\n");
    }

    fn push_multiline(&mut self, value: &str) {
        if self.truncated {
            return;
        }
        let lines = value.bytes().filter(|byte| *byte == b'\n').count().max(1);
        if self.lines.saturating_add(lines) > self.line_limit {
            self.truncated = true;
            return;
        }
        self.lines += lines;
        self.push_raw(value);
    }

    fn finish(mut self) -> String {
        if self.truncated {
            let marker = "\n[output truncated]\n";
            let budget = self.limit.saturating_sub(marker.len());
            if self.text.len() > budget {
                let mut end = budget;
                while end > 0 && !self.text.is_char_boundary(end) {
                    end -= 1;
                }
                self.text.truncate(end);
            }
            self.text.push_str(marker);
        }
        self.text
    }
}

fn push_error(errors: &mut Vec<String>, overflow: &mut bool, summary: &str) {
    let summary = summary.trim();
    if summary.is_empty() {
        return;
    }
    if errors.len() >= MAX_BUILD_ERRORS {
        *overflow = true;
        return;
    }
    errors.push(truncate_utf8(summary, MAX_ERROR_SUMMARY_BYTES));
}

fn finish_errors(mut errors: Vec<String>, overflow: bool) -> Vec<String> {
    if overflow {
        if errors.len() >= MAX_BUILD_ERRORS {
            errors.pop();
        }
        errors.push("additional compiler errors omitted".to_string());
    }
    errors
}

fn failed_build(workspace_dir: &Path, generation: u64, message: String) -> BuildResult {
    BuildResult {
        outcome: RebuildOutcome {
            success: false,
            output: message.clone(),
            errors: vec![message],
        },
        binaries: Vec::new(),
        warnings: Vec::new(),
        workspace_dir: workspace_dir.to_path_buf(),
        generation,
    }
}

fn configure_process_group(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
}

fn terminate_process_group(child: &mut Child) {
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
            Ok(Some(_)) | Err(_) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    break;
                }
                thread::sleep(REAP_POLL);
            }
        }
    }
}

fn parse_stdout(stdout: ChildStdout) -> StdoutParsed {
    let mut binaries = Vec::new();
    let mut seen_binaries = HashSet::new();
    let mut binary_limit_reported = false;
    let mut warnings = Vec::new();
    let mut diagnostics = Diagnostics::new(MAX_STDOUT_DIAGNOSTIC_BYTES, MAX_DIAGNOSTIC_LINES);
    let mut errors = Vec::new();
    let mut errors_overflow = false;
    let mut reader = BufReader::new(stdout);
    loop {
        match read_bounded_line(&mut reader, MAX_BUILD_LINE_BYTES) {
            Ok(Some(LineRead::Line(line))) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(message) = serde_json::from_str::<Value>(trimmed) else {
                    diagnostics.push_line(trimmed);
                    continue;
                };
                match message.get("reason").and_then(Value::as_str) {
                    Some("compiler-artifact") => {
                        let is_bin = message
                            .get("target")
                            .and_then(|target| target.get("kind"))
                            .and_then(Value::as_array)
                            .map(|kinds| kinds.iter().any(|kind| kind.as_str() == Some("bin")))
                            .unwrap_or(false);
                        if is_bin {
                            if let Some(executable) =
                                message.get("executable").and_then(Value::as_str)
                            {
                                let path = PathBuf::from(executable);
                                if seen_binaries.insert(path.clone()) {
                                    if binaries.len() < MAX_EXTENSION_BINARIES {
                                        binaries.push(path);
                                    } else if !binary_limit_reported {
                                        binary_limit_reported = true;
                                        warnings.push(format!(
                                            "extension binary limit ({MAX_EXTENSION_BINARIES}) reached; ignoring additional extension binaries"
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    Some("compiler-message") => {
                        let compiler_message = message.get("message");
                        if let Some(rendered) = compiler_message
                            .and_then(|item| item.get("rendered"))
                            .and_then(Value::as_str)
                        {
                            diagnostics.push_multiline(rendered);
                            if !rendered.ends_with('\n') {
                                diagnostics.push_raw("\n");
                            }
                            let level = compiler_message
                                .and_then(|item| item.get("level"))
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            if level == "error" {
                                let summary = compiler_message
                                    .and_then(|item| item.get("message"))
                                    .and_then(Value::as_str)
                                    .map(str::to_string)
                                    .unwrap_or_else(|| {
                                        rendered
                                            .lines()
                                            .next()
                                            .unwrap_or(rendered)
                                            .trim()
                                            .to_string()
                                    });
                                push_error(&mut errors, &mut errors_overflow, &summary);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Some(LineRead::Oversized)) => {
                diagnostics.push_line("[cargo output line exceeded maximum size and was omitted]");
            }
            Ok(Some(LineRead::InvalidUtf8)) => {
                diagnostics.push_line("[non-UTF-8 cargo output line was omitted]");
            }
            Ok(None) => break,
            Err(error) => {
                diagnostics.push_line(&format!("failed to read cargo build output: {error}"));
                break;
            }
        }
    }
    StdoutParsed {
        binaries,
        diagnostics: diagnostics.finish(),
        errors: finish_errors(errors, errors_overflow),
        warnings,
    }
}

fn read_stderr(stderr: ChildStderr) -> String {
    let mut diagnostics = Diagnostics::new(MAX_STDERR_DIAGNOSTIC_BYTES, MAX_DIAGNOSTIC_LINES);
    let mut reader = BufReader::new(stderr);
    loop {
        match read_bounded_line(&mut reader, MAX_STDERR_LINE_BYTES) {
            Ok(Some(LineRead::Line(line))) => diagnostics.push_line(line.trim_end()),
            Ok(Some(LineRead::Oversized)) => {
                diagnostics.push_line("[cargo stderr line exceeded maximum size and was omitted]")
            }
            Ok(Some(LineRead::InvalidUtf8)) => {
                diagnostics.push_line("[non-UTF-8 cargo stderr line was omitted]")
            }
            Ok(None) | Err(_) => break,
        }
    }
    diagnostics.finish()
}

pub(crate) fn run_build(
    workspace_dir: &Path,
    staging_dir: &Path,
    generation: u64,
    cancel: Arc<AtomicBool>,
) -> BuildResult {
    if cancel.load(Ordering::Relaxed) {
        return failed_build(
            workspace_dir,
            generation,
            "extension build cancelled".to_string(),
        );
    }
    let manifest = workspace_dir.join("Cargo.toml");
    let mut command = Command::new("cargo");
    command
        .arg("build")
        .arg("--manifest-path")
        .arg(&manifest)
        .arg("--target-dir")
        .arg(staging_dir)
        .arg("--message-format=json")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_process_group(&mut command);

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return failed_build(
                workspace_dir,
                generation,
                format!("failed to run cargo build: {error}"),
            )
        }
    };
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        terminate_process_group(&mut child);
        return failed_build(
            workspace_dir,
            generation,
            "failed to capture cargo build output pipes".to_string(),
        );
    };

    let (stdout_tx, stdout_rx) = mpsc::sync_channel::<StdoutParsed>(1);
    let mut stdout_thread = match BoundedThread::spawn(move || {
        let parsed = parse_stdout(stdout);
        let _ = stdout_tx.send(parsed);
    }) {
        Ok(thread) => thread,
        Err(error) => {
            terminate_process_group(&mut child);
            return failed_build(
                workspace_dir,
                generation,
                format!("failed to spawn cargo stdout reader thread: {error}"),
            );
        }
    };
    let (stderr_tx, stderr_rx) = mpsc::sync_channel::<String>(1);
    let mut stderr_thread = match BoundedThread::spawn(move || {
        let text = read_stderr(stderr);
        let _ = stderr_tx.send(text);
    }) {
        Ok(thread) => thread,
        Err(error) => {
            terminate_process_group(&mut child);
            stdout_thread.join_within(Instant::now() + THREAD_JOIN_TIMEOUT);
            return failed_build(
                workspace_dir,
                generation,
                format!("failed to spawn cargo stderr reader thread: {error}"),
            );
        }
    };

    let deadline = Instant::now() + BUILD_TIMEOUT;
    let mut cancelled = false;
    let mut timed_out = false;
    let mut wait_error: Option<String> = None;
    let mut exit_success = false;
    loop {
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                exit_success = status.success();
                break;
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(error) => {
                wait_error = Some(format!("failed to wait for cargo build: {error}"));
                break;
            }
        }
    }
    let wait_failed = wait_error.is_some();
    if cancelled || timed_out || wait_failed {
        terminate_process_group(&mut child);
    }

    let join_deadline = Instant::now() + THREAD_JOIN_TIMEOUT;
    stdout_thread.join_within(join_deadline);
    stderr_thread.join_within(join_deadline);
    let parsed = stdout_rx.try_recv().unwrap_or_default();
    let stderr_text = stderr_rx.try_recv().unwrap_or_default();

    let StdoutParsed {
        mut binaries,
        diagnostics: stdout_diagnostics,
        mut errors,
        warnings,
    } = parsed;
    let mut combined = Diagnostics::new(MAX_DIAGNOSTIC_BYTES, MAX_DIAGNOSTIC_LINES);
    if !stdout_diagnostics.is_empty() {
        combined.push_raw(&stdout_diagnostics);
        if !stdout_diagnostics.ends_with('\n') {
            combined.push_raw("\n");
        }
    }
    if !stderr_text.trim().is_empty() {
        combined.push_raw(&stderr_text);
        if !stderr_text.ends_with('\n') {
            combined.push_raw("\n");
        }
    }
    if let Some(error) = wait_error {
        combined.push_line(&error);
        errors.push(truncate_utf8(&error, MAX_ERROR_SUMMARY_BYTES));
    }
    if cancelled {
        let message = "extension build cancelled";
        combined.push_line(message);
        errors.push(message.to_string());
    }
    if timed_out {
        let message = format!(
            "cargo build timed out after {} seconds",
            BUILD_TIMEOUT.as_secs()
        );
        combined.push_line(&message);
        errors.push(message);
    }
    let output = combined.finish();
    let success = !cancelled && !timed_out && !wait_failed && exit_success;
    if success {
        binaries.sort();
        BuildResult {
            outcome: RebuildOutcome {
                success: true,
                output,
                errors: Vec::new(),
            },
            binaries,
            warnings,
            workspace_dir: workspace_dir.to_path_buf(),
            generation,
        }
    } else {
        if errors.is_empty() {
            let fallback: Vec<String> = stderr_text
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .take(MAX_BUILD_ERRORS)
                .map(|line| truncate_utf8(line, MAX_ERROR_SUMMARY_BYTES))
                .collect();
            if fallback.is_empty() {
                errors.push("cargo build failed".to_string());
            } else {
                errors = fallback;
            }
        }
        if errors.len() > MAX_BUILD_ERRORS {
            errors.truncate(MAX_BUILD_ERRORS);
        }
        BuildResult {
            outcome: RebuildOutcome {
                success: false,
                output,
                errors,
            },
            binaries: Vec::new(),
            warnings,
            workspace_dir: workspace_dir.to_path_buf(),
            generation,
        }
    }
}
