use crate::RebuildOutcome;
use serde_json::Value;
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

pub(crate) struct BuildResult {
    pub(crate) outcome: RebuildOutcome,
    pub(crate) binaries: Vec<PathBuf>,
}

pub(crate) fn run_build(workspace_dir: &Path, staging_dir: &Path) -> BuildResult {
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

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let message = format!("failed to run cargo build: {error}");
            return BuildResult {
                outcome: RebuildOutcome {
                    success: false,
                    output: message.clone(),
                    errors: vec![message],
                },
                binaries: Vec::new(),
            };
        }
    };

    let stderr_pipe = child.stderr.take();
    let stderr_handle = thread::spawn(move || -> String {
        let mut buffer = String::new();
        if let Some(mut stderr) = stderr_pipe {
            let _ = stderr.read_to_string(&mut buffer);
        }
        buffer
    });

    let mut binaries: Vec<PathBuf> = Vec::new();
    let mut seen_binaries: HashSet<PathBuf> = HashSet::new();
    let mut diagnostics = String::new();
    let mut errors: Vec<String> = Vec::new();

    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            let Ok(line) = line else {
                break;
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(message) = serde_json::from_str::<Value>(trimmed) else {
                diagnostics.push_str(trimmed);
                diagnostics.push('\n');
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
                        if let Some(executable) = message.get("executable").and_then(Value::as_str)
                        {
                            let path = PathBuf::from(executable);
                            if seen_binaries.insert(path.clone()) {
                                binaries.push(path);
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
                        diagnostics.push_str(rendered);
                        if !rendered.ends_with('\n') {
                            diagnostics.push('\n');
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
                            if !summary.is_empty() {
                                errors.push(summary);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let mut wait_error: Option<String> = None;
    let success = match child.wait() {
        Ok(status) => status.success(),
        Err(error) => {
            wait_error = Some(format!("failed to wait for cargo build: {error}"));
            false
        }
    };
    let stderr_text = stderr_handle.join().unwrap_or_default();

    let mut output = diagnostics;
    if let Some(error) = wait_error {
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        output.push_str(&error);
        output.push('\n');
        errors.push(error);
    }
    if !stderr_text.trim().is_empty() {
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        output.push_str(&stderr_text);
        if !output.ends_with('\n') {
            output.push('\n');
        }
    }

    if success {
        binaries.sort();
        BuildResult {
            outcome: RebuildOutcome {
                success: true,
                output,
                errors: Vec::new(),
            },
            binaries,
        }
    } else {
        if errors.is_empty() {
            let fallback: Vec<String> = stderr_text
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect();
            if fallback.is_empty() {
                errors.push("cargo build failed".to_string());
            } else {
                errors = fallback;
            }
        }
        BuildResult {
            outcome: RebuildOutcome {
                success: false,
                output,
                errors,
            },
            binaries: Vec::new(),
        }
    }
}
