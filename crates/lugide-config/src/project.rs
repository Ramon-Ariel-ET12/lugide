use crate::{canonical_mapping_mode, parse_snapshot_bytes, validate_options, Config, ConfigError};
use lugide_input::{parse_key_notation, KeyCode, KeyEvent};
use serde::Deserialize;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const SDK_CARGO_TOML: &str = include_str!("../../lugide-config-sdk/Cargo.toml");
const SDK_LIB_RS: &str = include_str!("../../lugide-config-sdk/src/lib.rs");

const MAX_OUTPUT_BYTES: usize = 64 * 1024;
const MAX_OUTPUT_LINES: usize = 400;
const MAX_ERRORS: usize = 50;
const MAX_ERROR_BYTES: usize = 8 * 1024;
const MAX_PROGRAM_STDOUT: usize = 2 * 1024 * 1024;
const MAX_PROGRAM_STDERR: usize = 128 * 1024;
const COMPILE_TIMEOUT: Duration = Duration::from_secs(120);
const RUN_TIMEOUT: Duration = Duration::from_secs(10);

const CONFIG_PROJECT_MANIFEST: &str = r#"[package]
name = "lugide-config"
version = "0.1.0"
edition = "2021"
publish = false

[[bin]]
name = "lugide-config"
path = "src/main.rs"

[dependencies]
lugide-config-sdk = { path = "../sdk/lugide-config-sdk" }

[workspace]
"#;

const STARTER_MAIN_RS: &str = r#"use lugide_config_sdk::prelude::*;

fn main() {
    if let Err(err) = run(configure) {
        eprintln!("lugide config: {err}");
        std::process::exit(1);
    }
}

fn configure(config: &mut ConfigBuilder) -> Result<(), ConfigError> {
    // Lugide already ships with complete defaults. This starter shows small
    // overrides only; delete or change these lines as needed.
    config.leader(Key::Space);
    config.timeoutlen(1000);
    config.map(Mode::Normal, "<Leader>w", Action::Write);
    config.map(Mode::Insert, "jk", Action::keys("<Esc>"));
    // Optional statusline override (built-in defaults already work):
    // config.statusline()
    //     .separator(" | ")
    //     .accent("cyan")
    //     .disable("path")
    //     .add_custom("work", "WORK", StatuslineSection::Right);
    // Optional native UI override (built-in defaults already work):
    // config.ui()
    //     .notifications().position("top_right").max_width_percent(45).duration_ms(3000);
    // config.ui()
    //     .finder().preview(true).preview_width_percent(60);
    // config.ui()
    //     .terminal().width_percent(80).height_percent(80).border("rounded");
    Ok(())
}
"#;

/// Result of a synchronous configuration project rebuild.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigRebuildResult {
    NotPresent,
    Success(Box<Config>),
    Failed { errors: Vec<String>, output: String },
}

/// Result of creating or migrating a native Rust configuration project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationResult {
    pub project_dir: PathBuf,
    pub manifest_path: PathBuf,
    pub main_path: PathBuf,
    pub warnings: Vec<String>,
    pub source_toml: Option<PathBuf>,
}

/// Legacy TOML configuration path (never loaded as active configuration).
pub fn legacy_config_path() -> PathBuf {
    crate::config_dir().join("config.toml")
}

/// Directory of the native Rust configuration project.
pub fn config_project_dir() -> PathBuf {
    crate::config_dir().join("config")
}

/// Path to the configuration project's `Cargo.toml`.
pub fn config_project_manifest() -> PathBuf {
    config_project_dir().join("Cargo.toml")
}

/// Path to the last validated configuration snapshot.
pub fn config_snapshot_path() -> PathBuf {
    config_build_dir().join("config-snapshot.json")
}

/// Directory where the managed configuration SDK is installed.
pub fn config_sdk_dir() -> PathBuf {
    crate::config_dir().join("sdk").join("lugide-config-sdk")
}

/// True if the configuration project manifest exists.
pub fn config_project_exists() -> bool {
    config_project_manifest().is_file()
}

fn config_build_dir() -> PathBuf {
    crate::cache_dir().join("config-build")
}

fn config_candidate_path() -> PathBuf {
    config_build_dir().join("config-snapshot.candidate.json")
}

/// Commit a previously validated candidate snapshot as the active snapshot.
pub fn commit_config_candidate() -> Result<(), ConfigError> {
    let candidate = config_candidate_path();
    if !candidate.is_file() {
        return Err(ConfigError::Snapshot(
            "no validated configuration candidate to commit".to_string(),
        ));
    }
    let target = config_snapshot_path();
    fs::create_dir_all(config_build_dir()).map_err(|source| ConfigError::Write {
        path: target.clone(),
        source,
    })?;
    fs::rename(&candidate, &target).map_err(|source| ConfigError::Write {
        path: target.clone(),
        source,
    })?;
    if let Some(parent) = target.parent() {
        if let Ok(directory) = fs::File::open(parent) {
            let _ = directory.sync_all();
        }
    }
    Ok(())
}

/// Remove an uncommitted candidate snapshot, if any.
pub fn discard_config_candidate() {
    let _ = fs::remove_file(config_candidate_path());
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), ConfigError> {
    let parent = path
        .parent()
        .filter(|candidate| !candidate.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|source| ConfigError::Write {
        path: path.to_path_buf(),
        source,
    })?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("lugide-config");
    let pid = std::process::id();
    for attempt in 0..100u32 {
        let temp_path = parent.join(format!(".{file_name}.tmp-{pid}-{attempt}"));
        let mut file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(source) => {
                return Err(ConfigError::Write {
                    path: path.to_path_buf(),
                    source,
                })
            }
        };
        let write_result = file.write_all(bytes).and_then(|_| file.sync_all());
        drop(file);
        if let Err(source) = write_result {
            let _ = fs::remove_file(&temp_path);
            return Err(ConfigError::Write {
                path: path.to_path_buf(),
                source,
            });
        }
        if let Err(source) = fs::rename(&temp_path, path) {
            let _ = fs::remove_file(&temp_path);
            return Err(ConfigError::Write {
                path: path.to_path_buf(),
                source,
            });
        }
        if let Ok(directory) = fs::File::open(parent) {
            let _ = directory.sync_all();
        }
        return Ok(());
    }
    Err(ConfigError::Write {
        path: path.to_path_buf(),
        source: std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "could not allocate a temporary file name",
        ),
    })
}

/// Materialize the managed configuration SDK source into the user config dir.
///
/// Files are compared against the embedded source and atomically updated when
/// their contents differ. Returns the SDK directory.
pub fn ensure_config_sdk() -> Result<PathBuf, ConfigError> {
    let sdk_dir = config_sdk_dir();
    let files = [("Cargo.toml", SDK_CARGO_TOML), ("src/lib.rs", SDK_LIB_RS)];
    for (relative, content) in files {
        let path = sdk_dir.join(relative);
        let needs_write = match fs::read(&path) {
            Ok(existing) => existing != content.as_bytes(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
            Err(source) => return Err(ConfigError::Read { path, source }),
        };
        if needs_write {
            atomic_write(&path, content.as_bytes())?;
        }
    }
    Ok(sdk_dir)
}

fn write_new_file(path: &Path, contents: &[u8]) -> Result<(), ConfigError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| ConfigError::Write {
            path: path.to_path_buf(),
            source,
        })?;
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|source| {
            if source.kind() == std::io::ErrorKind::AlreadyExists {
                ConfigError::Migration(format!(
                    "refusing to overwrite existing file {}",
                    path.display()
                ))
            } else {
                ConfigError::Write {
                    path: path.to_path_buf(),
                    source,
                }
            }
        })?;
    file.write_all(contents)
        .and_then(|_| file.sync_all())
        .map_err(|source| ConfigError::Write {
            path: path.to_path_buf(),
            source,
        })
}

fn write_config_project(
    manifest: &str,
    main_source: &str,
    warnings: Vec<String>,
    source_toml: Option<PathBuf>,
) -> Result<MigrationResult, ConfigError> {
    let project_dir = config_project_dir();
    let manifest_path = config_project_manifest();
    let main_path = project_dir.join("src").join("main.rs");
    if manifest_path.exists() || main_path.exists() {
        return Err(ConfigError::Migration(format!(
            "configuration project already exists at {}; refusing to overwrite",
            project_dir.display()
        )));
    }
    ensure_config_sdk()?;
    write_new_file(&manifest_path, manifest.as_bytes())?;
    if let Err(error) = write_new_file(&main_path, main_source.as_bytes()) {
        let _ = fs::remove_file(&manifest_path);
        return Err(error);
    }
    Ok(MigrationResult {
        project_dir,
        manifest_path,
        main_path,
        warnings,
        source_toml,
    })
}

/// Create a starter native Rust configuration project and materialize the SDK.
///
/// Never overwrites existing files.
pub fn init_config_project() -> Result<MigrationResult, ConfigError> {
    let mut warnings = Vec::new();
    let legacy = legacy_config_path();
    if legacy.exists() {
        warnings.push(format!(
            "legacy TOML configuration {} exists; run :LugideMigrateConfig to migrate it",
            legacy.display()
        ));
    }
    write_config_project(CONFIG_PROJECT_MANIFEST, STARTER_MAIN_RS, warnings, None)
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct LegacyTomlConfig {
    leader: String,
    timeoutlen: u64,
    extensions_dir: Option<String>,
    options: crate::Options,
    mappings: Vec<crate::MappingConfig>,
}

impl Default for LegacyTomlConfig {
    fn default() -> Self {
        Self {
            leader: "\\".to_string(),
            timeoutlen: 1000,
            extensions_dir: None,
            options: crate::Options::default(),
            mappings: Vec::new(),
        }
    }
}

/// Migrate the legacy TOML configuration into a native Rust project.
///
/// Refuses to overwrite an existing configuration project and never modifies
/// or deletes `config.toml`. All legacy fields and mappings are converted or a
/// clear migration error is returned.
pub fn migrate_legacy_toml() -> Result<MigrationResult, ConfigError> {
    let source_path = legacy_config_path();
    if !source_path.is_file() {
        return Err(ConfigError::Migration(format!(
            "legacy TOML configuration not found at {}",
            source_path.display()
        )));
    }
    let project_dir = config_project_dir();
    if config_project_manifest().exists() || project_dir.join("src").join("main.rs").exists() {
        return Err(ConfigError::Migration(format!(
            "configuration project already exists at {}; refusing to overwrite",
            project_dir.display()
        )));
    }
    let text = fs::read_to_string(&source_path).map_err(|source| ConfigError::Read {
        path: source_path.clone(),
        source,
    })?;
    let legacy: LegacyTomlConfig = toml::from_str(&text).map_err(|source| ConfigError::Parse {
        path: source_path.clone(),
        source,
    })?;
    let mut warnings = Vec::new();
    let main_source = render_migrated_source(&legacy, &mut warnings)?;
    warnings.push(format!(
        "legacy TOML configuration {} was preserved and is no longer read by Lugide",
        source_path.display()
    ));
    write_config_project(
        CONFIG_PROJECT_MANIFEST,
        &main_source,
        warnings,
        Some(source_path),
    )
}

fn legacy_leader_key(leader: &str, warnings: &mut Vec<String>) -> Result<KeyEvent, ConfigError> {
    if leader.is_empty() {
        warnings.push("legacy leader was empty; using the default leader '\\\\'".to_string());
        return Ok(KeyEvent::char('\\'));
    }
    let keys = parse_key_notation(leader, None).map_err(|error| {
        ConfigError::Migration(format!("invalid leader key notation '{leader}': {error}"))
    })?;
    if keys.is_empty() {
        warnings.push("legacy leader was empty; using the default leader '\\\\'".to_string());
        return Ok(KeyEvent::char('\\'));
    }
    if keys.len() > 1 {
        warnings.push(format!(
            "legacy leader '{leader}' contains {} keys; only the first key is used",
            keys.len()
        ));
    }
    Ok(keys[0])
}

fn key_event_expression(key: &KeyEvent) -> Result<String, String> {
    let base = match key.code {
        KeyCode::Char(ch) => format!("Key::Char({})", rust_char_literal(ch)),
        KeyCode::Enter => "Key::Enter".to_string(),
        KeyCode::Esc => "Key::Esc".to_string(),
        KeyCode::Tab => "Key::Tab".to_string(),
        KeyCode::BackTab => "Key::Shift(Box::new(Key::Tab))".to_string(),
        KeyCode::Backspace => "Key::Backspace".to_string(),
        KeyCode::Delete => "Key::Delete".to_string(),
        KeyCode::Insert => "Key::Insert".to_string(),
        KeyCode::Up => "Key::Up".to_string(),
        KeyCode::Down => "Key::Down".to_string(),
        KeyCode::Left => "Key::Left".to_string(),
        KeyCode::Right => "Key::Right".to_string(),
        KeyCode::Home => "Key::Home".to_string(),
        KeyCode::End => "Key::End".to_string(),
        KeyCode::PageUp => "Key::PageUp".to_string(),
        KeyCode::PageDown => "Key::PageDown".to_string(),
        KeyCode::F(number) => format!("Key::F({number})"),
    };
    let mut expression = base;
    if key.modifiers.shift && key.code != KeyCode::BackTab {
        expression = format!("Key::Shift(Box::new({expression}))");
    }
    if key.modifiers.alt {
        expression = format!("Key::Alt(Box::new({expression}))");
    }
    if key.modifiers.ctrl {
        expression = format!("Key::Ctrl(Box::new({expression}))");
    }
    Ok(expression)
}

fn mode_expression(canonical: &str) -> &'static str {
    match canonical {
        "insert" => "Mode::Insert",
        "visual" => "Mode::Visual",
        "cmdline" => "Mode::Cmdline",
        "terminal" => "Mode::Terminal",
        _ => "Mode::Normal",
    }
}

fn render_migrated_source(
    legacy: &LegacyTomlConfig,
    warnings: &mut Vec<String>,
) -> Result<String, ConfigError> {
    validate_options(&legacy.options)
        .map_err(|reason| ConfigError::Migration(format!("legacy options: {reason}")))?;
    let leader_key = legacy_leader_key(&legacy.leader, warnings)?;
    let leader_expression = key_event_expression(&leader_key).map_err(|reason| {
        ConfigError::Migration(format!("legacy leader '{}': {reason}", legacy.leader))
    })?;

    let mut output = String::new();
    output.push_str("use lugide_config_sdk::prelude::*;\n\n");
    output.push_str("fn main() {\n");
    output.push_str("    if let Err(err) = run(configure) {\n");
    output.push_str("        eprintln!(\"lugide config: {err}\");\n");
    output.push_str("        std::process::exit(1);\n");
    output.push_str("    }\n}\n\n");
    output.push_str("fn configure(config: &mut ConfigBuilder) -> Result<(), ConfigError> {\n");
    output.push_str(&format!("    config.leader({leader_expression});\n"));
    output.push_str(&format!("    config.timeoutlen({});\n", legacy.timeoutlen));
    if let Some(extensions_dir) = &legacy.extensions_dir {
        output.push_str(&format!(
            "    config.extensions_dir({});\n",
            rust_string_literal(extensions_dir)
        ));
    }
    let options = &legacy.options;
    output.push_str("    config\n        .options()\n");
    output.push_str(&format!("        .number({})\n", options.number));
    output.push_str(&format!(
        "        .relativenumber({})\n",
        options.relativenumber
    ));
    output.push_str(&format!("        .ignorecase({})\n", options.ignorecase));
    output.push_str(&format!("        .smartcase({})\n", options.smartcase));
    output.push_str(&format!("        .hlsearch({})\n", options.hlsearch));
    output.push_str(&format!("        .wrapscan({})\n", options.wrapscan));
    output.push_str(&format!("        .wrap({})\n", options.wrap));
    output.push_str(&format!("        .tabstop({})\n", options.tabstop));
    output.push_str(&format!("        .shiftwidth({})\n", options.shiftwidth));
    output.push_str(&format!("        .expandtab({})\n", options.expandtab));
    output.push_str(&format!("        .autoindent({})\n", options.autoindent));
    output.push_str(&format!("        .scrolloff({})\n", options.scrolloff));
    output.push_str(&format!("        .showmode({})\n", options.showmode));
    output.push_str(&format!("        .ruler({})\n", options.ruler));
    output.push_str(&format!("        .syntax({})\n", options.syntax));
    output.push_str(&format!("        .foldenable({})\n", options.foldenable));
    output.push_str(&format!("        .showmatch({})\n", options.showmatch));
    output.push_str(&format!("        .keyhint({});\n", options.keyhint));

    for (index, mapping) in legacy.mappings.iter().enumerate() {
        let number = index + 1;
        let canonical_mode = canonical_mapping_mode(&mapping.mode).ok_or_else(|| {
            ConfigError::Migration(format!(
                "mapping #{number}: invalid mode '{}'; cannot migrate",
                mapping.mode
            ))
        })?;
        if mapping.lhs.is_empty() {
            return Err(ConfigError::Migration(format!(
                "mapping #{number}: lhs must not be empty; cannot migrate"
            )));
        }
        let lhs_keys = parse_key_notation(&mapping.lhs, Some(leader_key)).map_err(|error| {
            ConfigError::Migration(format!(
                "mapping #{number}: invalid lhs '{}': {error}; cannot migrate",
                mapping.lhs
            ))
        })?;
        if lhs_keys.is_empty() {
            return Err(ConfigError::Migration(format!(
                "mapping #{number}: lhs must not be empty; cannot migrate"
            )));
        }
        parse_key_notation(&mapping.rhs, Some(leader_key)).map_err(|error| {
            ConfigError::Migration(format!(
                "mapping #{number}: invalid rhs '{}': {error}; cannot migrate",
                mapping.rhs
            ))
        })?;
        output.push_str(&format!(
            "    config.map_keys({}, {}, {}, {});\n",
            mode_expression(canonical_mode),
            rust_string_literal(&mapping.lhs),
            rust_string_literal(&mapping.rhs),
            if mapping.is_recursive() {
                "true"
            } else {
                "false"
            }
        ));
    }
    output.push_str("    Ok(())\n}\n");
    Ok(output)
}

fn rust_string_literal(value: &str) -> String {
    let mut output = String::with_capacity(value.len() + 2);
    output.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => output.push_str("\\\\"),
            '"' => output.push_str("\\\""),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            ch if ch.is_control() => {
                output.push_str(&format!("\\u{{{:x}}}", ch as u32));
            }
            ch => output.push(ch),
        }
    }
    output.push('"');
    output
}

fn rust_char_literal(ch: char) -> String {
    match ch {
        '\\' => "'\\\\'".to_string(),
        '\'' => "'\\''".to_string(),
        '\n' => "'\\n'".to_string(),
        '\r' => "'\\r'".to_string(),
        '\t' => "'\\t'".to_string(),
        ch if ch.is_control() => format!("'\\u{{{:x}}}'", ch as u32),
        ch => format!("'{ch}'"),
    }
}

fn project_package_name(manifest: &Path) -> Option<String> {
    let text = fs::read_to_string(manifest).ok()?;
    let value: toml::Value = toml::from_str(&text).ok()?;
    value
        .get("package")?
        .get("name")?
        .as_str()
        .map(ToString::to_string)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn truncate_text(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &text[..end])
}

struct BoundedOutput {
    lines: Vec<String>,
    bytes: usize,
    truncated: bool,
}

impl BoundedOutput {
    fn new() -> Self {
        Self {
            lines: Vec::new(),
            bytes: 0,
            truncated: false,
        }
    }

    fn push_line(&mut self, line: &str) {
        if self.truncated {
            return;
        }
        if self.lines.len() >= MAX_OUTPUT_LINES
            || self.bytes.saturating_add(line.len()).saturating_add(1) > MAX_OUTPUT_BYTES
        {
            self.truncated = true;
            return;
        }
        self.bytes += line.len() + 1;
        self.lines.push(line.to_string());
    }

    fn push_block(&mut self, text: &str) {
        for line in text.lines() {
            if self.truncated {
                break;
            }
            self.push_line(line);
        }
    }

    fn render(&self) -> String {
        let mut output = self.lines.join("\n");
        if self.truncated {
            if !output.is_empty() {
                output.push('\n');
            }
            output.push_str("[output truncated]");
        }
        output
    }
}

struct BuildCapture {
    output: BoundedOutput,
    errors: Vec<String>,
    errors_truncated: bool,
    artifact: Option<PathBuf>,
    package_name: String,
}

impl BuildCapture {
    fn push_error(&mut self, message: &str) {
        let trimmed = message.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.errors.len() >= MAX_ERRORS {
            self.errors_truncated = true;
            return;
        }
        self.errors.push(truncate_text(trimmed, MAX_ERROR_BYTES));
    }
}

fn handle_cargo_message(value: &serde_json::Value, capture: &Arc<Mutex<BuildCapture>>) {
    let reason = value
        .get("reason")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    match reason {
        "compiler-message" => {
            let Some(message) = value.get("message") else {
                return;
            };
            let level = message
                .get("level")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let rendered = message
                .get("rendered")
                .and_then(serde_json::Value::as_str)
                .filter(|text| !text.trim().is_empty());
            let fallback = message
                .get("message")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("compiler diagnostic");
            let text = rendered.unwrap_or(fallback);
            let mut state = lock(capture.as_ref());
            state.output.push_block(text);
            if level == "error" {
                state.push_error(text);
            }
        }
        "compiler-artifact" => {
            let Some(executable) = value
                .get("executable")
                .and_then(serde_json::Value::as_str)
                .filter(|path| !path.is_empty())
            else {
                return;
            };
            let target = value.get("target");
            let target_name = target
                .and_then(|target| target.get("name"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let is_binary = target
                .and_then(|target| target.get("kind"))
                .and_then(serde_json::Value::as_array)
                .map(|kinds| kinds.iter().any(|kind| kind.as_str() == Some("bin")))
                .unwrap_or(false);
            if !is_binary {
                return;
            }
            let package_id = value
                .get("package_id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let mut state = lock(capture.as_ref());
            let package = state.package_name.clone();
            let matches_package = target_name == package
                || package_id.contains(&format!("#{package}@"))
                || package_id.contains(&format!("#{package} "))
                || package_id.starts_with(&format!("{package} "));
            if matches_package || state.artifact.is_none() {
                state.artifact = Some(PathBuf::from(executable));
            }
        }
        _ => {}
    }
}

const MAX_BUILD_LINE_BYTES: usize = 256 * 1024;

enum BoundedLine {
    Line(String),
    Oversized,
}

fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    limit: usize,
) -> std::io::Result<Option<BoundedLine>> {
    let mut buffer: Vec<u8> = Vec::new();
    let mut oversized = false;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            if buffer.is_empty() && !oversized {
                return Ok(None);
            }
            break;
        }
        if let Some(pos) = available.iter().position(|b| *b == b'\n') {
            if !oversized {
                let piece = &available[..pos];
                if buffer.len().saturating_add(piece.len()) > limit {
                    oversized = true;
                } else {
                    buffer.extend_from_slice(piece);
                }
            }
            reader.consume(pos + 1);
            break;
        }
        let len = available.len();
        if !oversized {
            if buffer.len().saturating_add(len) > limit {
                oversized = true;
            } else {
                buffer.extend_from_slice(available);
            }
        }
        reader.consume(len);
    }
    if oversized {
        Ok(Some(BoundedLine::Oversized))
    } else {
        Ok(Some(BoundedLine::Line(
            String::from_utf8_lossy(&buffer).into_owned(),
        )))
    }
}

struct ReaderThread {
    handle: Option<JoinHandle<()>>,
    done: mpsc::Receiver<()>,
}

impl ReaderThread {
    fn spawn<F: FnOnce() + Send + 'static>(function: F) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel();
        let handle = std::thread::Builder::new()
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

    fn join_within(&mut self, timeout: Duration) {
        let Some(handle) = self.handle.take() else {
            return;
        };
        match self.done.recv_timeout(timeout) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                let _ = handle.join();
            }
            Err(RecvTimeoutError::Timeout) => {
                // Bounded shutdown: do not block indefinitely on a stuck reader.
                drop(handle);
            }
        }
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
    let deadline = Instant::now() + Duration::from_millis(500);
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

fn read_build_stdout<R: Read>(pipe: R, capture: Arc<Mutex<BuildCapture>>) {
    let mut reader = BufReader::new(pipe);
    loop {
        let line = match read_bounded_line(&mut reader, MAX_BUILD_LINE_BYTES) {
            Ok(Some(BoundedLine::Line(line))) => line,
            Ok(Some(BoundedLine::Oversized)) => {
                lock(&capture)
                    .output
                    .push_line("[oversized compiler output line truncated]");
                continue;
            }
            Ok(None) | Err(_) => break,
        };
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<serde_json::Value>(&line) {
            Ok(message) => handle_cargo_message(&message, &capture),
            Err(_) => lock(&capture).output.push_line(&line),
        }
    }
}

fn read_build_stderr<R: Read>(pipe: R, capture: Arc<Mutex<BuildCapture>>) {
    let mut reader = BufReader::new(pipe);
    loop {
        let line = match read_bounded_line(&mut reader, MAX_BUILD_LINE_BYTES) {
            Ok(Some(BoundedLine::Line(line))) => line,
            Ok(Some(BoundedLine::Oversized)) => {
                lock(&capture)
                    .output
                    .push_line("[oversized build stderr line truncated]");
                continue;
            }
            Ok(None) | Err(_) => break,
        };
        lock(&capture).output.push_line(&line);
    }
}

/// Compile/run/validate the Rust configuration project and stage a validated
/// candidate snapshot without replacing the active snapshot yet.
///
/// Intended to be called from a background thread, never from the UI thread.
/// Call [`commit_config_candidate`] once the full rebuild succeeds, or
/// [`discard_config_candidate`] to abandon it.
pub fn compile_config_project() -> ConfigRebuildResult {
    discard_config_candidate();
    let manifest = config_project_manifest();
    if !manifest.is_file() {
        return ConfigRebuildResult::NotPresent;
    }
    if let Err(error) = ensure_config_sdk() {
        return ConfigRebuildResult::Failed {
            errors: vec![format!("failed to prepare configuration SDK: {error}")],
            output: String::new(),
        };
    }
    let target_dir = config_build_dir().join("target");
    if let Err(error) = fs::create_dir_all(&target_dir) {
        return ConfigRebuildResult::Failed {
            errors: vec![format!(
                "failed to create configuration build directory {}: {error}",
                target_dir.display()
            )],
            output: String::new(),
        };
    }
    let package_name =
        project_package_name(&manifest).unwrap_or_else(|| "lugide-config".to_string());
    let capture = Arc::new(Mutex::new(BuildCapture {
        output: BoundedOutput::new(),
        errors: Vec::new(),
        errors_truncated: false,
        artifact: None,
        package_name: package_name.clone(),
    }));

    let mut command = Command::new("cargo");
    command
        .arg("build")
        .arg("--manifest-path")
        .arg(&manifest)
        .arg("--release")
        .arg("--message-format=json")
        .arg("--target-dir")
        .arg(&target_dir)
        .env("CARGO_TERM_COLOR", "never")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_process_group(&mut command);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return ConfigRebuildResult::Failed {
                errors: vec![format!("failed to start cargo build: {error}")],
                output: String::new(),
            }
        }
    };
    let mut stdout_thread = match child.stdout.take() {
        Some(stdout) => {
            let capture = Arc::clone(&capture);
            match ReaderThread::spawn(move || read_build_stdout(stdout, capture)) {
                Ok(thread) => Some(thread),
                Err(error) => {
                    terminate_process_group(&mut child);
                    return ConfigRebuildResult::Failed {
                        errors: vec![format!(
                            "failed to spawn cargo stdout reader thread: {error}"
                        )],
                        output: String::new(),
                    };
                }
            }
        }
        None => None,
    };
    let mut stderr_thread = match child.stderr.take() {
        Some(stderr) => {
            let capture = Arc::clone(&capture);
            match ReaderThread::spawn(move || read_build_stderr(stderr, capture)) {
                Ok(thread) => Some(thread),
                Err(error) => {
                    terminate_process_group(&mut child);
                    if let Some(thread) = stdout_thread.as_mut() {
                        thread.join_within(Duration::from_millis(500));
                    }
                    return ConfigRebuildResult::Failed {
                        errors: vec![format!(
                            "failed to spawn cargo stderr reader thread: {error}"
                        )],
                        output: String::new(),
                    };
                }
            }
        }
        None => None,
    };

    let start = Instant::now();
    let mut timed_out = false;
    let mut wait_error: Option<String> = None;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if start.elapsed() >= COMPILE_TIMEOUT {
                    terminate_process_group(&mut child);
                    timed_out = true;
                    break None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => {
                terminate_process_group(&mut child);
                wait_error = Some(format!("failed to wait for cargo build: {error}"));
                break None;
            }
        }
    };
    let join_timeout = Duration::from_millis(1000);
    if let Some(thread) = stdout_thread.as_mut() {
        thread.join_within(join_timeout);
    }
    if let Some(thread) = stderr_thread.as_mut() {
        thread.join_within(join_timeout);
    }
    if timed_out {
        let output = lock(&capture).output.render();
        return ConfigRebuildResult::Failed {
            errors: vec![format!(
                "configuration build timed out after {} seconds",
                COMPILE_TIMEOUT.as_secs()
            )],
            output,
        };
    }
    if let Some(error) = wait_error {
        let output = lock(&capture).output.render();
        return ConfigRebuildResult::Failed {
            errors: vec![error],
            output,
        };
    }

    let (output, artifact, mut errors) = {
        let state = lock(&capture);
        let mut errors = state.errors.clone();
        if state.errors_truncated {
            errors.push(format!(
                "additional compiler errors omitted (limit {MAX_ERRORS})"
            ));
        }
        (state.output.render(), state.artifact.clone(), errors)
    };

    let build_succeeded = matches!(status, Some(status) if status.success());
    if !build_succeeded {
        if errors.is_empty() {
            let from_output = output
                .lines()
                .find(|line| line.trim_start().starts_with("error"))
                .map(|line| line.trim().to_string());
            let fallback = match status {
                Some(status) => format!("cargo build failed ({status})"),
                None => "cargo build failed".to_string(),
            };
            errors.push(from_output.unwrap_or(fallback));
        }
        return ConfigRebuildResult::Failed { errors, output };
    }

    let fallback_name = if cfg!(windows) {
        format!("{package_name}.exe")
    } else {
        package_name.clone()
    };
    let executable = match artifact {
        Some(path) if path.is_file() => Some(path),
        _ => {
            let candidate = target_dir.join("release").join(&fallback_name);
            if candidate.is_file() {
                Some(candidate)
            } else {
                None
            }
        }
    };
    let Some(executable) = executable else {
        return ConfigRebuildResult::Failed {
            errors: vec![format!(
                "cargo build succeeded but no binary artifact was found for package '{package_name}'"
            )],
            output,
        };
    };
    run_candidate(&executable)
}

/// Build/validate the configuration project and, on success, atomically commit
/// the staged snapshot as the active configuration.
pub fn rebuild_config_project() -> ConfigRebuildResult {
    match compile_config_project() {
        ConfigRebuildResult::Success(config) => match commit_config_candidate() {
            Ok(()) => ConfigRebuildResult::Success(config),
            Err(error) => ConfigRebuildResult::Failed {
                errors: vec![format!("failed to commit configuration snapshot: {error}")],
                output: String::new(),
            },
        },
        other => other,
    }
}

#[derive(Default)]
struct ProgramCapture {
    stdout: Vec<u8>,
    stdout_truncated: bool,
    stdout_done: bool,
    stderr: Vec<u8>,
    stderr_truncated: bool,
    stderr_done: bool,
}

fn append_capped(target: &mut Vec<u8>, truncated: &mut bool, limit: usize, chunk: &[u8]) {
    if *truncated {
        return;
    }
    let remaining = limit.saturating_sub(target.len());
    if chunk.len() > remaining {
        target.extend_from_slice(&chunk[..remaining]);
        *truncated = true;
    } else {
        target.extend_from_slice(chunk);
    }
}

fn read_program_output<R: Read>(
    mut reader: R,
    limit: usize,
    capture: Arc<Mutex<ProgramCapture>>,
    is_stdout: bool,
) {
    let mut buffer = [0u8; 8192];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                let mut state = lock(capture.as_ref());
                let ProgramCapture {
                    stdout,
                    stdout_truncated,
                    stderr,
                    stderr_truncated,
                    ..
                } = &mut *state;
                if is_stdout {
                    append_capped(stdout, stdout_truncated, limit, &buffer[..count]);
                } else {
                    append_capped(stderr, stderr_truncated, limit, &buffer[..count]);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    let mut state = lock(capture.as_ref());
    if is_stdout {
        state.stdout_done = true;
    } else {
        state.stderr_done = true;
    }
}

fn render_program_stderr(state: &ProgramCapture) -> String {
    let mut text = String::from_utf8_lossy(&state.stderr).into_owned();
    if state.stderr_truncated {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str("[stderr truncated]");
    }
    text
}

fn wait_for_program_readers(capture: &Arc<Mutex<ProgramCapture>>) {
    let deadline = Instant::now() + Duration::from_millis(1000);
    loop {
        let done = {
            let state = lock(capture.as_ref());
            state.stdout_done && state.stderr_done
        };
        if done || Instant::now() >= deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn run_candidate(executable: &Path) -> ConfigRebuildResult {
    let mut command = Command::new(executable);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_process_group(&mut command);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return ConfigRebuildResult::Failed {
                errors: vec![format!(
                    "failed to start configuration program {}: {error}",
                    executable.display()
                )],
                output: String::new(),
            }
        }
    };
    let capture = Arc::new(Mutex::new(ProgramCapture::default()));
    let mut stdout_thread = match child.stdout.take() {
        Some(stdout) => {
            let capture = Arc::clone(&capture);
            match ReaderThread::spawn(move || {
                read_program_output(stdout, MAX_PROGRAM_STDOUT, capture, true)
            }) {
                Ok(thread) => Some(thread),
                Err(error) => {
                    terminate_process_group(&mut child);
                    return ConfigRebuildResult::Failed {
                        errors: vec![format!(
                            "failed to spawn configuration stdout reader thread: {error}"
                        )],
                        output: String::new(),
                    };
                }
            }
        }
        None => None,
    };
    let mut stderr_thread = match child.stderr.take() {
        Some(stderr) => {
            let capture = Arc::clone(&capture);
            match ReaderThread::spawn(move || {
                read_program_output(stderr, MAX_PROGRAM_STDERR, capture, false)
            }) {
                Ok(thread) => Some(thread),
                Err(error) => {
                    terminate_process_group(&mut child);
                    if let Some(thread) = stdout_thread.as_mut() {
                        thread.join_within(Duration::from_millis(500));
                    }
                    return ConfigRebuildResult::Failed {
                        errors: vec![format!(
                            "failed to spawn configuration stderr reader thread: {error}"
                        )],
                        output: String::new(),
                    };
                }
            }
        }
        None => None,
    };

    let start = Instant::now();
    let mut timed_out = false;
    let mut wait_error: Option<String> = None;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if start.elapsed() >= RUN_TIMEOUT {
                    terminate_process_group(&mut child);
                    timed_out = true;
                    break None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => {
                terminate_process_group(&mut child);
                wait_error = Some(format!("failed to wait for configuration program: {error}"));
                timed_out = true;
                break None;
            }
        }
    };
    let join_timeout = Duration::from_millis(1000);
    if let Some(thread) = stdout_thread.as_mut() {
        thread.join_within(join_timeout);
    }
    if let Some(thread) = stderr_thread.as_mut() {
        thread.join_within(join_timeout);
    }
    if timed_out {
        let stderr = lock(&capture);
        let output = render_program_stderr(&stderr);
        let message = wait_error.unwrap_or_else(|| {
            format!(
                "configuration program timed out after {} seconds",
                RUN_TIMEOUT.as_secs()
            )
        });
        return ConfigRebuildResult::Failed {
            errors: vec![message],
            output,
        };
    }
    wait_for_program_readers(&capture);
    let (stdout, stdout_truncated, stderr_text) = {
        let state = lock(&capture);
        (
            state.stdout.clone(),
            state.stdout_truncated,
            render_program_stderr(&state),
        )
    };

    match status {
        Some(status) if status.success() => {}
        Some(status) => {
            let mut errors = vec![format!("configuration program failed ({status})")];
            if let Some(line) = stderr_text
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
            {
                errors.push(line.to_string());
            }
            return ConfigRebuildResult::Failed {
                errors,
                output: stderr_text,
            };
        }
        None => {
            return ConfigRebuildResult::Failed {
                errors: vec!["configuration program failed".to_string()],
                output: stderr_text,
            }
        }
    }

    if stdout_truncated || stdout.len() > MAX_PROGRAM_STDOUT {
        return ConfigRebuildResult::Failed {
            errors: vec![format!(
                "configuration snapshot output exceeded {} bytes",
                MAX_PROGRAM_STDOUT
            )],
            output: stderr_text,
        };
    }
    match parse_snapshot_bytes(&stdout) {
        Ok(config) => match atomic_write(&config_candidate_path(), &stdout) {
            Ok(()) => ConfigRebuildResult::Success(Box::new(config)),
            Err(error) => ConfigRebuildResult::Failed {
                errors: vec![format!(
                    "failed to stage configuration snapshot candidate: {error}"
                )],
                output: stderr_text,
            },
        },
        Err(reason) => ConfigRebuildResult::Failed {
            errors: vec![format!("invalid configuration snapshot: {reason}")],
            output: stderr_text,
        },
    }
}
