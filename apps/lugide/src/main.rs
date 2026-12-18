use lugide_clipboard::{ClipboardEvent, ClipboardManager};
use lugide_config::{Config, ConfigRebuildResult};
use lugide_core::{
    Editor, EditorAction, EditorEvent, ExtensionActionRequest, ExtensionCommandInfo, FinderKind,
    Mode, TerminalId, VisualSelection,
};
use lugide_extension_host::{ExtensionHost, ExtensionRegistration, HostEvent, HostRequest};
use lugide_extension_sdk::{BufferInfo, EditorActionRequest, EditorState, Event, LogLevel};
use lugide_finder::{
    DirectoryProvider, FileProvider, FinderItem, FinderKind as FinderKindLib, FinderSession,
    GitFilesProvider, GrepProvider, PathFormatContext, PreviewDocument, PreviewRequest,
    PreviewSession, PreviewStatus, SearchProvider, StaticProvider,
};
use lugide_input::{
    format_keys, KeyCode, KeyEvent, MapMode, MappingContext, MappingEngine, MappingOrigin,
    MappingSurface, Resolution,
};
use lugide_terminal::{TerminalGeometry, TerminalManager, TerminalSpawnOptions};
use lugide_tui::{
    floating_terminal_layout, overlay_content_size, FinderDisplay, FinderPreview,
    FinderPreviewHighlight, FinderPreviewLine, FinderRow, GraphicsSupport, Overlay, RenderState,
    Renderer, TuiError, TuiEvent,
};
use std::collections::{HashMap, VecDeque};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

const VERSION: &str = env!("CARGO_PKG_VERSION");

const USAGE: &str = "\
Lugide - a Rust-native modal text editor

USAGE:
    lugide [OPTIONS] [FILE...]

ARGUMENTS:
    FILE...              Files to open (additional files are loaded as buffers)

OPTIONS:
    -h, --help           Show this help and exit
    -V, --version        Show version and exit

Run :help inside Lugide for keybindings, commands, options, and terminal usage.
Configuration: Rust project at $XDG_CONFIG_HOME/lugide/config/ (see docs/CONFIGURATION.md).
";

struct ShellJob {
    rx: Receiver<String>,
}

struct FinderUi {
    kind: FinderKind,
    kind_label: &'static str,
    session: FinderSession,
    query: String,
    cursor: usize,
    selected: usize,
    preview_session: PreviewSession,
    preview: Option<FinderPreview>,
    preview_key: Option<String>,
    preview_loading: bool,
    preview_enabled: bool,
    preview_scroll: usize,
    path_context: PathFormatContext,
    search_options: lugide_search::SearchOptions,
}

fn convert_preview(
    document: &PreviewDocument,
    scroll: usize,
    path_context: &PathFormatContext,
) -> FinderPreview {
    let message = match &document.status {
        PreviewStatus::Ready => None,
        PreviewStatus::Empty => Some("Empty file".to_string()),
        PreviewStatus::Missing => Some("File not found".to_string()),
        PreviewStatus::Binary => Some("Binary file (preview unavailable)".to_string()),
        PreviewStatus::Unreadable(reason) => Some(format!("Preview unavailable: {reason}")),
    };
    let lines = document
        .lines
        .iter()
        .map(|line| FinderPreviewLine {
            number: line.number,
            text: line.text.clone(),
            syntax: line
                .syntax
                .iter()
                .map(|span| FinderPreviewHighlight {
                    start: span.start,
                    end: span.end,
                    group: span.group,
                })
                .collect(),
            matches: line.matches.clone(),
            is_focus: line.is_focus,
        })
        .collect();
    FinderPreview {
        title: document
            .path
            .as_ref()
            .map(|path| path_context.format(path))
            .unwrap_or_default(),
        lines,
        first_line: document.first_line,
        total_lines: document.total_lines,
        focused_line: document.focused_line,
        selected_match: document.selected_match,
        truncated: document.truncated,
        loading: false,
        message,
        scroll,
    }
}

impl FinderUi {
    fn new(kind: FinderKind, editor: &Editor) -> Self {
        let cwd = editor.cwd().to_path_buf();
        let path_context = PathFormatContext::for_workspace(cwd.clone());
        let search_options = editor.search_options();
        let (label, provider): (&'static str, Box<dyn SearchProvider>) = match kind {
            FinderKind::Files => (
                "files",
                Box::new(
                    FileProvider::new(cwd.clone())
                        .hidden(false)
                        .respect_gitignore(true)
                        .max_items(50_000),
                ),
            ),
            FinderKind::Directories => (
                "directories",
                Box::new(
                    DirectoryProvider::new(cwd.clone())
                        .hidden(false)
                        .respect_gitignore(true)
                        .max_items(20_000),
                ),
            ),
            FinderKind::Buffers => {
                let active_id = editor.current_window().buffer_id();
                let active_cursor = editor.current_window().cursor();
                let items: Vec<FinderItem> = editor
                    .buffers()
                    .iter()
                    .filter(|buffer| buffer.terminal_id().is_none())
                    .map(|buffer| {
                        let title = buffer
                            .path()
                            .map(|path| path_context.format(path))
                            .unwrap_or_else(|| buffer.display_name());
                        let detail = if buffer.is_directory() {
                            format!("buffer {} [dir]", buffer.id())
                        } else {
                            format!("buffer {}", buffer.id())
                        };
                        let item = FinderItem::new(
                            format!("buffer:{}", buffer.id()),
                            title,
                            detail,
                            buffer.path().map(|path| path.to_path_buf()),
                            FinderKindLib::Buffers,
                        );
                        if buffer.id() == active_id {
                            item.with_location(lugide_finder::FinderLocation::new(
                                active_cursor.line,
                                active_cursor.col,
                            ))
                        } else {
                            item
                        }
                    })
                    .collect();
                (
                    "buffers",
                    Box::new(StaticProvider::for_kind(FinderKindLib::Buffers, items)),
                )
            }
            FinderKind::Recent => {
                let items: Vec<FinderItem> = editor
                    .recent_files()
                    .iter()
                    .map(|path| {
                        FinderItem::new(
                            path.to_string_lossy(),
                            path_context.format(path),
                            "recent file".to_string(),
                            Some(path.clone()),
                            FinderKindLib::Recent,
                        )
                    })
                    .collect();
                (
                    "recent files",
                    Box::new(StaticProvider::for_kind(FinderKindLib::Recent, items)),
                )
            }
            FinderKind::Grep => (
                "grep",
                Box::new(
                    GrepProvider::new(cwd.clone())
                        .hidden(false)
                        .respect_gitignore(true)
                        .max_files(20_000)
                        .max_matches(500)
                        .ignorecase(search_options.ignorecase)
                        .smartcase(search_options.smartcase),
                ),
            ),
            FinderKind::GitFiles => (
                "git files",
                Box::new(GitFilesProvider::new(cwd).max_items(50_000)),
            ),
            FinderKind::Commands => {
                let items: Vec<FinderItem> = lugide_ex::command_names()
                    .into_iter()
                    .map(|name| {
                        FinderItem::new(
                            format!("command:{name}"),
                            name,
                            "Ex command".to_string(),
                            None,
                            FinderKindLib::Commands,
                        )
                    })
                    .collect();
                (
                    "commands",
                    Box::new(StaticProvider::for_kind(FinderKindLib::Commands, items)),
                )
            }
        };
        Self {
            kind,
            kind_label: label,
            session: FinderSession::new(provider),
            query: String::new(),
            cursor: 0,
            selected: 0,
            preview_session: PreviewSession::new(),
            preview: None,
            preview_key: None,
            preview_loading: false,
            preview_enabled: !matches!(kind, FinderKind::Commands),
            preview_scroll: 0,
            path_context,
            search_options,
        }
    }

    fn is_loading(&self) -> bool {
        self.session.is_loading() || self.preview_loading || self.preview_session.is_loading()
    }

    fn poll(&mut self, editor: &Editor) -> bool {
        let mut changed = false;
        let previous_id = self.selected_item().map(|item| item.id);
        if self.session.poll() {
            changed = true;
            let len = self.session.results().len();
            if len == 0 {
                self.selected = 0;
            } else if let Some(id) = previous_id {
                self.selected = self
                    .session
                    .results()
                    .iter()
                    .position(|found| found.item.id == id)
                    .unwrap_or(self.selected.min(len - 1));
            } else {
                self.selected = self.selected.min(len - 1);
            }
            self.preview_key = None;
        }
        if self.preview_session.poll() {
            self.preview = self
                .preview_session
                .latest()
                .map(|document| convert_preview(document, self.preview_scroll, &self.path_context));
            changed = true;
        }
        let loading = self.preview_session.is_loading();
        if loading != self.preview_loading {
            self.preview_loading = loading;
            changed = true;
        }
        if self.ensure_preview(editor) {
            changed = true;
        }
        changed
    }

    fn set_query(&mut self, query: String, cursor: usize) {
        self.query = query;
        self.cursor = cursor.min(self.query.chars().count());
        self.selected = 0;
        self.preview_key = None;
        self.preview_scroll = 0;
        self.session.set_query(&self.query);
    }

    fn move_selection(&mut self, delta: isize) {
        let len = self.session.results().len();
        if len == 0 {
            self.selected = 0;
            return;
        }
        let current = self.selected.min(len - 1) as isize;
        self.selected = (current + delta).rem_euclid(len as isize) as usize;
        self.preview_key = None;
        self.preview_scroll = 0;
    }

    fn selected_item(&self) -> Option<FinderItem> {
        if !self.session.results_are_current(&self.query) {
            return None;
        }
        self.session
            .results()
            .get(self.selected)
            .map(|found| found.item.clone())
    }

    fn preview_request_for(&self, item: &FinderItem, editor: &Editor) -> PreviewRequest {
        let path = item.path.clone();
        let open_buffer = item
            .kind
            .eq(&FinderKindLib::Buffers)
            .then(|| {
                item.id
                    .strip_prefix("buffer:")
                    .and_then(|raw| raw.parse::<usize>().ok())
                    .and_then(|id| editor.buffer(id))
                    .map(|buffer| buffer.text())
            })
            .flatten()
            .or_else(|| {
                path.as_ref().and_then(|path| {
                    editor
                        .buffers()
                        .iter()
                        .find(|buffer| {
                            buffer.terminal_id().is_none()
                                && buffer.path().is_some_and(|candidate| candidate == path)
                        })
                        .map(|buffer| buffer.text())
                })
            });
        let mut request = match (open_buffer, path) {
            (Some(text), path) => PreviewRequest::buffer(text, path),
            (None, Some(path)) => PreviewRequest::file(path),
            (None, None) => PreviewRequest::buffer(item.title.clone(), None),
        };
        if let Some(location) = item.location {
            request = request.with_location(location);
        }
        if !self.query.is_empty() {
            request = request
                .with_query(self.query.clone(), matches!(self.kind, FinderKind::Grep))
                .with_search_options(self.search_options);
        }
        request
    }

    fn ensure_preview(&mut self, editor: &Editor) -> bool {
        if !self.preview_enabled {
            if self.preview.is_some() || self.preview_loading {
                self.preview = None;
                self.preview_loading = false;
                self.preview_session.clear();
                return true;
            }
            return false;
        }
        let selected = self.selected_item();
        let key = selected.as_ref().map(|item| {
            format!(
                "{}|{}|{}|{:?}|{:?}",
                self.kind_label, item.id, self.query, item.location, item.kind
            )
        });
        if key == self.preview_key {
            return false;
        }
        self.preview_key = key;
        self.preview_scroll = 0;
        self.preview = None;
        match selected {
            Some(item) => {
                let request = self.preview_request_for(&item, editor);
                self.preview_session.request(request);
                self.preview_loading = true;
            }
            None => {
                self.preview_session.clear();
                self.preview_loading = false;
            }
        }
        true
    }

    fn preview_scroll_by(&mut self, delta: isize) -> bool {
        let Some(preview) = self.preview.as_ref() else {
            return false;
        };
        let max_scroll = preview.lines.len().saturating_sub(1);
        let current = self.preview_scroll.min(max_scroll) as isize;
        let next = (current + delta).clamp(0, max_scroll as isize) as usize;
        if next == self.preview_scroll {
            return false;
        }
        self.preview_scroll = next;
        true
    }

    fn display(&self) -> FinderDisplay {
        let results_current = self.session.results_are_current(&self.query);
        let rows = if results_current {
            self.session.results().iter()
        } else {
            [].iter()
        }
        .map(|found| {
            let subtitle = found.item.subtitle.clone();
            FinderRow {
                title: found.item.title.clone(),
                subtitle,
                indices: found.indices.clone(),
                subtitle_indices: found.subtitle_indices.clone(),
            }
        })
        .collect::<Vec<_>>();
        let selected = self.selected.min(rows.len().saturating_sub(1));
        let loading = self.session.is_loading();
        let empty_text = if let Some(error) = self.session.query_error() {
            Some(format!("Regex error: {error}"))
        } else if rows.is_empty() && !loading {
            if matches!(self.kind, FinderKind::Grep) && self.query.trim().is_empty() {
                Some("Type a regex to search file contents…".to_string())
            } else if matches!(self.kind, FinderKind::GitFiles)
                && self.session.results().is_empty()
                && self.query.is_empty()
            {
                Some("Not inside a git repository / no matching files".to_string())
            } else {
                Some("No matches".to_string())
            }
        } else if rows.is_empty() && loading {
            Some("Searching…".to_string())
        } else {
            None
        };
        let preview = if self.preview_enabled {
            if let Some(preview) = &self.preview {
                let mut preview = preview.clone();
                preview.scroll = self.preview_scroll;
                Some(preview)
            } else if self.preview_loading {
                Some(FinderPreview {
                    loading: true,
                    message: Some("Loading preview…".to_string()),
                    title: self
                        .selected_item()
                        .map(|item| match item.path {
                            Some(path) => self.path_context.format(&path),
                            None => item.title,
                        })
                        .unwrap_or_default(),
                    ..FinderPreview::default()
                })
            } else {
                None
            }
        } else {
            None
        };
        FinderDisplay {
            query: self.query.clone(),
            cursor: self.cursor,
            kind_label: self.kind_label.to_string(),
            result_count: rows.len(),
            rows,
            selected,
            loading,
            empty_text,
            preview,
            preview_enabled: self.preview_enabled,
        }
    }
}

#[derive(Clone, Copy)]
struct PendingClipboardPaste {
    register: char,
    before: bool,
    count: usize,
    visual: Option<VisualSelection>,
}

struct App {
    editor: Editor,
    mappings: MappingEngine,
    terminals: TerminalManager,
    clipboard: ClipboardManager,
    pending_clipboard_pastes: HashMap<u64, PendingClipboardPaste>,
    finder: Option<FinderUi>,
    host: ExtensionHost,
    overlay: Option<Overlay>,
    pending_pagers: VecDeque<Overlay>,
    shell_jobs: Vec<ShellJob>,
    extension_registrations: Vec<ExtensionRegistration>,
    terminal_sizes: HashMap<TerminalId, TerminalGeometry>,
    active_config: Config,
    config_build_rx: Option<Receiver<ConfigRebuildResult>>,
    config_build_startup: bool,
    pending_config: Option<Config>,
    pending_unified: bool,
    last_screen_size: (u16, u16),
    last_cell_px: Option<(u32, u32)>,
    quit: bool,
    pending_interactive_shell: Option<PathBuf>,
    keyhint_root_view: bool,
    last_mapping_context: MappingContext,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut files = Vec::new();
    let mut parsing_flags = true;
    for arg in &args {
        if parsing_flags && arg == "--" {
            parsing_flags = false;
            continue;
        }
        if parsing_flags && (arg == "-h" || arg == "--help") {
            print!("{USAGE}");
            return;
        }
        if parsing_flags && (arg == "-V" || arg == "--version") {
            println!("lugide {VERSION}");
            return;
        }
        if parsing_flags && arg.starts_with('-') && arg != "-" {
            eprintln!("lugide: unknown option: {arg}");
            eprintln!("Try 'lugide --help' for more information.");
            std::process::exit(2);
        }
        if arg == "-" {
            eprintln!("lugide: reading from stdin is not supported; pass a file name");
            std::process::exit(2);
        }
        files.push(PathBuf::from(arg));
    }

    let loaded = lugide_config::load_startup();
    let mut app = match App::new(loaded.config, loaded.notices, &files) {
        Ok(a) => a,
        Err(err) => {
            eprintln!("lugide: {err}");
            std::process::exit(1);
        }
    };

    let mut renderer = match Renderer::new() {
        Ok(r) => r,
        Err(err) => {
            eprintln!("lugide: failed to initialize terminal: {err}");
            std::process::exit(1);
        }
    };
    let graphics = renderer.detect_graphics();
    app.terminals
        .set_graphics_capabilities(graphics.terminal_capabilities());
    let result = run_loop(&mut app, &mut renderer, graphics);

    app.clipboard.shutdown();
    app.host.shutdown();
    app.terminals.close_all();
    let _ = renderer.restore();
    if let Err(err) = result {
        eprintln!("lugide: {err}");
        std::process::exit(1);
    }
}

fn run_loop(
    app: &mut App,
    renderer: &mut Renderer,
    graphics: GraphicsSupport,
) -> Result<(), TuiError> {
    let mut dirty = true;
    loop {
        if app.quit || app.editor.should_quit() {
            break;
        }
        if app.editor.expire_notifications(Instant::now()) {
            dirty = true;
        }
        if app.poll_background() {
            dirty = true;
        }
        if let Some(cwd) = app.pending_interactive_shell.take() {
            renderer.suspend()?;
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string());
            match std::process::Command::new(shell).current_dir(&cwd).status() {
                Ok(status) if !status.success() => {
                    app.editor.notify(
                        lugide_core::MessageLevel::Warning,
                        format!("Shell exited with {status}"),
                    );
                }
                Err(err) => {
                    app.editor.notify(
                        lugide_core::MessageLevel::Error,
                        format!("Failed to start shell: {err}"),
                    );
                }
                _ => {}
            }
            renderer.resume()?;
            dirty = true;
        }
        if app.quit || app.editor.should_quit() {
            break;
        }
        if dirty {
            if let Ok((w, h)) = renderer.size() {
                app.editor.note_screen_size(w, h);
                app.sync_terminal_sizes(
                    w,
                    h,
                    renderer.window_pixel_size(),
                    renderer.cell_pixel_size(),
                );
            }
            let finder_display = app.finder.as_ref().map(FinderUi::display);
            let keyhints = app.compute_key_hints(finder_display.is_some());
            let state = RenderState {
                editor: &mut app.editor,
                terminals: &app.terminals,
                overlay: app.overlay.as_ref(),
                finder: finder_display.as_ref(),
                keyhints: keyhints.as_ref(),
                graphics,
            };
            renderer.draw(state)?;
            dirty = false;
        }
        let finder_loading = app.finder.as_ref().is_some_and(FinderUi::is_loading);
        let timeout = if app.terminals.has_pending() || finder_loading {
            Duration::from_millis(5)
        } else {
            Duration::from_millis(30)
        };
        match renderer.poll_event(timeout)? {
            Some(TuiEvent::Key(key)) => {
                if app.handle_key(key) {
                    dirty = true;
                }
            }
            Some(TuiEvent::Paste(text)) => {
                if app.finder.is_some() {
                    app.handle_finder_paste(&text);
                } else {
                    let actions = app.editor.handle_paste(&text);
                    app.handle_actions(actions);
                    app.drain_editor_events();
                }
                dirty = true;
            }
            Some(TuiEvent::Resize(_, _)) => {
                renderer.force_redraw();
                dirty = true;
            }
            None => {}
        }
    }
    Ok(())
}

impl App {
    fn new(config: Config, notices: Vec<String>, files: &[PathBuf]) -> Result<Self, String> {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let mut editor = Editor::new(config.options.clone(), cwd);
        editor.set_statusline_config(config.statusline.clone());
        editor.set_ui_config(config.ui.clone());
        let (mappings, mapping_errors) = create_mapping_engine(&config);
        editor.open_files(files);
        for notice in notices {
            editor.notify(lugide_core::MessageLevel::Warning, notice);
        }
        for err in mapping_errors {
            editor.notify(lugide_core::MessageLevel::Error, err);
        }

        let workspace_dir = config.extensions_dir();
        let staging_dir = lugide_config::cache_dir().join("extensions-build");
        let has_config_project = lugide_config::config_project_exists();
        let mut host = ExtensionHost::new(workspace_dir, staging_dir, Duration::from_secs(5));
        if !has_config_project {
            host.start_startup();
        }

        let mut app = Self {
            editor,
            mappings,
            terminals: TerminalManager::new(),
            clipboard: ClipboardManager::detect(),
            pending_clipboard_pastes: HashMap::new(),
            finder: None,
            host,
            overlay: None,
            pending_pagers: VecDeque::new(),
            shell_jobs: Vec::new(),
            extension_registrations: Vec::new(),
            terminal_sizes: HashMap::new(),
            active_config: config,
            config_build_rx: None,
            config_build_startup: false,
            pending_config: None,
            pending_unified: false,
            last_screen_size: (0, 0),
            last_cell_px: None,
            quit: false,
            pending_interactive_shell: None,
            keyhint_root_view: false,
            last_mapping_context: MappingContext::default(),
        };
        if has_config_project {
            app.spawn_config_build(true);
        }
        Ok(app)
    }

    fn spawn_config_build(&mut self, startup: bool) {
        if self.config_build_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.config_build_rx = Some(rx);
        self.config_build_startup = startup;
        let spawned = std::thread::Builder::new()
            .name("lugide-config-build".to_string())
            .spawn(move || {
                let result = lugide_config::compile_config_project();
                let _ = tx.send(result);
            });
        if let Err(err) = spawned {
            self.config_build_rx = None;
            lugide_config::discard_config_candidate();
            self.editor.notify(
                lugide_core::MessageLevel::Error,
                format!("Configuration build thread failed: {err}"),
            );
            if startup {
                self.host.start_startup();
            } else {
                self.pending_config = None;
                self.pending_unified = false;
            }
            return;
        }
        let message = if startup {
            "Building Rust configuration...".to_string()
        } else {
            "LugideRebuild: building Rust configuration...".to_string()
        };
        self.editor.notify(lugide_core::MessageLevel::Info, message);
    }

    fn poll_config_build(&mut self) -> bool {
        let Some(rx) = self.config_build_rx.take() else {
            return false;
        };
        match rx.try_recv() {
            Ok(result) => {
                self.finish_config_build(result);
                true
            }
            Err(mpsc::TryRecvError::Empty) => {
                self.config_build_rx = Some(rx);
                false
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.finish_config_build(ConfigRebuildResult::Failed {
                    errors: vec!["configuration build thread terminated unexpectedly".to_string()],
                    output: String::new(),
                });
                true
            }
        }
    }

    fn finish_config_build(&mut self, result: ConfigRebuildResult) {
        let startup = self.config_build_startup;
        match result {
            ConfigRebuildResult::NotPresent => {
                lugide_config::discard_config_candidate();
                if startup {
                    self.host.start_startup();
                } else if self.pending_unified {
                    self.start_extension_rebuild(None);
                }
            }
            ConfigRebuildResult::Success(config) => {
                if startup {
                    self.apply_config_runtime(&config);
                    self.active_config = *config;
                    self.commit_config_candidate();
                    self.editor.notify(
                        lugide_core::MessageLevel::Info,
                        "Loaded Rust configuration project".to_string(),
                    );
                    let workspace = self.active_config.extensions_dir();
                    if workspace.join("Cargo.toml").is_file() {
                        match self.host.begin_rebuild_with_workspace(workspace) {
                            Ok(()) => {}
                            Err(err) => self.editor.notify(
                                lugide_core::MessageLevel::Error,
                                format!("LugideRebuild: {err}"),
                            ),
                        }
                    }
                } else if self.pending_unified {
                    self.start_extension_rebuild(Some(*config));
                } else {
                    self.apply_config_runtime(&config);
                    self.active_config = *config;
                    self.commit_config_candidate();
                }
            }
            ConfigRebuildResult::Failed { errors, output } => {
                lugide_config::discard_config_candidate();
                let summary = if errors.is_empty() {
                    "configuration build failed".to_string()
                } else {
                    format!(
                        "configuration build failed: {}",
                        errors
                            .iter()
                            .take(1)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join("; ")
                    )
                };
                let prefix = if startup {
                    "Configuration error: "
                } else {
                    "LugideRebuild: "
                };
                self.editor.notify(
                    lugide_core::MessageLevel::Error,
                    format!("{prefix}{summary}; previous configuration preserved"),
                );
                let mut content = String::new();
                if !errors.is_empty() {
                    content.push_str(&errors.join("\n"));
                    content.push_str("\n\n");
                }
                if !output.is_empty() {
                    content.push_str(&output);
                }
                if content.is_empty() {
                    content.push_str("Configuration build failed without diagnostic output.");
                }
                let overlay = Overlay::new("Configuration Build Output", content);
                if self.overlay.is_some() || !self.pending_pagers.is_empty() {
                    self.pending_pagers.push_back(overlay);
                } else {
                    self.overlay = Some(overlay);
                }
                if startup {
                    self.host.start_startup();
                }
                self.pending_config = None;
                self.pending_unified = false;
            }
        }
    }

    fn commit_config_candidate(&mut self) {
        if let Err(err) = lugide_config::commit_config_candidate() {
            self.editor.notify(
                lugide_core::MessageLevel::Error,
                format!("Configuration applied, but snapshot commit failed: {err}"),
            );
        }
    }

    fn start_extension_rebuild(&mut self, candidate: Option<Config>) {
        if self.host.is_building() {
            self.editor.notify(
                lugide_core::MessageLevel::Error,
                "LugideRebuild: an extension build is already in progress; previous configuration and extensions preserved"
                    .to_string(),
            );
            lugide_config::discard_config_candidate();
            self.pending_config = None;
            self.pending_unified = false;
            return;
        }
        let workspace = candidate
            .as_ref()
            .map(|config| config.extensions_dir())
            .unwrap_or_else(|| self.active_config.extensions_dir());
        if workspace.join("Cargo.toml").is_file() {
            match self.host.begin_rebuild_with_workspace(workspace) {
                Ok(()) => {
                    self.pending_config = candidate;
                }
                Err(err) => {
                    lugide_config::discard_config_candidate();
                    self.editor.notify(
                        lugide_core::MessageLevel::Error,
                        format!("LugideRebuild: {err}; previous environment preserved"),
                    );
                    self.pending_config = None;
                    self.pending_unified = false;
                }
            }
            return;
        }
        let active_extensions = self.host.active_extensions();
        if !active_extensions.is_empty() {
            lugide_config::discard_config_candidate();
            self.editor.notify(
                lugide_core::MessageLevel::Error,
                format!(
                    "LugideRebuild: extension workspace not found at {}; previous configuration and extensions preserved",
                    workspace.display()
                ),
            );
        } else if let Some(config) = candidate {
            self.apply_config_runtime(&config);
            self.active_config = config;
            self.commit_config_candidate();
            self.editor.notify(
                lugide_core::MessageLevel::Info,
                "LugideRebuild: configuration applied (no extension workspace)".to_string(),
            );
        } else {
            lugide_config::discard_config_candidate();
            self.editor.notify(
                lugide_core::MessageLevel::Error,
                format!(
                    "LugideRebuild: no extension workspace at {}",
                    workspace.display()
                ),
            );
        }
        self.pending_config = None;
        self.pending_unified = false;
    }

    fn apply_config_runtime(&mut self, config: &Config) {
        self.editor.apply_config_options(
            config.options.clone(),
            config.buffer_options.clone(),
            config.window_options.clone(),
        );
        self.editor.set_statusline_config(config.statusline.clone());
        self.editor.set_ui_config(config.ui.clone());
        // Preserve only session `:map` entries (real runtime provenance)
        // across a configuration rebuild unless the new config explicitly
        // defines the same left-hand side. Extension mappings are re-applied
        // from the active registrations below; config/builtin layers are
        // rebuilt from the new configuration snapshot.
        let runtime_mappings: Vec<_> = self
            .mappings
            .mappings()
            .iter()
            .filter(|mapping| {
                matches!(
                    self.mappings.mapping_origin(mapping.mode, &mapping.lhs),
                    Some(MappingOrigin::Runtime)
                )
            })
            .cloned()
            .collect();
        let (mut mappings, errors) = create_mapping_engine(config);
        for mapping in runtime_mappings {
            let overridden = mappings.mappings().iter().any(|existing| {
                !existing.native
                    && existing.mode == mapping.mode
                    && existing.lhs == mapping.lhs
                    && existing.context == mapping.context
            });
            if !overridden {
                let _ = mappings.set_mapping_with_origin_context(
                    mapping.mode,
                    mapping.lhs,
                    mapping.rhs,
                    mapping.recursive,
                    mapping.description,
                    MappingOrigin::Runtime,
                    false,
                    mapping.group,
                    mapping.context,
                );
            }
        }
        self.mappings = mappings;
        self.keyhint_root_view = false;
        for err in errors {
            self.editor.notify(lugide_core::MessageLevel::Error, err);
        }
        let regs = self.extension_registrations.clone();
        self.apply_registrations(regs);
    }

    fn begin_unified_rebuild(&mut self) {
        if self.config_build_rx.is_some() || self.pending_unified || self.host.is_building() {
            self.editor.notify(
                lugide_core::MessageLevel::Info,
                "LugideRebuild: a rebuild is already in progress".to_string(),
            );
            return;
        }
        if lugide_config::legacy_config_path().is_file() && !lugide_config::config_project_exists()
        {
            self.editor.notify(
                lugide_core::MessageLevel::Warning,
                "Legacy config.toml is no longer read; run :LugideMigrateConfig".to_string(),
            );
        }
        self.pending_unified = true;
        if lugide_config::config_project_exists() {
            self.spawn_config_build(false);
        } else {
            self.start_extension_rebuild(None);
        }
    }

    fn handle_config_command(&mut self, migrate: bool) {
        let result = if migrate {
            lugide_config::migrate_legacy_toml()
        } else {
            lugide_config::init_config_project()
        };
        match result {
            Ok(migration) => {
                let action = if migrate {
                    "Migrated legacy configuration"
                } else {
                    "Created Rust configuration project"
                };
                self.editor.notify(
                    lugide_core::MessageLevel::Info,
                    format!(
                        "{} at {}. Run :LugideRebuild to compile and apply it",
                        action,
                        migration.project_dir.display()
                    ),
                );
                for warning in migration.warnings {
                    self.editor
                        .notify(lugide_core::MessageLevel::Warning, warning);
                }
            }
            Err(err) => {
                self.editor.notify(
                    lugide_core::MessageLevel::Error,
                    format!("Configuration project: {err}"),
                );
            }
        }
    }

    fn handle_finder_paste(&mut self, text: &str) -> bool {
        let sanitized: String = text
            .chars()
            .map(|ch| {
                if ch == '\n' || ch == '\r' || ch == '\t' {
                    ' '
                } else {
                    ch
                }
            })
            .collect();
        let Some(ui) = self.finder.as_mut() else {
            return false;
        };
        let mut chars: Vec<char> = ui.query.chars().collect();
        let cursor = ui.cursor.min(chars.len());
        let inserted: Vec<char> = sanitized.chars().collect();
        let inserted_len = inserted.len();
        let mut tail = chars.split_off(cursor);
        chars.extend(inserted);
        chars.append(&mut tail);
        let query: String = chars.into_iter().collect();
        ui.set_query(query, cursor + inserted_len);
        let editor = &self.editor;
        ui.ensure_preview(editor);
        true
    }

    fn handle_finder_key(&mut self, key: KeyEvent) -> bool {
        if self.finder.is_none() {
            return false;
        }
        let ctrl = key.modifiers.ctrl && !key.modifiers.alt;
        if (ctrl && matches!(key.code, KeyCode::Char('c' | '[')))
            || matches!(key.code, KeyCode::Esc)
        {
            self.finder = None;
            self.keyhint_root_view = false;
            return true;
        }
        let mut close_item: Option<FinderItem> = None;
        {
            let Some(ui) = self.finder.as_mut() else {
                return false;
            };
            if ctrl {
                match key.code {
                    KeyCode::Char('p') | KeyCode::Char('k') => ui.move_selection(-1),
                    KeyCode::Char('n') | KeyCode::Char('j') => ui.move_selection(1),
                    KeyCode::Char('u') => ui.set_query(String::new(), 0),
                    KeyCode::Char('a') => ui.cursor = 0,
                    KeyCode::Char('e') => ui.cursor = ui.query.chars().count(),
                    KeyCode::Char('w') => {
                        let mut chars: Vec<char> = ui.query.chars().collect();
                        let mut cursor = ui.cursor.min(chars.len());
                        while cursor > 0 && chars[cursor - 1].is_whitespace() {
                            cursor -= 1;
                            chars.remove(cursor);
                        }
                        while cursor > 0 && !chars[cursor - 1].is_whitespace() {
                            cursor -= 1;
                            chars.remove(cursor);
                        }
                        let query: String = chars.into_iter().collect();
                        ui.set_query(query, cursor);
                    }
                    _ => {}
                }
            } else {
                match key.code {
                    KeyCode::Enter => {
                        if ui.session.results_are_current(&ui.query) {
                            close_item = ui.selected_item();
                        }
                    }
                    KeyCode::Up => ui.move_selection(-1),
                    KeyCode::Down | KeyCode::Tab => ui.move_selection(1),
                    KeyCode::BackTab => ui.move_selection(-1),
                    KeyCode::PageUp => {
                        ui.preview_scroll_by(-10);
                    }
                    KeyCode::PageDown => {
                        ui.preview_scroll_by(10);
                    }
                    KeyCode::Left => {
                        ui.cursor = ui.cursor.saturating_sub(1);
                    }
                    KeyCode::Right => {
                        let len = ui.query.chars().count();
                        ui.cursor = (ui.cursor + 1).min(len);
                    }
                    KeyCode::Home => ui.cursor = 0,
                    KeyCode::End => ui.cursor = ui.query.chars().count(),
                    KeyCode::Backspace => {
                        let mut chars: Vec<char> = ui.query.chars().collect();
                        let cursor = ui.cursor.min(chars.len());
                        if cursor > 0 {
                            chars.remove(cursor - 1);
                            let query: String = chars.into_iter().collect();
                            ui.set_query(query, cursor - 1);
                        }
                    }
                    KeyCode::Delete => {
                        let mut chars: Vec<char> = ui.query.chars().collect();
                        let cursor = ui.cursor.min(chars.len());
                        if cursor < chars.len() {
                            chars.remove(cursor);
                            let query: String = chars.into_iter().collect();
                            ui.set_query(query, cursor);
                        }
                    }
                    KeyCode::Char(ch) if !key.modifiers.alt => {
                        let mut chars: Vec<char> = ui.query.chars().collect();
                        let cursor = ui.cursor.min(chars.len());
                        chars.insert(cursor, ch);
                        let query: String = chars.into_iter().collect();
                        ui.set_query(query, cursor + 1);
                    }
                    _ => {}
                }
            }
        }
        if let Some(item) = close_item {
            self.finder = None;
            self.keyhint_root_view = false;
            self.open_finder_item(item);
            return true;
        }
        let editor = &self.editor;
        if let Some(ui) = self.finder.as_mut() {
            ui.ensure_preview(editor);
        }
        true
    }

    fn open_finder_item(&mut self, item: FinderItem) {
        match item.kind {
            FinderKindLib::Commands => {
                let name = item
                    .id
                    .strip_prefix("command:")
                    .unwrap_or(item.title.as_str())
                    .to_string();
                self.feed_core_key(KeyEvent::char(':'));
                for ch in name.chars() {
                    self.feed_core_key(KeyEvent::char(ch));
                }
            }
            FinderKindLib::Buffers => {
                let Some(id) = item
                    .id
                    .strip_prefix("buffer:")
                    .and_then(|raw| raw.parse::<usize>().ok())
                else {
                    self.editor
                        .notify(lugide_core::MessageLevel::Error, "Buffer no longer exists");
                    return;
                };
                let result = match item.location {
                    Some(location) => {
                        self.editor
                            .focus_buffer_at(id, location.line, location.column)
                    }
                    None => {
                        if self.editor.focus_buffer(id) {
                            Ok(())
                        } else {
                            Err("Buffer no longer exists".to_string())
                        }
                    }
                };
                if let Err(err) = result {
                    self.editor.notify(lugide_core::MessageLevel::Error, err);
                }
            }
            _ => {
                let Some(path) = item.path else {
                    return;
                };
                let result = match item.location {
                    Some(location) => {
                        self.editor
                            .open_path_at(&path, location.line, location.column)
                    }
                    None => self.editor.open_path(&path),
                };
                if let Err(err) = result {
                    self.editor.notify(lugide_core::MessageLevel::Error, err);
                }
            }
        }
        self.drain_editor_events();
    }

    fn mapping_mode(&self) -> MapMode {
        mapping_mode_for(self.editor.mode())
    }

    fn compute_key_hints(&self, finder_open: bool) -> Option<lugide_core::keyhints::KeyHintState> {
        compute_key_hints_for_with_root_context(
            &self.editor,
            &self.mappings,
            finder_open || self.overlay.is_some(),
            self.keyhint_root_view,
            &self.current_mapping_context(),
        )
    }

    fn handle_key(&mut self, key: KeyEvent) -> bool {
        self.sync_keyhint_context();
        let handled = self.handle_key_impl(key);
        self.sync_keyhint_context();
        handled
    }

    /// Keep pending mapping state, root view, and the editor's actual mode in
    /// sync. A mode change invalidates any stale prefix instead of letting it
    /// render or forward a later Backspace to the wrong surface.
    fn current_mapping_context(&self) -> MappingContext {
        let mut context = lugide_core::keyhints::mapping_context_for_editor(&self.editor);
        if self.finder.is_some() {
            context.surface = Some(MappingSurface::Finder);
        } else if self.overlay.is_some() {
            context.surface = Some(MappingSurface::Overlay);
        } else if self.editor.confirm_prompt().is_some() {
            context.surface = Some(MappingSurface::Prompt);
        }
        context
    }

    fn sync_keyhint_context(&mut self) {
        let current = self.mapping_mode();
        let context = self.current_mapping_context();
        if context != self.last_mapping_context {
            if !self.mappings.pending_keys().is_empty() {
                self.mappings.clear_pending();
            }
            self.keyhint_root_view = false;
            self.last_mapping_context = context;
        }
        if self
            .mappings
            .pending_mode()
            .is_some_and(|pending_mode| pending_mode != current)
        {
            self.mappings.clear_pending();
            self.keyhint_root_view = false;
        }
        if self.keyhint_root_view
            && (!self.mappings.pending_keys().is_empty()
                || self.editor.has_active_native_sequence())
        {
            self.keyhint_root_view = false;
        }
    }

    fn handle_key_impl(&mut self, key: KeyEvent) -> bool {
        if self.finder.is_some() {
            self.keyhint_root_view = false;
            return self.handle_finder_key(key);
        }
        if self.overlay.is_some() {
            self.keyhint_root_view = false;
            self.handle_overlay_key(key);
            return true;
        }
        if self.editor.confirm_prompt().is_some() {
            self.keyhint_root_view = false;
            let actions = self.editor.handle_key(key);
            self.handle_actions(actions);
            self.drain_editor_events();
            return true;
        }
        if let Some(actions) = global_terminal_action(&mut self.editor, &self.mappings, key) {
            self.keyhint_root_view = false;
            self.mappings.clear_pending();
            self.handle_actions(actions);
            self.drain_editor_events();
            return true;
        }
        let mode = self.mapping_mode();
        let plain =
            |k: &KeyEvent, code: KeyCode| k.code == code && !k.modifiers.ctrl && !k.modifiers.alt;
        if self.keyhint_root_view {
            // The root overview is display-only: Esc dismisses it as the
            // topmost cancelable surface without leaking to the editor; any
            // other key dismisses it and is handled normally in the current mode.
            self.keyhint_root_view = false;
            if key.code == KeyCode::Esc && !key.modifiers.ctrl && !key.modifiers.alt {
                return true;
            }
        }
        if key.code == KeyCode::Esc
            && !key.modifiers.ctrl
            && !key.modifiers.alt
            && self.editor.ui_config().notifications.dismiss_on_escape
            && self.mappings.pending_keys().is_empty()
            && self.editor.has_notifications()
            && self.editor.normal_input_clean()
        {
            self.editor.dismiss_notifications();
            return true;
        }
        // Backspace rewinds a native editor prefix before it can reach the
        // editor or a PTY (which would otherwise insert/delete text).
        if plain(&key, KeyCode::Backspace)
            && self.mappings.pending_keys().is_empty()
            && self.editor.has_active_native_sequence()
            && self.editor.rewind_native_prefix()
        {
            self.keyhint_root_view = !self.editor.has_active_native_sequence();
            return true;
        }
        let now = Instant::now();
        let mapping_context = self.current_mapping_context();
        match self
            .mappings
            .resolve_with_context(mode, key, now, &mapping_context)
        {
            Resolution::Unmatched => {
                self.keyhint_root_view = false;
                self.feed_core_key(key);
            }
            Resolution::Pending => {
                self.keyhint_root_view = false;
                if self.editor.has_native_prefix() {
                    self.editor.clear_native_prefix();
                }
            }
            Resolution::Cancelled => {
                self.keyhint_root_view = false;
            }
            Resolution::Rewound => {
                self.keyhint_root_view = self.mappings.pending_keys().is_empty()
                    && !self.editor.has_active_native_sequence();
            }
            Resolution::Emit(keys) => {
                self.keyhint_root_view = false;
                if self.editor.has_native_prefix() {
                    self.editor.clear_native_prefix();
                }
                if mode == MapMode::Terminal {
                    if let Some(command) = terminal_mapped_ex_text(&keys) {
                        let actions = self.editor.execute_ex_text(&command);
                        self.handle_actions(actions);
                        self.drain_editor_events();
                        return true;
                    }
                }
                for k in keys {
                    if self.quit || self.editor.should_quit() {
                        break;
                    }
                    self.feed_core_key(k);
                }
            }
        }
        true
    }

    fn feed_core_key(&mut self, key: KeyEvent) {
        let actions = self.editor.handle_key(key);
        self.handle_actions(actions);
        self.drain_editor_events();
    }

    fn handle_overlay_key(&mut self, key: KeyEvent) {
        let (wrapped_width, view_rows) = overlay_content_size(
            self.last_screen_size.0,
            self.last_screen_size.1,
            self.editor.ui_config(),
        );
        let wrapped_count = self
            .overlay
            .as_ref()
            .map(|ov| ov.wrapped_lines(wrapped_width).len())
            .unwrap_or(0);
        let max_scroll = wrapped_count.saturating_sub(view_rows);
        let Some(overlay) = self.overlay.as_mut() else {
            return;
        };
        let close = match key.code {
            KeyCode::Esc | KeyCode::Enter => true,
            KeyCode::Char('q') if !key.modifiers.ctrl && !key.modifiers.alt => true,
            KeyCode::Char('c') if key.modifiers.ctrl => true,
            _ => false,
        };
        if close {
            self.overlay = None;
            if self.overlay.is_none() {
                self.overlay = self.pending_pagers.pop_front();
            }
            return;
        }
        let page = view_rows;
        if key.modifiers.ctrl && !key.modifiers.alt {
            if let KeyCode::Char(c) = key.code {
                match c.to_ascii_lowercase() {
                    'd' => overlay.scroll = (overlay.scroll + page).min(max_scroll),
                    'u' => overlay.scroll = overlay.scroll.saturating_sub(page),
                    _ => {}
                }
            }
            return;
        }
        if key.modifiers.alt {
            return;
        }
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => {
                overlay.scroll = (overlay.scroll + 1).min(max_scroll);
            }
            KeyCode::Char('k') | KeyCode::Up => {
                overlay.scroll = overlay.scroll.saturating_sub(1);
            }
            KeyCode::PageDown | KeyCode::Char(' ') => {
                overlay.scroll = (overlay.scroll + page).min(max_scroll);
            }
            KeyCode::PageUp => {
                overlay.scroll = overlay.scroll.saturating_sub(page);
            }
            KeyCode::Char('g') | KeyCode::Home => overlay.scroll = 0,
            KeyCode::Char('G') | KeyCode::End => overlay.scroll = max_scroll,
            _ => {}
        }
    }

    fn handle_actions(&mut self, actions: Vec<EditorAction>) {
        for action in actions {
            match action {
                EditorAction::Quit => {
                    self.quit = true;
                }
                EditorAction::OpenTerminal { id, command, cwd } => {
                    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string());
                    let (program, args) = match command {
                        Some(cmd) => (shell, vec!["-c".to_string(), cmd]),
                        None => (shell, Vec::new()),
                    };
                    let geometry = self.terminal_geometry_for(id);
                    let opts = TerminalSpawnOptions {
                        program,
                        args,
                        cwd,
                        geometry,
                        env: Vec::new(),
                    };
                    if let Err(err) = self.terminals.spawn(id, opts) {
                        self.editor.notify(
                            lugide_core::MessageLevel::Error,
                            format!("E475: Failed to open terminal: {err}"),
                        );
                        let _ = self.editor.on_terminal_launch_failure(id);
                        self.terminals.close(id);
                        self.terminal_sizes.remove(&id);
                    } else {
                        self.terminal_sizes.insert(id, geometry);
                    }
                }
                EditorAction::OpenFloatingTerminal {
                    id,
                    command,
                    cwd,
                    restart,
                } => {
                    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string());
                    let (program, args) = match command {
                        Some(cmd) => (shell, vec!["-c".to_string(), cmd]),
                        None => (shell, Vec::new()),
                    };
                    let geometry = self.terminal_geometry_for(id);
                    if restart {
                        self.terminals.close(id);
                        self.terminal_sizes.remove(&id);
                    }
                    if !self.terminals.exists(id) {
                        let opts = TerminalSpawnOptions {
                            program,
                            args,
                            cwd,
                            geometry,
                            env: Vec::new(),
                        };
                        if let Err(err) = self.terminals.spawn(id, opts) {
                            self.editor.notify(
                                lugide_core::MessageLevel::Error,
                                format!("E475: Failed to open floating terminal: {err}"),
                            );
                            let _ = self.editor.on_terminal_launch_failure(id);
                            self.terminals.close(id);
                            self.terminal_sizes.remove(&id);
                        } else {
                            self.terminal_sizes.insert(id, geometry);
                        }
                    } else {
                        if let Err(err) = self.terminals.resize(id, geometry) {
                            self.editor.notify(
                                lugide_core::MessageLevel::Error,
                                format!("Terminal: {err}"),
                            );
                        }
                        self.terminal_sizes.insert(id, geometry);
                    }
                }
                EditorAction::CloseTerminal(id) => {
                    self.terminals.close(id);
                    self.terminal_sizes.remove(&id);
                }
                EditorAction::TerminalInput { id, keys } => {
                    if let Err(err) = self.terminals.write_keys(id, &keys) {
                        self.editor
                            .notify(lugide_core::MessageLevel::Error, format!("Terminal: {err}"));
                    }
                }
                EditorAction::TerminalPaste { id, text } => {
                    let normalized = text.replace("\r\n", "\r").replace('\n', "\r");
                    let bracketed = self
                        .terminals
                        .snapshot(id)
                        .map(|s| s.bracketed_paste)
                        .unwrap_or(false);
                    let payload = if bracketed {
                        format!("\x1b[200~{normalized}\x1b[201~")
                    } else {
                        normalized
                    };
                    if let Err(err) = self.terminals.write_bytes(id, payload.as_bytes()) {
                        self.editor
                            .notify(lugide_core::MessageLevel::Error, format!("Terminal: {err}"));
                    }
                }
                EditorAction::TerminalScroll {
                    id,
                    delta,
                    to_bottom,
                } => {
                    if to_bottom {
                        self.terminals.scroll_to_bottom(id);
                    } else {
                        self.terminals.scroll(id, delta);
                    }
                }
                EditorAction::ShellCommand { command, cwd } => {
                    let label = command.clone();
                    let shown = command.clone();
                    let (tx, rx) = mpsc::channel();
                    let _ = std::thread::Builder::new()
                        .name("lugide-shell".to_string())
                        .spawn(move || {
                            let shell =
                                std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string());
                            let output = std::process::Command::new(&shell)
                                .arg("-c")
                                .arg(&command)
                                .current_dir(&cwd)
                                .output();
                            let text = match output {
                                Ok(out) => {
                                    let code = out
                                        .status
                                        .code()
                                        .map(|c| c.to_string())
                                        .unwrap_or_else(|| "signal".to_string());
                                    let stdout = String::from_utf8_lossy(&out.stdout);
                                    let stderr = String::from_utf8_lossy(&out.stderr);
                                    format!(":!{label}\n{stdout}{stderr}\n[Process exited {code}]")
                                }
                                Err(err) => format!(":!{label}\nFailed to run command: {err}"),
                            };
                            let _ = tx.send(text);
                        });
                    self.shell_jobs.push(ShellJob { rx });
                    self.editor.notify(
                        lugide_core::MessageLevel::Info,
                        format!("Running: :!{shown}"),
                    );
                }
                EditorAction::InteractiveShell { cwd } => {
                    self.pending_interactive_shell = Some(cwd);
                }
                EditorAction::RebuildExtensions => {
                    self.begin_unified_rebuild();
                }
                EditorAction::ConfigInit => {
                    self.handle_config_command(false);
                }
                EditorAction::MigrateLegacyConfig => {
                    self.handle_config_command(true);
                }
                EditorAction::RunExtensionCommand {
                    command,
                    args,
                    extension: _,
                } => {
                    if !self.host.invoke_command(&command, &args) {
                        self.editor.notify(
                            lugide_core::MessageLevel::Error,
                            format!("E492: Not an editor command: {command}"),
                        );
                    }
                }
                EditorAction::OpenPager { title, content } => {
                    let overlay = Overlay::new(title, content);
                    if self.overlay.is_some() {
                        self.pending_pagers.push_back(overlay);
                    } else {
                        self.overlay = Some(overlay);
                    }
                }
                EditorAction::SetMapping {
                    mode,
                    lhs,
                    rhs,
                    recursive,
                } => {
                    let Some(map_mode) = parse_map_mode(&mode) else {
                        continue;
                    };
                    let lhs_keys = match self.mappings.parse_keys(&lhs) {
                        Ok(k) if !k.is_empty() => k,
                        Ok(_) => {
                            self.editor.notify(
                                lugide_core::MessageLevel::Error,
                                "E471: Argument required",
                            );
                            continue;
                        }
                        Err(err) => {
                            self.editor
                                .notify(lugide_core::MessageLevel::Error, err.to_string());
                            continue;
                        }
                    };
                    let rhs_keys = match self.mappings.parse_keys(&rhs) {
                        Ok(k) => k,
                        Err(err) => {
                            self.editor
                                .notify(lugide_core::MessageLevel::Error, err.to_string());
                            continue;
                        }
                    };
                    if let Err(err) =
                        self.mappings
                            .set_mapping(map_mode, lhs_keys.clone(), rhs_keys, recursive)
                    {
                        self.editor
                            .notify(lugide_core::MessageLevel::Error, err.to_string());
                    } else {
                        let lhs_display = format_keys(&lhs_keys);
                        let conflicts =
                            lugide_core::keyhints::find_mapping_conflicts(self.mappings.mappings());
                        if let Some(conflict) = conflicts.into_iter().find(|conflict| {
                            conflict.first == lhs_display || conflict.second == lhs_display
                        }) {
                            self.editor.notify(
                                lugide_core::MessageLevel::Warning,
                                format!(
                                    "Mapping conflict: {} and {} ({})",
                                    conflict.first, conflict.second, conflict.reason
                                ),
                            );
                        }
                    }
                }
                EditorAction::RemoveMapping { mode, lhs } => {
                    let Some(map_mode) = parse_map_mode(&mode) else {
                        continue;
                    };
                    match self.mappings.parse_keys(&lhs) {
                        Ok(keys) => {
                            self.mappings.remove_mapping(map_mode, &keys);
                        }
                        Err(err) => {
                            self.editor
                                .notify(lugide_core::MessageLevel::Error, err.to_string());
                        }
                    }
                }
                EditorAction::ClearMappings { mode } => match mode {
                    Some(m) => {
                        if let Some(map_mode) = parse_map_mode(&m) {
                            self.mappings.clear_mappings(Some(map_mode));
                        }
                    }
                    None => self.mappings.clear_mappings(None),
                },
                EditorAction::OpenFinder { kind } => {
                    self.keyhint_root_view = false;
                    self.finder = Some(FinderUi::new(kind, &self.editor));
                }
                EditorAction::ClipboardCopy {
                    register: _,
                    text,
                    linewise: _,
                } => {
                    if let Err(err) = self.clipboard.copy_async(text) {
                        self.editor.notify(
                            lugide_core::MessageLevel::Error,
                            format!("Clipboard: {err}"),
                        );
                    }
                }
                EditorAction::ClipboardPaste {
                    register,
                    before,
                    count,
                    visual,
                } => match self.clipboard.paste_async() {
                    Ok(id) => {
                        self.pending_clipboard_pastes.insert(
                            id,
                            PendingClipboardPaste {
                                register,
                                before,
                                count,
                                visual,
                            },
                        );
                    }
                    Err(err) => self.editor.notify(
                        lugide_core::MessageLevel::Error,
                        format!("Clipboard: {err}"),
                    ),
                },
                EditorAction::ListMappings => {
                    let mut lines = Vec::new();
                    for m in self.mappings.mappings() {
                        let rhs = m.description.clone().unwrap_or_else(|| format_keys(&m.rhs));
                        lines.push(format!(
                            "{}  {}   {}",
                            map_mode_char(m.mode),
                            format_keys(&m.lhs),
                            rhs
                        ));
                    }
                    if lines.is_empty() {
                        lines.push("No mappings defined.".to_string());
                    }
                    let overlay = Overlay::new("Mappings", lines.join("\n"));
                    if self.overlay.is_some() {
                        self.pending_pagers.push_back(overlay);
                    } else {
                        self.overlay = Some(overlay);
                    }
                }
            }
        }
    }

    fn poll_background(&mut self) -> bool {
        let mut dirty = false;

        if let Some(finder) = self.finder.as_mut() {
            if finder.poll(&self.editor) {
                dirty = true;
            }
        }

        let clipboard_events = self.clipboard.poll();
        if !clipboard_events.is_empty() {
            dirty = true;
        }
        for event in clipboard_events {
            match event {
                ClipboardEvent::Osc52 { sequence, .. } => {
                    let mut stdout = std::io::stdout();
                    let _ = stdout.write_all(sequence.as_bytes());
                    let _ = stdout.flush();
                }
                ClipboardEvent::CopyFinished {
                    result: Err(err), ..
                } => {
                    self.editor.notify(
                        lugide_core::MessageLevel::Error,
                        format!("Clipboard: {err}"),
                    );
                }
                ClipboardEvent::CopyFinished { result: Ok(()), .. } => {}
                ClipboardEvent::PasteFinished { id, result, .. } => {
                    let Some(pending) = self.pending_clipboard_pastes.remove(&id) else {
                        continue;
                    };
                    match result {
                        Ok(text) => self.editor.apply_clipboard_paste(
                            pending.register,
                            pending.before,
                            pending.count,
                            pending.visual,
                            text,
                        ),
                        Err(err) => self.editor.notify(
                            lugide_core::MessageLevel::Error,
                            format!("Clipboard: {err}"),
                        ),
                    }
                }
            }
        }

        if self.poll_config_build() {
            dirty = true;
        }

        // Terminal output and process exits.
        let events = self.terminals.poll();
        if !events.is_empty() {
            dirty = true;
        }
        for event in events {
            match event {
                lugide_terminal::TerminalEvent::Exited(id, status) => {
                    let cleanup = self.editor.on_terminal_exit(id, status);
                    self.handle_actions(cleanup);
                }
                lugide_terminal::TerminalEvent::Output(_) => {}
                lugide_terminal::TerminalEvent::Title(id, title) => {
                    self.editor.log_diagnostic(
                        lugide_core::MessageLevel::Info,
                        format!("Terminal {id}: {title}"),
                    );
                }
            }
        }

        // Shell jobs.
        let mut finished = Vec::new();
        let mut remaining = Vec::new();
        for job in self.shell_jobs.drain(..) {
            match job.rx.try_recv() {
                Ok(text) => finished.push(text),
                Err(mpsc::TryRecvError::Empty) => remaining.push(job),
                Err(mpsc::TryRecvError::Disconnected) => {
                    finished.push("Shell command terminated without output".to_string());
                }
            }
        }
        self.shell_jobs = remaining;
        for text in finished {
            let overlay = Overlay::new("Shell Output", text);
            if self.overlay.is_some() || !self.pending_pagers.is_empty() {
                self.pending_pagers.push_back(overlay);
            } else {
                self.overlay = Some(overlay);
            }
            dirty = true;
        }

        // Keep extensions informed of the latest editor state.
        self.host.set_editor_state(self.sdk_state());

        // Extension host events.
        let host_events = self.host.poll();
        if !host_events.is_empty() {
            dirty = true;
        }
        for event in host_events {
            self.handle_host_event(event);
        }
        if self.drain_editor_events() {
            dirty = true;
        }
        if self.overlay.is_none() && !self.pending_pagers.is_empty() {
            self.overlay = self.pending_pagers.pop_front();
            dirty = true;
        }
        dirty
    }

    fn handle_host_event(&mut self, event: HostEvent) {
        match event {
            HostEvent::Registrations(regs) => {
                let names: Vec<String> = regs.iter().map(|r| r.extension.clone()).collect();
                self.apply_registrations(regs);
                if !names.is_empty() {
                    self.editor.notify(
                        lugide_core::MessageLevel::Info,
                        format!("Extensions loaded: {}", names.join(", ")),
                    );
                }
            }
            HostEvent::Notification {
                extension,
                level,
                message,
            } => {
                let level = match level {
                    LogLevel::Info => lugide_core::MessageLevel::Info,
                    LogLevel::Warning => lugide_core::MessageLevel::Warning,
                    LogLevel::Error => lugide_core::MessageLevel::Error,
                };
                self.editor.notify(level, format!("{extension}: {message}"));
            }
            HostEvent::Request {
                extension,
                request_id,
                request,
            } => self.handle_host_request(extension, request_id, request),
            HostEvent::CommandFinished {
                extension,
                command,
                result,
            } => {
                if let Err(err) = result {
                    self.editor.notify(
                        lugide_core::MessageLevel::Error,
                        format!("{extension}: {command}: {err}"),
                    );
                }
            }
            HostEvent::ExtensionCrashed { extension, message } => {
                self.editor.notify(
                    lugide_core::MessageLevel::Error,
                    format!("Extension '{extension}' failed: {message}"),
                );
            }
            HostEvent::BuildStarted => {
                self.editor
                    .notify(lugide_core::MessageLevel::Info, "Building extensions...");
            }
            HostEvent::BuildFinished(outcome) => {
                let unified = self.pending_unified || self.pending_config.is_some();
                if outcome.success {
                    let applied_config = self.pending_config.take();
                    if let Some(config) = applied_config {
                        self.apply_config_runtime(&config);
                        self.active_config = config;
                        self.commit_config_candidate();
                        self.editor.notify(
                            lugide_core::MessageLevel::Info,
                            "LugideRebuild: configuration and extensions applied".to_string(),
                        );
                    } else {
                        let names = self.host.active_extensions();
                        if unified {
                            if names.is_empty() {
                                self.editor.notify(
                                    lugide_core::MessageLevel::Info,
                                    "LugideRebuild: extensions built successfully".to_string(),
                                );
                            } else {
                                self.editor.notify(
                                    lugide_core::MessageLevel::Info,
                                    format!(
                                        "LugideRebuild: extensions loaded: {}",
                                        names.join(", ")
                                    ),
                                );
                            }
                        } else if names.is_empty() {
                            self.editor.notify(
                                lugide_core::MessageLevel::Info,
                                "Extensions built successfully",
                            );
                        } else {
                            self.editor.notify(
                                lugide_core::MessageLevel::Info,
                                format!("Extensions loaded: {}", names.join(", ")),
                            );
                        }
                    }
                } else {
                    if unified {
                        lugide_config::discard_config_candidate();
                    }
                    self.pending_config = None;
                    let summary = if outcome.errors.is_empty() {
                        "extension build failed".to_string()
                    } else {
                        format!(
                            "extension build failed: {}",
                            outcome
                                .errors
                                .iter()
                                .take(1)
                                .cloned()
                                .collect::<Vec<_>>()
                                .join("; ")
                        )
                    };
                    let message = if unified {
                        format!(
                            "LugideRebuild: {summary}; previous configuration and extensions preserved"
                        )
                    } else {
                        summary
                    };
                    self.editor
                        .notify(lugide_core::MessageLevel::Error, message);
                    let mut content = String::new();
                    if !outcome.errors.is_empty() {
                        content.push_str("Errors:\n");
                        content.push_str(&outcome.errors.join("\n"));
                        content.push_str("\n\n");
                    }
                    if !outcome.output.is_empty() {
                        content.push_str("Build output:\n");
                        content.push_str(&outcome.output);
                    }
                    if content.is_empty() {
                        content.push_str("Extension build failed without diagnostic output.");
                    }
                    let overlay = Overlay::new("Extension Build Output", content);
                    if self.overlay.is_some() || !self.pending_pagers.is_empty() {
                        self.pending_pagers.push_back(overlay);
                    } else {
                        self.overlay = Some(overlay);
                    }
                }
                self.pending_unified = false;
            }
            HostEvent::Log { message } => {
                if !message.is_empty() {
                    self.editor
                        .log_diagnostic(lugide_core::MessageLevel::Warning, message);
                }
            }
        }
    }

    fn handle_host_request(&mut self, extension: String, request_id: u64, request: HostRequest) {
        match request {
            HostRequest::GetActiveBufferText => {
                let result = self
                    .editor
                    .extension_get_text(None)
                    .map(serde_json::Value::String);
                self.host.respond(&extension, request_id, result);
            }
            HostRequest::ApplyEdits { edits } => {
                let converted: Vec<lugide_core::ExtensionTextEdit> = edits
                    .into_iter()
                    .map(|e| lugide_core::ExtensionTextEdit {
                        start_line: e.start_line,
                        start_col: e.start_col,
                        end_line: e.end_line,
                        end_col: e.end_col,
                        text: e.text,
                    })
                    .collect();
                let result = self
                    .editor
                    .extension_apply_edits(&converted)
                    .map(|_| serde_json::Value::Null);
                self.host.respond(&extension, request_id, result);
                self.drain_editor_events();
            }
            HostRequest::RequestAction { action } => {
                let core_action = match action {
                    EditorActionRequest::OpenFile { path } => {
                        ExtensionActionRequest::OpenFile(path)
                    }
                    EditorActionRequest::Save => ExtensionActionRequest::Save,
                    EditorActionRequest::Quit { bang } => ExtensionActionRequest::Quit { bang },
                    EditorActionRequest::SetOption { name, value } => {
                        ExtensionActionRequest::SetOption { name, value }
                    }
                    EditorActionRequest::SetCursor { line, col } => {
                        ExtensionActionRequest::SetCursor { line, col }
                    }
                    EditorActionRequest::ShowMessage { text } => {
                        ExtensionActionRequest::ShowMessage(text)
                    }
                };
                match self.editor.extension_request_action(core_action) {
                    Ok(actions) => {
                        self.host
                            .respond(&extension, request_id, Ok(serde_json::Value::Null));
                        self.handle_actions(actions);
                    }
                    Err(err) => {
                        self.host.respond(&extension, request_id, Err(err));
                    }
                }
                self.drain_editor_events();
            }
        }
    }

    fn apply_registrations(&mut self, regs: Vec<ExtensionRegistration>) {
        self.extension_registrations = regs.clone();
        // Registry provenance makes extension reloads exact: remove every
        // extension-owned mapping, leaving builtin/config/runtime untouched.
        self.mappings.remove_extension_mappings(None);
        let mut commands = Vec::new();
        for reg in regs {
            for c in &reg.commands {
                commands.push(ExtensionCommandInfo {
                    name: c.name.clone(),
                    extension: reg.extension.clone(),
                    description: c.description.clone(),
                });
            }
            for m in &reg.mappings {
                let Some(mode) = parse_map_mode(&m.mode) else {
                    self.editor.notify(
                        lugide_core::MessageLevel::Error,
                        format!(
                            "Extension '{}': invalid mapping mode '{}'",
                            reg.extension, m.mode
                        ),
                    );
                    continue;
                };
                let lhs = match self.mappings.parse_keys(&m.lhs) {
                    Ok(k) if !k.is_empty() => k,
                    Ok(_) => continue,
                    Err(err) => {
                        self.editor.notify(
                            lugide_core::MessageLevel::Error,
                            format!(
                                "Extension '{}': invalid mapping lhs '{}': {err}",
                                reg.extension, m.lhs
                            ),
                        );
                        continue;
                    }
                };
                let rhs = match self.mappings.parse_keys(&m.rhs) {
                    Ok(k) => k,
                    Err(err) => {
                        self.editor.notify(
                            lugide_core::MessageLevel::Error,
                            format!(
                                "Extension '{}': invalid mapping rhs '{}': {err}",
                                reg.extension, m.rhs
                            ),
                        );
                        continue;
                    }
                };
                // Builtin/config/runtime mappings are authoritative and must
                // not be overwritten by extensions; only other extension
                // layers can be replaced (and reloads clear them first).
                let blocked_by_owner = self.mappings.mappings().iter().any(|existing| {
                    !existing.native
                        && existing.mode == mode
                        && existing.lhs == lhs
                        && !matches!(existing.origin, MappingOrigin::Extension(_))
                });
                if blocked_by_owner {
                    continue;
                }
                if let Err(err) = self.mappings.set_extension_mapping(
                    reg.extension.clone(),
                    mode,
                    lhs.clone(),
                    rhs,
                    m.recursive,
                    Some(format!("Extension: {}", reg.extension)),
                ) {
                    self.editor.notify(
                        lugide_core::MessageLevel::Error,
                        format!("Extension '{}': {err}", reg.extension),
                    );
                }
            }
        }
        commands.sort_by(|a, b| a.name.cmp(&b.name));
        commands.dedup_by(|a, b| a.name == b.name);
        self.editor.set_extension_commands(commands);
    }

    fn sdk_state(&self) -> EditorState {
        let info = self.editor.extension_buffer_info();
        EditorState {
            active_buffer: info.map(|i| BufferInfo {
                id: i.id,
                path: i.path,
                modified: i.modified,
                line_count: i.line_count,
                cursor_line: i.cursor_line,
                cursor_col: i.cursor_col,
                mode: i.mode,
            }),
            mode: lugide_core::mode_slug(self.editor.mode()).to_string(),
            cwd: self.editor.cwd().display().to_string(),
        }
    }

    fn drain_editor_events(&mut self) -> bool {
        let events = self.editor.drain_events();
        if events.is_empty() {
            return false;
        }
        self.host.set_editor_state(self.sdk_state());
        let mut any = false;
        for event in events {
            let sdk = match event {
                EditorEvent::ModeChanged { from, to } => Event {
                    name: "mode_changed".to_string(),
                    data: serde_json::json!({
                        "from": lugide_core::mode_slug(from),
                        "to": lugide_core::mode_slug(to),
                    }),
                },
                EditorEvent::BufferChanged { buffer } => Event {
                    name: "buffer_changed".to_string(),
                    data: serde_json::json!({ "buffer": buffer }),
                },
                EditorEvent::BufferSaved { buffer, path } => Event {
                    name: "buffer_saved".to_string(),
                    data: serde_json::json!({
                        "buffer": buffer,
                        "path": path.map(|p| p.display().to_string()),
                    }),
                },
                EditorEvent::BufferOpened { buffer, path } => Event {
                    name: "buffer_opened".to_string(),
                    data: serde_json::json!({
                        "buffer": buffer,
                        "path": path.map(|p| p.display().to_string()),
                    }),
                },
                EditorEvent::BufferClosed { buffer } => Event {
                    name: "buffer_closed".to_string(),
                    data: serde_json::json!({ "buffer": buffer }),
                },
                EditorEvent::CursorMoved { buffer, line, col } => Event {
                    name: "cursor_moved".to_string(),
                    data: serde_json::json!({
                        "buffer": buffer,
                        "line": line + 1,
                        "column": col + 1,
                    }),
                },
            };
            self.host.dispatch_event(&sdk);
            any = true;
        }
        any
    }

    fn terminal_geometry_for(&self, id: TerminalId) -> TerminalGeometry {
        let (width, height) = self.last_screen_size;
        let cell_px = self.last_cell_px;
        let cell_w = cell_px
            .map(|(w, _)| u16::try_from(w).unwrap_or(u16::MAX))
            .unwrap_or(0);
        let cell_h = cell_px
            .map(|(_, h)| u16::try_from(h).unwrap_or(u16::MAX))
            .unwrap_or(0);
        let mut cols = 70u16;
        let mut rows = 18u16;
        if width > 0 && height > 0 {
            let area_h = height.saturating_sub(1).max(1);
            let floating = self
                .editor
                .floating_terminal()
                .is_some_and(|view| view.terminal_id == id);
            if floating {
                if let Some(layout) =
                    floating_terminal_layout(width, height, &self.editor.ui_config().terminal)
                {
                    cols = layout.content_cols;
                    rows = layout.content_rows;
                }
            } else {
                for rect in self.editor.layout(width, area_h) {
                    let Some(win) = self.editor.window(rect.window) else {
                        continue;
                    };
                    let bid = win.buffer_id();
                    if self.editor.buffer(bid).and_then(|b| b.terminal_id()) == Some(id) {
                        cols = rect.width.max(1);
                        rows = rect.height.max(1);
                        break;
                    }
                }
            }
        }
        let pixel_width = if cell_w > 0 {
            (u32::from(cols) * u32::from(cell_w)).min(u32::from(u16::MAX)) as u16
        } else {
            0
        };
        let pixel_height = if cell_h > 0 {
            (u32::from(rows) * u32::from(cell_h)).min(u32::from(u16::MAX)) as u16
        } else {
            0
        };
        TerminalGeometry {
            rows,
            cols,
            pixel_width,
            pixel_height,
            cell_pixel_width: cell_w,
            cell_pixel_height: cell_h,
        }
    }

    fn sync_terminal_sizes(
        &mut self,
        width: u16,
        height: u16,
        window_px: Option<(u16, u16)>,
        cell_px: Option<(u32, u32)>,
    ) {
        let area_h = height.saturating_sub(1).max(1);
        let cell_px = cell_px.or_else(|| {
            let (win_w, win_h) = window_px?;
            if width == 0 || height == 0 {
                return None;
            }
            Some((
                (u32::from(win_w) / u32::from(width)).max(1),
                (u32::from(win_h) / u32::from(height)).max(1),
            ))
        });
        self.last_screen_size = (width, height);
        self.last_cell_px = cell_px;
        let cell_w = cell_px
            .map(|(w, _)| u16::try_from(w).unwrap_or(u16::MAX))
            .unwrap_or(0);
        let cell_h = cell_px
            .map(|(_, h)| u16::try_from(h).unwrap_or(u16::MAX))
            .unwrap_or(0);
        let rects = self.editor.layout(width, area_h);
        for r in rects {
            let Some(win) = self.editor.window(r.window) else {
                continue;
            };
            let bid = win.buffer_id();
            let Some(tid) = self.editor.buffer(bid).and_then(|b| b.terminal_id()) else {
                continue;
            };
            let cols = r.width.max(1);
            let rows = r.height.max(1);
            let pixel_width = if cell_w > 0 {
                (u32::from(cols) * u32::from(cell_w)).min(u32::from(u16::MAX)) as u16
            } else {
                0
            };
            let pixel_height = if cell_h > 0 {
                (u32::from(rows) * u32::from(cell_h)).min(u32::from(u16::MAX)) as u16
            } else {
                0
            };
            let geometry = TerminalGeometry {
                rows,
                cols,
                pixel_width,
                pixel_height,
                cell_pixel_width: cell_w,
                cell_pixel_height: cell_h,
            };
            if self.terminal_sizes.get(&tid) != Some(&geometry) {
                let _ = self.terminals.resize(tid, geometry);
                self.terminal_sizes.insert(tid, geometry);
            }
        }
        // Floating terminal geometry follows terminal resizes.
        if let Some(view) = self.editor.floating_terminal() {
            if let Some(layout) =
                floating_terminal_layout(width, height, &self.editor.ui_config().terminal)
            {
                let cols = layout.content_cols;
                let rows = layout.content_rows;
                let geometry = terminal_geometry(
                    cols,
                    rows,
                    cell_px.map(|(cw, _)| cw),
                    cell_px.map(|(_, ch)| ch),
                );
                if self.terminal_sizes.get(&view.terminal_id) != Some(&geometry) {
                    let _ = self.terminals.resize(view.terminal_id, geometry);
                    self.terminal_sizes.insert(view.terminal_id, geometry);
                }
            }
        }
    }
}

fn terminal_geometry(
    cols: u16,
    rows: u16,
    cell_w: Option<u32>,
    cell_h: Option<u32>,
) -> TerminalGeometry {
    let cell_pixel_width = cell_w
        .map(|w| u16::try_from(w).unwrap_or(u16::MAX))
        .unwrap_or(0);
    let cell_pixel_height = cell_h
        .map(|h| u16::try_from(h).unwrap_or(u16::MAX))
        .unwrap_or(0);
    let pixel_width = if cell_pixel_width > 0 {
        (u32::from(cols) * u32::from(cell_pixel_width)).min(u32::from(u16::MAX)) as u16
    } else {
        0
    };
    let pixel_height = if cell_pixel_height > 0 {
        (u32::from(rows) * u32::from(cell_pixel_height)).min(u32::from(u16::MAX)) as u16
    } else {
        0
    };
    TerminalGeometry {
        rows,
        cols,
        pixel_width,
        pixel_height,
        cell_pixel_width,
        cell_pixel_height,
    }
}

fn mapping_mode_for(mode: Mode) -> MapMode {
    match mode {
        Mode::Normal => MapMode::Normal,
        Mode::Insert | Mode::Replace => MapMode::Insert,
        Mode::Visual(_) => MapMode::Visual,
        Mode::CommandLine => MapMode::Cmdline,
        Mode::Terminal => MapMode::Terminal,
    }
}

fn is_global_terminal_toggle(key: &KeyEvent) -> bool {
    key.modifiers.ctrl
        && !key.modifiers.alt
        && matches!(key.code, KeyCode::Char('\\') | KeyCode::Char('4'))
}

fn has_user_terminal_toggle_mapping(
    mappings: &MappingEngine,
    mode: MapMode,
    key: KeyEvent,
) -> bool {
    mappings.mappings().iter().any(|mapping| {
        mapping.mode == mode && !mapping.builtin && mapping.lhs.len() == 1 && mapping.lhs[0] == key
    })
}

/// Handle the global terminal shortcut before mode dispatch (and before
/// forwarding keys to a terminal PTY). A user mapping for the same key and
/// mode still overrides the default shortcut.
fn global_terminal_action(
    editor: &mut Editor,
    mappings: &MappingEngine,
    key: KeyEvent,
) -> Option<Vec<EditorAction>> {
    if !is_global_terminal_toggle(&key) {
        return None;
    }
    let mode = mapping_mode_for(editor.mode());
    if has_user_terminal_toggle_mapping(mappings, mode, key) {
        return None;
    }
    Some(editor.global_terminal_toggle())
}

fn compute_key_hints_for_with_root_context(
    editor: &Editor,
    mappings: &MappingEngine,
    suppressed: bool,
    root_view: bool,
    context: &MappingContext,
) -> Option<lugide_core::keyhints::KeyHintState> {
    if suppressed {
        return None;
    }
    if !editor.effective_options(editor.active_window_id()).keyhint {
        return None;
    }
    lugide_core::keyhints::discover_key_hints_with_context(editor, mappings, root_view, context)
}

#[cfg(test)]
fn compute_key_hints_for_with_root(
    editor: &Editor,
    mappings: &MappingEngine,
    suppressed: bool,
    root_view: bool,
) -> Option<lugide_core::keyhints::KeyHintState> {
    let context = lugide_core::keyhints::mapping_context_for_editor(editor);
    compute_key_hints_for_with_root_context(editor, mappings, suppressed, root_view, &context)
}

#[cfg(test)]
fn compute_key_hints_for(
    editor: &Editor,
    mappings: &MappingEngine,
    suppressed: bool,
) -> Option<lugide_core::keyhints::KeyHintState> {
    compute_key_hints_for_with_root(editor, mappings, suppressed, false)
}

fn terminal_mapped_ex_text(keys: &[KeyEvent]) -> Option<String> {
    if keys.len() < 2 || keys.last().is_none_or(|key| key.code != KeyCode::Enter) {
        return None;
    }
    let first = keys.first()?;
    if first.code != KeyCode::Char(':') || first.modifiers.ctrl || first.modifiers.alt {
        return None;
    }
    let mut out = String::new();
    for key in &keys[1..keys.len() - 1] {
        if key.modifiers.ctrl || key.modifiers.alt {
            return None;
        }
        if let KeyCode::Char(ch) = key.code {
            out.push(ch);
        } else {
            return None;
        }
    }
    Some(out)
}

fn create_mapping_engine(config: &Config) -> (MappingEngine, Vec<String>) {
    let mut mappings = MappingEngine::new();
    mappings.set_timeout_ms(config.timeout_ms());
    let leader_spec = config.leader_spec();
    let leader_keys = mappings
        .parse_keys(&leader_spec)
        .unwrap_or_else(|_| vec![KeyEvent::char('\\')]);
    mappings.set_leader(Some(
        leader_keys.first().copied().unwrap_or(KeyEvent::char('\\')),
    ));
    let mut errors = Vec::new();
    // Register native editor behaviour descriptors through the mapping API
    // before user-facing builtins/config mappings so discovery is contextual
    // and user mappings can override same-key defaults.
    lugide_core::native_bindings::register_native_bindings(&mut mappings);

    // Built-in LazyVim-inspired defaults. These are real mappings in the
    // registry, shown by which-key hints and overridable by user config.
    let builtin: &[(MapMode, &str, &str, &str)] = &[
        (
            MapMode::Normal,
            "<Leader>ff",
            ":FindFiles<CR>",
            "Find files with fuzzy finder",
        ),
        (
            MapMode::Normal,
            "<Leader>fb",
            ":FindBuffers<CR>",
            "Find buffers with fuzzy finder",
        ),
        (
            MapMode::Normal,
            "<Leader>fr",
            ":FindRecent<CR>",
            "Find recent files with fuzzy finder",
        ),
        (
            MapMode::Normal,
            "<Leader>fd",
            ":FindDirectories<CR>",
            "Find directories with fuzzy finder",
        ),
        (
            MapMode::Normal,
            "<Leader>e",
            ":Directory<CR>",
            "Open directory buffer",
        ),
        (MapMode::Normal, "<Leader>w", ":w<CR>", "Save file"),
        (
            MapMode::Normal,
            "<Leader>m",
            ":Messages<CR>",
            "Message history",
        ),
        (
            MapMode::Normal,
            "<C-\\>",
            ":TerminalToggle<CR>",
            "Toggle floating terminal",
        ),
        (
            MapMode::Insert,
            "<C-\\>",
            ":TerminalToggle<CR>",
            "Toggle floating terminal",
        ),
        (
            MapMode::Visual,
            "<C-\\>",
            ":TerminalToggle<CR>",
            "Toggle floating terminal",
        ),
        (
            MapMode::Cmdline,
            "<C-\\>",
            ":TerminalToggle<CR>",
            "Toggle floating terminal",
        ),
        (
            MapMode::Terminal,
            "<C-\\>",
            ":TerminalToggle<CR>",
            "Toggle floating terminal",
        ),
    ];
    for (mode, lhs_spec, rhs_spec, description) in builtin {
        let lhs = match mappings.parse_keys(lhs_spec) {
            Ok(k) if !k.is_empty() => k,
            Ok(_) => continue,
            Err(err) => {
                errors.push(format!("Invalid built-in mapping lhs '{lhs_spec}': {err}"));
                continue;
            }
        };
        let rhs = match mappings.parse_keys(rhs_spec) {
            Ok(k) => k,
            Err(err) => {
                errors.push(format!("Invalid built-in mapping rhs '{rhs_spec}': {err}"));
                continue;
            }
        };
        // Global builtins (finder, save, messages, terminal toggle) apply in
        // every buffer/UI context; context-specific native editor mappings
        // remain scoped separately.
        if let Err(err) = mappings.set_builtin_mapping_with_context(
            *mode,
            lhs,
            rhs,
            false,
            *description,
            MappingContext::default(),
        ) {
            errors.push(err.to_string());
        }
    }

    for m in &config.mappings {
        let Some(mode) = parse_map_mode(&m.mode) else {
            errors.push(format!("Invalid mapping mode: {}", m.mode));
            continue;
        };
        let lhs = match mappings.parse_keys(&m.lhs) {
            Ok(k) if !k.is_empty() => k,
            Ok(_) => {
                errors.push(format!("Empty mapping lhs: {}", m.lhs));
                continue;
            }
            Err(err) => {
                errors.push(format!("Invalid mapping lhs '{}': {err}", m.lhs));
                continue;
            }
        };
        let rhs = match mappings.parse_keys(&m.rhs) {
            Ok(k) => k,
            Err(err) => {
                errors.push(format!("Invalid mapping rhs '{}': {err}", m.rhs));
                continue;
            }
        };
        let preserved_description = mappings
            .mappings()
            .iter()
            .find(|existing| existing.mode == mode && existing.lhs == lhs && existing.rhs == rhs)
            .and_then(|existing| existing.description.clone());
        if let Err(err) =
            mappings.set_config_mapping(mode, lhs, rhs, m.is_recursive(), preserved_description)
        {
            errors.push(err.to_string());
        }
    }
    (mappings, errors)
}

fn parse_map_mode(mode: &str) -> Option<MapMode> {
    let m = mode.trim().to_ascii_lowercase();
    match m.as_str() {
        "n" | "normal" => Some(MapMode::Normal),
        "i" | "insert" => Some(MapMode::Insert),
        "v" | "visual" | "x" => Some(MapMode::Visual),
        "c" | "cmdline" | "command" | "command-line" | "command_line" => Some(MapMode::Cmdline),
        "t" | "terminal" => Some(MapMode::Terminal),
        _ => None,
    }
}

fn map_mode_char(mode: MapMode) -> char {
    match mode {
        MapMode::Normal => 'n',
        MapMode::Visual => 'v',
        MapMode::Cmdline => 'c',
        MapMode::Insert => 'i',
        MapMode::Terminal => 't',
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lugide_config::{MappingConfig, Options};

    #[test]
    fn default_leader_mappings_and_keyhints_come_from_registry() {
        let config = Config::default();
        let (mut engine, errors) = create_mapping_engine(&config);
        assert!(errors.is_empty(), "{errors:?}");
        let now = Instant::now();
        let result = engine.resolve(MapMode::Normal, KeyEvent::char(' '), now);
        assert_eq!(result, Resolution::Pending);
        let hints = lugide_core::keyhints::compute_key_hints(
            MapMode::Normal,
            engine.pending_keys(),
            engine.mappings(),
        )
        .expect("leader hints");
        for expected in ["f", "e", "w", "m"] {
            assert!(
                hints.entries.iter().any(|entry| entry.next_key == expected),
                "missing keyhint {expected}: {:?}",
                hints.entries
            );
        }
        assert!(
            !hints.entries.iter().any(|entry| entry.next_key == "?"),
            "redundant Leader+? mapping must be removed"
        );
        let f_group = hints
            .entries
            .iter()
            .find(|entry| entry.next_key == "f")
            .unwrap();
        assert!(f_group.group);
        assert_eq!(f_group.description, "+find");

        let result = engine.resolve(MapMode::Normal, KeyEvent::char('f'), now);
        assert_eq!(result, Resolution::Pending);
        let nested = lugide_core::keyhints::compute_key_hints(
            MapMode::Normal,
            engine.pending_keys(),
            engine.mappings(),
        )
        .unwrap();
        assert!(nested.entries.iter().any(|entry| {
            entry.next_key == "f" && entry.description == "Find files with fuzzy finder"
        }));
    }

    #[test]
    fn user_mapping_overrides_builtin_with_same_lhs() {
        let mut config = Config::default();
        config.mappings.push(MappingConfig {
            mode: "normal".to_string(),
            lhs: "<Leader>ff".to_string(),
            rhs: ":echo custom<CR>".to_string(),
            recursive: false,
            noremap: None,
        });
        let (engine, errors) = create_mapping_engine(&config);
        assert!(errors.is_empty());
        let mapping = engine
            .mappings()
            .iter()
            .find(|m| m.mode == MapMode::Normal && format_keys(&m.lhs) == "<Space>ff")
            .expect("overridden mapping");
        assert_eq!(format_keys(&mapping.rhs), ":echo<Space>custom<CR>");
        assert!(!mapping.builtin);
    }

    #[test]
    fn mapping_prefix_persists_without_timeout_and_esc_cancels() {
        let config = Config::default();
        let (mut engine, errors) = create_mapping_engine(&config);
        assert!(errors.is_empty(), "{errors:?}");
        let start = Instant::now();
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char(' '), start),
            Resolution::Pending
        );
        // A long pause must not flush or hide the pending mapping prefix.
        let later = start + Duration::from_secs(60);
        assert!(engine.flush_pending(MapMode::Normal, later).is_empty());
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char('f'), later),
            Resolution::Pending
        );
        assert_eq!(
            engine.pending_keys(),
            &[KeyEvent::char(' '), KeyEvent::char('f')]
        );
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char('f'), later),
            Resolution::Emit(
                engine
                    .parse_keys(":FindFiles<CR>")
                    .expect("parse find files")
            )
        );
        assert!(engine.pending_keys().is_empty());
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char(' '), later),
            Resolution::Pending
        );
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::plain(KeyCode::Esc), later),
            Resolution::Cancelled
        );
        assert!(engine.pending_keys().is_empty());
        let hints = lugide_core::keyhints::compute_key_hints(
            MapMode::Normal,
            &[KeyEvent::char(' ')][..],
            engine.mappings(),
        )
        .expect("leader hints");
        assert!(hints.entries.iter().any(|entry| entry.next_key == "f"));
    }

    #[test]
    fn extension_and_config_mappings_feed_nested_live_keyhints() {
        let mut config = Config::default();
        config.mappings.push(MappingConfig {
            mode: "normal".to_string(),
            lhs: "<Leader>xa".to_string(),
            rhs: ":Messages<CR>".to_string(),
            recursive: false,
            noremap: None,
        });
        let (mut engine, errors) = create_mapping_engine(&config);
        assert!(errors.is_empty(), "{errors:?}");
        let extension_lhs = engine.parse_keys("<Leader>xe").unwrap();
        let extension_rhs = engine.parse_keys(":echo<CR>").unwrap();
        engine
            .set_mapping_with_description(
                MapMode::Normal,
                extension_lhs,
                extension_rhs,
                false,
                Some("Extension: demo".to_string()),
            )
            .unwrap();
        let now = Instant::now();
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char(' '), now),
            Resolution::Pending
        );
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char('x'), now),
            Resolution::Pending
        );
        let hints = lugide_core::keyhints::compute_key_hints(
            MapMode::Normal,
            engine.pending_keys(),
            engine.mappings(),
        )
        .expect("nested hints");
        assert_eq!(hints.prefix, "<Space>x");
        let entry = hints
            .entries
            .iter()
            .find(|entry| entry.next_key == "e")
            .expect("extension continuation");
        assert_eq!(entry.description, "Extension: demo");
        let config_entry = hints
            .entries
            .iter()
            .find(|entry| entry.next_key == "a")
            .expect("config continuation");
        assert!(config_entry.description.contains("Messages"));
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char('a'), now),
            Resolution::Emit(engine.parse_keys(":Messages<CR>").unwrap())
        );
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char(' '), now),
            Resolution::Pending
        );
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char('x'), now),
            Resolution::Pending
        );
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::plain(KeyCode::Esc), now),
            Resolution::Cancelled
        );
    }

    #[test]
    fn floating_terminal_toggle_mappings_and_terminal_ex_mapping_dispatch() {
        let config = Config::default();
        let (mut engine, errors) = create_mapping_engine(&config);
        assert!(errors.is_empty(), "{errors:?}");
        let now = Instant::now();
        for mode in [
            MapMode::Normal,
            MapMode::Insert,
            MapMode::Visual,
            MapMode::Cmdline,
            MapMode::Terminal,
        ] {
            let resolved = engine.resolve(mode, KeyEvent::ctrl('\\'), now);
            assert_eq!(
                resolved,
                Resolution::Emit(engine.parse_keys(":TerminalToggle<CR>").unwrap()),
                "mode {mode:?}"
            );
            let keys = match resolved {
                Resolution::Emit(keys) => keys,
                _ => unreachable!(),
            };
            assert_eq!(
                terminal_mapped_ex_text(&keys).as_deref(),
                Some("TerminalToggle")
            );
        }
        assert!(is_global_terminal_toggle(&KeyEvent::ctrl('\\')));
        assert!(!is_global_terminal_toggle(&KeyEvent::alt('\\')));
        assert!(!is_global_terminal_toggle(&KeyEvent::char('\\')));
    }

    #[test]
    fn global_terminal_shortcut_intercepts_all_modes_before_terminal_forwarding() {
        let config = Config::default();
        let (engine, errors) = create_mapping_engine(&config);
        assert!(errors.is_empty(), "{errors:?}");
        let key = KeyEvent::ctrl('\\');
        let mut editor = Editor::new(lugide_config::Options::default(), std::env::temp_dir());

        let actions = global_terminal_action(&mut editor, &engine, key).expect("normal toggle");
        assert!(matches!(
            actions.first(),
            Some(EditorAction::OpenFloatingTerminal { .. })
        ));
        assert_eq!(editor.mode(), Mode::Terminal);
        // Second press arrives in Terminal mode and must hide instead of being
        // forwarded to the PTY.
        let hide = global_terminal_action(&mut editor, &engine, key).expect("terminal hide");
        assert!(!hide
            .iter()
            .any(|action| matches!(action, EditorAction::TerminalInput { .. })));
        assert!(editor.floating_terminal().is_none());
        assert_eq!(editor.mode(), Mode::Normal);

        // Insert mode.
        editor.handle_key(KeyEvent::char('i'));
        assert_eq!(editor.mode(), Mode::Insert);
        let actions = global_terminal_action(&mut editor, &engine, key).expect("insert toggle");
        assert!(matches!(
            actions.first(),
            Some(EditorAction::OpenFloatingTerminal { .. })
        ));
        assert_eq!(editor.mode(), Mode::Terminal);
        global_terminal_action(&mut editor, &engine, key).expect("insert hide");
        assert_eq!(editor.mode(), Mode::Normal);

        // Visual mode.
        editor.handle_key(KeyEvent::char('v'));
        assert!(matches!(editor.mode(), Mode::Visual(_)));
        global_terminal_action(&mut editor, &engine, key).expect("visual toggle");
        assert_eq!(editor.mode(), Mode::Terminal);
        global_terminal_action(&mut editor, &engine, key).expect("visual hide");
        assert_eq!(editor.mode(), Mode::Normal);

        // Operator-pending mode.
        editor.handle_key(KeyEvent::char('d'));
        assert!(editor.has_native_prefix());
        global_terminal_action(&mut editor, &engine, key).expect("operator toggle");
        assert_eq!(editor.mode(), Mode::Terminal);
        global_terminal_action(&mut editor, &engine, key).expect("operator hide");
        assert_eq!(editor.mode(), Mode::Normal);
        assert!(!editor.has_native_prefix());

        // Command-line mode.
        editor.handle_key(KeyEvent::char(':'));
        editor.handle_key(KeyEvent::char('a'));
        assert_eq!(editor.mode(), Mode::CommandLine);
        global_terminal_action(&mut editor, &engine, key).expect("cmdline toggle");
        assert_eq!(editor.mode(), Mode::Terminal);
        assert!(editor.cmdline().is_none());
        global_terminal_action(&mut editor, &engine, key).expect("cmdline hide");
        assert_eq!(editor.mode(), Mode::Normal);

        // A user mapping for the mode takes precedence over the built-in shortcut.
        let mut custom = Config::default();
        custom.mappings.push(MappingConfig {
            mode: "insert".to_string(),
            lhs: "<C-\\>".to_string(),
            rhs: ":Messages<CR>".to_string(),
            recursive: false,
            noremap: None,
        });
        let (custom_engine, errors) = create_mapping_engine(&custom);
        assert!(errors.is_empty(), "{errors:?}");
        editor.handle_key(KeyEvent::char('i'));
        assert!(global_terminal_action(&mut editor, &custom_engine, key).is_none());
        assert!(editor.floating_terminal().is_none());
    }

    #[test]
    fn mapping_audit_removes_redundant_entries_and_keeps_fuzzy_finder() {
        let config = Config::default();
        let (engine, errors) = create_mapping_engine(&config);
        assert!(errors.is_empty(), "{errors:?}");
        let mappings = engine.mappings();
        let normal: Vec<_> = mappings
            .iter()
            .filter(|mapping| mapping.mode == MapMode::Normal)
            .collect();
        let lhs = |spec: &str| engine.parse_keys(spec).unwrap();
        // Redundant leader window-close mapping was removed; native Ctrl-w
        // remains the primary window-management interface.
        assert!(!normal.iter().any(|mapping| mapping.lhs == lhs("<Space>q")));
        for duplicate in ["<Space>c", "<Space>o", "<Space>s", "<Space>v"] {
            assert!(!normal.iter().any(|mapping| mapping.lhs == lhs(duplicate)));
        }
        let files = normal
            .iter()
            .find(|mapping| mapping.lhs == lhs("<Space>ff"))
            .expect("fuzzy file finder mapping");
        assert_eq!(files.rhs, lhs(":FindFiles<CR>"));
        assert!(files
            .description
            .as_deref()
            .unwrap_or("")
            .contains("fuzzy finder"));
        // No standalone Find File entry/description exists.
        assert!(!normal.iter().any(|mapping| {
            mapping.description.as_deref().is_some_and(|description| {
                description.eq_ignore_ascii_case("Find File")
                    || description.eq_ignore_ascii_case("Find file")
            })
        }));
        // No duplicate left-hand sides within a mode and no duplicate
        // leader descriptions/actions.
        let mut seen_lhs = std::collections::HashSet::new();
        for mapping in mappings.iter().filter(|mapping| !mapping.native) {
            assert!(
                seen_lhs.insert((mapping.mode, mapping.lhs.clone())),
                "duplicate mapping {:?} {:?}",
                mapping.mode,
                format_keys(&mapping.lhs)
            );
        }
        let mut leader_actions = std::collections::HashSet::new();
        for mapping in &normal {
            let name = format_keys(&mapping.lhs);
            if name.starts_with("<Space>") {
                assert!(
                    leader_actions.insert(format_keys(&mapping.rhs)),
                    "duplicate leader action for {name}"
                );
            }
        }
    }

    #[test]
    fn which_key_discovers_native_and_registered_prefixes_in_every_mode() {
        let mut config = Config::default();
        config.mappings.push(MappingConfig {
            mode: "normal".to_string(),
            lhs: "<Leader>z".to_string(),
            rhs: ":Messages<CR>".to_string(),
            recursive: false,
            noremap: None,
        });
        config.mappings.push(MappingConfig {
            mode: "insert".to_string(),
            lhs: "jk".to_string(),
            rhs: "<Esc>".to_string(),
            recursive: false,
            noremap: None,
        });
        config.mappings.push(MappingConfig {
            mode: "cmdline".to_string(),
            lhs: "zz".to_string(),
            rhs: "<Esc>".to_string(),
            recursive: false,
            noremap: None,
        });
        config.mappings.push(MappingConfig {
            mode: "terminal".to_string(),
            lhs: "zx".to_string(),
            rhs: ":TerminalClose<CR>".to_string(),
            recursive: false,
            noremap: None,
        });
        let (mut engine, errors) = create_mapping_engine(&config);
        assert!(errors.is_empty(), "{errors:?}");
        let now = Instant::now();
        let mut editor = Editor::new(lugide_config::Options::default(), std::env::temp_dir());
        editor.set_view_sizes(&[(editor.active_window_id(), 100, 24)]);

        // Leader registry prefix (includes config override) and no removed q.
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char(' '), now),
            Resolution::Pending
        );
        let hints = compute_key_hints_for(&editor, &engine, false).expect("leader hints");
        assert_eq!(hints.prefix, "<Space>");
        assert!(hints.entries.iter().any(|entry| entry.next_key == "f"));
        assert!(hints.entries.iter().any(|entry| entry.next_key == "z"));
        assert!(!hints.entries.iter().any(|entry| entry.next_key == "q"));
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::plain(KeyCode::Esc), now),
            Resolution::Cancelled
        );

        // Native prefixes not in the mapping registry: g, Ctrl-w, z.
        editor.handle_key(KeyEvent::char('g'));
        let hints = compute_key_hints_for(&editor, &engine, false).expect("g hints");
        assert_eq!(hints.prefix, "g");
        assert!(hints.entries.iter().any(|entry| entry.next_key == "g"));
        editor.handle_key(KeyEvent::char('g'));
        assert!(compute_key_hints_for(&editor, &engine, false).is_none());

        editor.handle_key(KeyEvent::ctrl('w'));
        let hints = compute_key_hints_for(&editor, &engine, false).expect("C-w hints");
        assert_eq!(hints.prefix, "<C-w>");
        assert!(hints.entries.iter().any(|entry| entry.next_key == "s"));
        editor.handle_key(KeyEvent::plain(KeyCode::Esc));
        assert!(compute_key_hints_for(&editor, &engine, false).is_none());

        editor.handle_key(KeyEvent::char('z'));
        let hints = compute_key_hints_for(&editor, &engine, false).expect("z hints");
        assert_eq!(hints.prefix, "z");
        assert!(hints.entries.iter().any(|entry| entry.next_key == "a"));
        editor.handle_key(KeyEvent::plain(KeyCode::Esc));

        // Standalone key with no continuation shows no hints.
        editor.handle_key(KeyEvent::char('h'));
        assert!(compute_key_hints_for(&editor, &engine, false).is_none());

        // Insert mode custom prefix jk.
        editor.handle_key(KeyEvent::char('i'));
        assert_eq!(
            engine.resolve(MapMode::Insert, KeyEvent::char('j'), now),
            Resolution::Pending
        );
        let hints = compute_key_hints_for(&editor, &engine, false).expect("insert jk hints");
        assert_eq!(hints.mode, MapMode::Insert);
        assert_eq!(hints.prefix, "j");
        assert_eq!(hints.entries[0].next_key, "k");
        assert_eq!(
            engine.resolve(MapMode::Insert, KeyEvent::plain(KeyCode::Esc), now),
            Resolution::Cancelled
        );
        editor.handle_key(KeyEvent::plain(KeyCode::Esc));

        // Visual mode native g prefix.
        editor.handle_key(KeyEvent::char('v'));
        editor.handle_key(KeyEvent::char('g'));
        let hints = compute_key_hints_for(&editor, &engine, false).expect("visual g hints");
        assert_eq!(hints.mode, MapMode::Visual);
        assert_eq!(hints.prefix, "g");
        editor.handle_key(KeyEvent::plain(KeyCode::Esc));
        editor.handle_key(KeyEvent::plain(KeyCode::Esc));

        // Command-line prefix zz.
        editor.handle_key(KeyEvent::char(':'));
        assert_eq!(
            engine.resolve(MapMode::Cmdline, KeyEvent::char('z'), now),
            Resolution::Pending
        );
        let hints = compute_key_hints_for(&editor, &engine, false).expect("cmdline hints");
        assert_eq!(hints.mode, MapMode::Cmdline);
        assert_eq!(hints.entries[0].next_key, "z");
        assert_eq!(
            engine.resolve(MapMode::Cmdline, KeyEvent::plain(KeyCode::Esc), now),
            Resolution::Cancelled
        );
        editor.handle_key(KeyEvent::plain(KeyCode::Esc));

        // Terminal mode prefix zx.
        editor.global_terminal_toggle();
        assert_eq!(editor.mode(), Mode::Terminal);
        assert_eq!(
            engine.resolve(MapMode::Terminal, KeyEvent::char('z'), now),
            Resolution::Pending
        );
        let hints = compute_key_hints_for(&editor, &engine, false).expect("terminal hints");
        assert_eq!(hints.mode, MapMode::Terminal);
        assert_eq!(hints.entries[0].next_key, "x");
    }

    #[test]
    fn backspace_rewinds_which_key_prefixes_without_leaving_pending_state() {
        let config = Config::default();
        let (mut engine, errors) = create_mapping_engine(&config);
        assert!(errors.is_empty());
        let now = Instant::now();
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char(' '), now),
            Resolution::Pending
        );
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char('f'), now),
            Resolution::Pending
        );
        let leader_hints = lugide_core::keyhints::compute_key_hints(
            MapMode::Normal,
            engine.pending_keys(),
            engine.mappings(),
        )
        .unwrap();
        assert_eq!(leader_hints.prefix, "<Space>f");
        assert!(leader_hints.entries.iter().any(|e| e.next_key == "f"));

        // Rewind one level to the Leader view.
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::plain(KeyCode::Backspace), now),
            Resolution::Rewound
        );
        assert_eq!(engine.pending_keys(), &[KeyEvent::char(' ')]);
        let hints = lugide_core::keyhints::compute_key_hints(
            MapMode::Normal,
            engine.pending_keys(),
            engine.mappings(),
        )
        .unwrap();
        assert_eq!(hints.prefix, "<Space>");
        assert!(hints.entries.iter().any(|e| e.next_key == "f"));

        // Rewind again to the empty root and show the root mapping view.
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::plain(KeyCode::Backspace), now),
            Resolution::Rewound
        );
        assert!(engine.pending_keys().is_empty());
        let editor = Editor::new(Options::default(), std::env::temp_dir());
        let root = compute_key_hints_for_with_root(&editor, &engine, false, true)
            .expect("root mapping view");
        assert_eq!(root.prefix, "(root)");
        for required in ["<Space>", "<C-w>", "g", "z", "v", "d", "c", "y", "<C-\\>"] {
            assert!(
                root.entries.iter().any(|entry| entry.next_key == required),
                "root mapping view missing {required}: {:?}",
                root.entries
            );
        }
        let v = root.entries.iter().find(|e| e.next_key == "v").unwrap();
        assert!(!v.group, "standalone v must be a leaf entry");
        let mut root_keys = std::collections::HashSet::new();
        for entry in &root.entries {
            assert!(
                root_keys.insert(entry.next_key.as_str()),
                "duplicate root key {}",
                entry.next_key
            );
        }
        // With no active prefix, Backspace is ordinary input again.
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::plain(KeyCode::Backspace), now),
            Resolution::Unmatched
        );
    }

    #[test]
    fn native_prefix_backspace_rewinds_layers_and_never_edits_text() {
        let mut editor = Editor::new(Options::default(), std::env::temp_dir());
        editor.handle_key(KeyEvent::char('i'));
        for ch in "abc".chars() {
            editor.handle_key(KeyEvent::char(ch));
        }
        editor.handle_key(KeyEvent::plain(KeyCode::Esc));
        assert_eq!(editor.current_buffer().text(), "abc");

        // Operator + text object rewinds to operator first.
        editor.handle_key(KeyEvent::char('d'));
        editor.handle_key(KeyEvent::char('i'));
        let hints = lugide_core::keyhints::compute_editor_key_hints(&editor).unwrap();
        assert_eq!(hints.prefix, "di");
        assert!(editor.rewind_native_prefix());
        let hints = lugide_core::keyhints::compute_editor_key_hints(&editor).unwrap();
        assert_eq!(hints.prefix, "d");
        assert!(editor.rewind_native_prefix());
        assert!(!editor.has_active_native_sequence());
        assert!(lugide_core::keyhints::compute_editor_key_hints(&editor).is_none());
        assert_eq!(editor.current_buffer().text(), "abc");

        // Insert register prompt rewinds without inserting or deleting text.
        editor.handle_key(KeyEvent::char('i'));
        editor.handle_key(KeyEvent::ctrl('r'));
        assert!(editor.has_active_native_sequence());
        assert!(editor.rewind_native_prefix());
        assert!(!editor.has_active_native_sequence());
        assert_eq!(editor.current_buffer().text(), "abc");
    }

    #[test]
    fn mapping_mutations_and_leader_changes_stay_synchronized_with_keyhints() {
        let mut engine = MappingEngine::new();
        let now = Instant::now();
        engine.set_leader(Some(KeyEvent::char(';')));
        let lhs = engine.parse_keys("<Leader>x").unwrap();
        engine
            .set_mapping_with_description(
                MapMode::Normal,
                lhs,
                engine.parse_keys(":w<CR>").unwrap(),
                false,
                Some("Leader x".to_string()),
            )
            .unwrap();
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char(';'), now),
            Resolution::Pending
        );
        let hints = compute_key_hints_for(
            &Editor::new(Options::default(), std::env::temp_dir()),
            &engine,
            false,
        )
        .unwrap();
        assert_eq!(hints.prefix, ";");
        assert!(hints.entries.iter().any(|e| e.next_key == "x"));

        // Changing the leader reparses new mappings under the new prefix and
        // the displayed hints follow the live registry.
        engine.set_leader(Some(KeyEvent::char(',')));
        let new_lhs = engine.parse_keys("<Leader>y").unwrap();
        engine
            .set_mapping_with_description(
                MapMode::Normal,
                new_lhs,
                engine.parse_keys(":q<CR>").unwrap(),
                false,
                Some("Leader y".to_string()),
            )
            .unwrap();
        engine.clear_pending();
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char(','), now),
            Resolution::Pending
        );
        let hints = compute_key_hints_for(
            &Editor::new(Options::default(), std::env::temp_dir()),
            &engine,
            false,
        )
        .unwrap();
        assert_eq!(hints.prefix, ",");
        assert!(hints.entries.iter().any(|e| e.next_key == "y"));
        assert!(!hints.entries.iter().any(|e| e.next_key == "x"));

        // Removing a mapping while its prefix is pending drops stale hints.
        let remove_lhs = engine.parse_keys("<Leader>y").unwrap();
        engine.remove_mapping(MapMode::Normal, &remove_lhs);
        assert!(engine.pending_keys().is_empty());
        assert!(compute_key_hints_for(
            &Editor::new(Options::default(), std::env::temp_dir()),
            &engine,
            false
        )
        .is_none());
        // Replacing a prefix mapping updates its displayed description.
        let lhs = engine.parse_keys(",z").unwrap();
        engine
            .set_mapping_with_description(
                MapMode::Normal,
                lhs.clone(),
                engine.parse_keys(":w<CR>").unwrap(),
                false,
                Some("Old action".to_string()),
            )
            .unwrap();
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char(','), now),
            Resolution::Pending
        );
        engine
            .set_mapping_with_description(
                MapMode::Normal,
                lhs,
                engine.parse_keys(":q<CR>").unwrap(),
                false,
                Some("New action".to_string()),
            )
            .unwrap();
        let hints = compute_key_hints_for(
            &Editor::new(Options::default(), std::env::temp_dir()),
            &engine,
            false,
        )
        .unwrap();
        assert!(hints.entries.iter().any(|e| e.description == "New action"));
        assert!(!hints.entries.iter().any(|e| e.description == "Old action"));
    }

    #[test]
    fn changing_configured_leader_reparses_effective_mappings_and_hints() {
        let config = Config {
            leader: ";".to_string(),
            ..Config::default()
        };
        let (mut semicolon_engine, errors) = create_mapping_engine(&config);
        assert!(errors.is_empty());
        let now = Instant::now();
        assert_eq!(
            semicolon_engine.resolve(MapMode::Normal, KeyEvent::char(';'), now),
            Resolution::Pending
        );
        let hints = compute_key_hints_for(
            &Editor::new(Options::default(), std::env::temp_dir()),
            &semicolon_engine,
            false,
        )
        .unwrap();
        assert_eq!(hints.prefix, ";");
        assert!(hints.entries.iter().any(|entry| entry.next_key == "f"));
        semicolon_engine.clear_pending();
        assert_eq!(
            semicolon_engine.resolve(MapMode::Normal, KeyEvent::char(' '), now),
            Resolution::Unmatched
        );

        let comma_config = Config {
            leader: ",".to_string(),
            ..Config::default()
        };
        let (mut comma_engine, errors) = create_mapping_engine(&comma_config);
        assert!(errors.is_empty());
        assert_eq!(
            comma_engine.resolve(MapMode::Normal, KeyEvent::char(','), now),
            Resolution::Pending
        );
        let hints = compute_key_hints_for(
            &Editor::new(Options::default(), std::env::temp_dir()),
            &comma_engine,
            false,
        )
        .unwrap();
        assert_eq!(hints.prefix, ",");
        assert!(hints.entries.iter().any(|entry| entry.next_key == "f"));
        comma_engine.clear_pending();
        assert_eq!(
            comma_engine.resolve(MapMode::Normal, KeyEvent::char(';'), now),
            Resolution::Unmatched
        );
    }
    #[test]
    fn root_which_key_catalogue_syncs_modes_registry_leader_and_native_navigation() {
        let mut config = Config {
            leader: ";".to_string(),
            ..Config::default()
        };
        config.mappings.push(MappingConfig {
            mode: "normal".to_string(),
            lhs: "<Leader>x".to_string(),
            rhs: ":Messages<CR>".to_string(),
            recursive: false,
            noremap: None,
        });
        config.mappings.push(MappingConfig {
            mode: "insert".to_string(),
            lhs: "jk".to_string(),
            rhs: "<Esc>".to_string(),
            recursive: false,
            noremap: None,
        });
        let (mut engine, errors) = create_mapping_engine(&config);
        assert!(errors.is_empty(), "{errors:?}");
        // Builtin and config origins are tracked in the effective registry.
        assert!(engine.mappings().iter().any(|m| {
            engine.mapping_origin(m.mode, &m.lhs) == Some(MappingOrigin::Builtin)
                && m.lhs.len() == 2
        }));
        assert!(engine.mappings().iter().any(|m| {
            format_keys(&m.lhs) == ";x"
                && engine.mapping_origin(m.mode, &m.lhs) == Some(MappingOrigin::Config)
        }));
        // Runtime + extension layers.
        let runtime_lhs = engine.parse_keys(";r").unwrap();
        engine
            .set_mapping_with_origin(
                MapMode::Normal,
                runtime_lhs,
                engine.parse_keys(":echo runtime<CR>").unwrap(),
                false,
                Some("Runtime action".to_string()),
                MappingOrigin::Runtime,
            )
            .unwrap();
        let ext_lhs = engine.parse_keys(";e").unwrap();
        engine
            .set_extension_mapping(
                "demo",
                MapMode::Normal,
                ext_lhs,
                engine.parse_keys(":echo extension<CR>").unwrap(),
                false,
                Some("Extension: demo".to_string()),
            )
            .unwrap();
        let mut editor = Editor::new(Options::default(), std::env::temp_dir());
        let root =
            compute_key_hints_for_with_root(&editor, &engine, false, true).expect("root catalogue");
        assert_eq!(root.mode, MapMode::Normal);
        assert!(root
            .entries
            .iter()
            .any(|e| e.next_key == ";" && e.group && e.description == "Leader mappings"));
        assert!(!root.entries.iter().any(|e| e.next_key == "<Space>"));
        for required in ["<C-w>", "g", "z", "v", "d", "c", "y"] {
            assert!(
                root.entries.iter().any(|e| e.next_key == required),
                "native root {required} missing"
            );
        }
        assert!(root.entries.iter().all(|e| root
            .entries
            .iter()
            .filter(|o| o.next_key == e.next_key)
            .count()
            == 1));

        // From the root view, native Ctrl-W and g navigation still work.
        editor.handle_key(KeyEvent::ctrl('w'));
        let cw = compute_key_hints_for(&editor, &engine, false).expect("Ctrl-W hints");
        assert_eq!(cw.prefix, "<C-w>");
        assert!(cw.entries.iter().any(|e| e.next_key == "s"));
        assert!(editor.rewind_native_prefix());
        let root = compute_key_hints_for_with_root(&editor, &engine, false, true).unwrap();
        assert!(root.entries.iter().any(|e| e.next_key == "v"));
        editor.handle_key(KeyEvent::char('g'));
        let g = compute_key_hints_for(&editor, &engine, false).expect("g hints");
        assert_eq!(g.prefix, "g");
        assert!(g.entries.iter().any(|e| e.next_key == "g"));
        assert!(editor.rewind_native_prefix());

        // Operator pending d rewinds to root with operator groups present.
        editor.handle_key(KeyEvent::char('d'));
        editor.handle_key(KeyEvent::char('i'));
        let di = compute_key_hints_for(&editor, &engine, false).expect("di hints");
        assert_eq!(di.prefix, "di");
        assert!(editor.rewind_native_prefix());
        assert!(editor.rewind_native_prefix());
        let root = compute_key_hints_for_with_root(&editor, &engine, false, true).unwrap();
        for required in ["d", "c", "y"] {
            assert!(root.entries.iter().any(|e| e.next_key == required));
        }

        // Dynamic unmap and extension removal update root/pending discovery.
        engine.clear_pending();
        engine.remove_mapping(MapMode::Normal, &engine.parse_keys(";r").unwrap());
        engine.remove_extension_mappings(Some("demo"));
        assert_eq!(
            engine.resolve(
                MapMode::Normal,
                KeyEvent::char(';'),
                std::time::Instant::now()
            ),
            Resolution::Pending
        );
        let pending = compute_key_hints_for(&editor, &engine, false).expect("leader pending");
        assert!(pending.entries.iter().any(|e| e.next_key == "x"));
        assert!(!pending.entries.iter().any(|e| e.next_key == "r"));
        assert!(!pending.entries.iter().any(|e| e.next_key == "e"));
        engine.clear_pending();

        // Insert mode root has insert mappings and native insert prefixes only.
        editor.handle_key(KeyEvent::char('i'));
        let insert_root = compute_key_hints_for_with_root(&editor, &engine, false, true).unwrap();
        assert_eq!(insert_root.mode, MapMode::Insert);
        assert!(insert_root
            .entries
            .iter()
            .any(|e| e.next_key == "j" && e.group));
        assert!(insert_root.entries.iter().any(|e| e.next_key == "<C-r>"));
        assert!(!insert_root.entries.iter().any(|e| e.next_key == "g"));
        assert!(!insert_root.entries.iter().any(|e| e.next_key == "v"));
        editor.handle_key(KeyEvent::plain(KeyCode::Esc));

        // Visual mode root is mode-specific and includes standalone v.
        editor.handle_key(KeyEvent::char('v'));
        let visual_root = compute_key_hints_for_with_root(&editor, &engine, false, true).unwrap();
        assert_eq!(visual_root.mode, MapMode::Visual);
        assert!(visual_root.entries.iter().any(|e| e.next_key == "g"));
        let v = visual_root
            .entries
            .iter()
            .find(|e| e.next_key == "v")
            .unwrap();
        assert!(!v.group);
        assert!(!visual_root.entries.iter().any(|e| e.next_key == "<C-w>"));
    }
    #[test]
    fn which_key_is_contextual_registry_driven_and_redundant_leader_panel_is_gone() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let seq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root =
            std::env::temp_dir().join(format!("lugide-context-hints-{}-{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("subdir")).unwrap();
        let rust_path = root.join("rust_file.rs");
        let plain_path = root.join("plain_file.txt");
        std::fs::write(&rust_path, "fn main() {}\n").unwrap();
        std::fs::write(&plain_path, "plain text\n").unwrap();
        let config = Config::default();
        let (mut engine, errors) = create_mapping_engine(&config);
        assert!(errors.is_empty(), "{errors:?}");

        // Leader+? and :Keymaps are completely removed.
        let leader_q: Vec<_> = engine
            .mappings()
            .iter()
            .filter(|m| {
                m.mode == MapMode::Normal && engine.parse_keys("<Leader>?").unwrap() == m.lhs
            })
            .collect();
        assert!(leader_q.is_empty(), "Leader+? mapping must be removed");
        assert!(matches!(
            lugide_ex::parse("Keymaps").unwrap().command,
            lugide_ex::ExCommand::Unknown { .. }
        ));
        assert!(matches!(
            lugide_ex::parse("whichkey").unwrap().command,
            lugide_ex::ExCommand::Unknown { .. }
        ));

        let mut editor = Editor::new(Options::default(), root.clone());
        editor.set_view_sizes(&[(editor.active_window_id(), 100, 30)]);
        editor.open_files(&[rust_path.clone(), plain_path.clone()]);
        let rust_id = editor
            .buffers()
            .iter()
            .find(|b| b.path() == Some(rust_path.as_path()))
            .map(|b| b.id())
            .unwrap();
        let plain_id = editor
            .buffers()
            .iter()
            .find(|b| b.path() == Some(plain_path.as_path()))
            .map(|b| b.id())
            .unwrap();
        assert!(editor.focus_buffer(rust_id));

        // Filetype-specific and buffer-specific mappings come from the typed
        // registration API, not from Which-Key hardcoding.
        let lhs_k = engine.parse_keys("K").unwrap();
        engine
            .set_mapping_with_context(
                MapMode::Normal,
                lhs_k,
                engine.parse_keys(":echo<Space>rust<CR>").unwrap(),
                false,
                Some("Rust filetype action".to_string()),
                MappingContext::default().with_filetype("rust"),
            )
            .unwrap();
        let lhs_x = engine.parse_keys("X").unwrap();
        engine
            .set_mapping_with_context(
                MapMode::Normal,
                lhs_x,
                engine.parse_keys(":echo<Space>buffer<CR>").unwrap(),
                false,
                Some("Rust buffer local action".to_string()),
                MappingContext::default().with_buffer_id(rust_id),
            )
            .unwrap();

        let rust_root =
            compute_key_hints_for_with_root(&editor, &engine, false, true).expect("source root");
        assert_eq!(rust_root.mode, MapMode::Normal);
        for required in ["v", "d", "g", "<C-w>"] {
            assert!(
                rust_root.entries.iter().any(|e| e.next_key == required),
                "source root missing {required}: {:?}",
                rust_root.entries
            );
        }
        assert!(rust_root
            .entries
            .iter()
            .any(|e| e.next_key == "K" && e.description == "Rust filetype action"));
        assert!(rust_root
            .entries
            .iter()
            .any(|e| e.next_key == "X" && e.description == "Rust buffer local action"));
        assert!(!rust_root
            .entries
            .iter()
            .any(|e| e.description.contains("Rename selected entry")));
        let mut seen = std::collections::HashSet::new();
        for entry in &rust_root.entries {
            assert!(seen.insert(entry.next_key.clone()));
        }

        // Switching to another buffer with a different filetype updates the
        // contextual set immediately (no stale filetype/buffer mappings).
        assert!(editor.focus_buffer(plain_id));
        let plain_root = compute_key_hints_for_with_root(&editor, &engine, false, true)
            .expect("plain source root");
        assert!(!plain_root
            .entries
            .iter()
            .any(|e| e.description == "Rust filetype action"));
        assert!(!plain_root
            .entries
            .iter()
            .any(|e| e.description == "Rust buffer local action"));
        assert!(plain_root.entries.iter().any(|e| e.next_key == "v"));

        // File explorer (directory buffer) focus surfaces explorer mappings,
        // not the ordinary source-buffer editor catalogue.
        editor.open_path(&root).unwrap();
        assert!(editor.current_buffer().is_directory());
        let explorer_root =
            compute_key_hints_for_with_root(&editor, &engine, false, true).expect("explorer root");
        let explorer_keys: Vec<&str> = explorer_root
            .entries
            .iter()
            .map(|e| e.next_key.as_str())
            .collect();
        for required in ["h", "l", "a", "d", "r", "C", "R", ".", "q"] {
            assert!(
                explorer_keys.contains(&required),
                "explorer root missing {required}: {explorer_keys:?}"
            );
        }
        assert!(
            !explorer_keys.contains(&"v"),
            "explorer root must not include source-buffer Visual mapping"
        );
        assert!(explorer_root
            .entries
            .iter()
            .any(|e| e.next_key == "r" && e.description == "Rename selected entry"));
        assert!(!explorer_root
            .entries
            .iter()
            .any(|e| e.description == "Delete operator"));

        // Visual mode context.
        assert!(editor.focus_buffer(rust_id));
        editor.handle_key(KeyEvent::char('v'));
        let visual_root =
            compute_key_hints_for_with_root(&editor, &engine, false, true).expect("visual root");
        assert_eq!(visual_root.mode, MapMode::Visual);
        assert!(visual_root.entries.iter().any(|e| e.next_key == "v"));
        assert!(visual_root.entries.iter().any(|e| e.next_key == "<C-v>"));
        assert!(!visual_root.entries.iter().any(|e| e.next_key == "<C-w>"));
        editor.handle_key(KeyEvent::plain(KeyCode::Esc));

        // Insert mode context.
        editor.handle_key(KeyEvent::char('i'));
        let insert_root =
            compute_key_hints_for_with_root(&editor, &engine, false, true).expect("insert root");
        assert_eq!(insert_root.mode, MapMode::Insert);
        assert!(insert_root.entries.iter().any(|e| e.next_key == "<C-r>"));
        assert!(!insert_root.entries.iter().any(|e| e.next_key == "g"));
        assert!(!insert_root.entries.iter().any(|e| e.next_key == "v"));
        editor.handle_key(KeyEvent::plain(KeyCode::Esc));

        // Floating terminal focus/context uses terminal/panel mappings only.
        editor.global_terminal_toggle();
        assert_eq!(editor.mode(), Mode::Terminal);
        assert!(editor.floating_terminal().is_some());
        let terminal_context = lugide_core::keyhints::mapping_context_for_editor(&editor);
        assert_eq!(
            terminal_context.surface,
            Some(MappingSurface::FloatingTerminal)
        );
        let terminal_hints = lugide_core::keyhints::discover_key_hints_with_context(
            &editor,
            &engine,
            true,
            &terminal_context,
        )
        .expect("floating terminal root");
        assert_eq!(terminal_hints.mode, MapMode::Terminal);
        assert!(terminal_hints
            .entries
            .iter()
            .any(|e| e.next_key == "<C-\\>" && e.description == "Toggle floating terminal"));
        assert!(!terminal_hints.entries.iter().any(|e| e.next_key == "g"));
        assert!(!terminal_hints.entries.iter().any(|e| e.next_key == "v"));
        editor.global_terminal_toggle();
        assert_eq!(editor.mode(), Mode::Normal);

        // Finder/overlay surfaces are explicit typed contexts too.
        let finder_lhs = engine.parse_keys("j").unwrap();
        engine
            .set_mapping_with_context(
                MapMode::Normal,
                finder_lhs,
                engine.parse_keys("<Down>").unwrap(),
                false,
                Some("Finder next result".to_string()),
                MappingContext::default().with_surface(MappingSurface::Finder),
            )
            .unwrap();
        let mut finder_context = lugide_core::keyhints::mapping_context_for_editor(&editor);
        finder_context.surface = Some(MappingSurface::Finder);
        let finder_hints = lugide_core::keyhints::discover_key_hints_with_context(
            &editor,
            &engine,
            true,
            &finder_context,
        )
        .expect("finder context hints");
        assert!(finder_hints
            .entries
            .iter()
            .any(|e| e.next_key == "j" && e.description == "Finder next result"));
        assert!(!finder_hints
            .entries
            .iter()
            .any(|e| e.description == "Move down"));
        engine.remove_mapping(MapMode::Normal, &engine.parse_keys("j").unwrap());

        // Runtime mapping addition/removal and extension mappings update live.
        let comma_r = engine.parse_keys(",r").unwrap();
        engine
            .set_mapping_with_context(
                MapMode::Normal,
                comma_r.clone(),
                engine.parse_keys(":echo<Space>runtime<CR>").unwrap(),
                false,
                Some("Runtime live action".to_string()),
                MappingContext::default(),
            )
            .unwrap();
        let with_runtime = compute_key_hints_for_with_root(&editor, &engine, false, true).unwrap();
        assert!(with_runtime.entries.iter().any(|e| e.next_key == ","));
        engine.remove_mapping(MapMode::Normal, &comma_r);
        let without_runtime =
            compute_key_hints_for_with_root(&editor, &engine, false, true).unwrap();
        assert!(!without_runtime.entries.iter().any(|e| e.next_key == ","));

        engine
            .set_extension_mapping(
                "demo",
                MapMode::Normal,
                engine.parse_keys(",e").unwrap(),
                engine.parse_keys(":echo<Space>ext<CR>").unwrap(),
                false,
                Some("Extension: demo".to_string()),
            )
            .unwrap();
        let with_ext = compute_key_hints_for_with_root(&editor, &engine, false, true).unwrap();
        assert!(with_ext.entries.iter().any(|e| e.next_key == ","));
        assert_eq!(engine.remove_extension_mappings(Some("demo")), 1);
        let without_ext = compute_key_hints_for_with_root(&editor, &engine, false, true).unwrap();
        assert!(!without_ext.entries.iter().any(|e| e.next_key == ","));

        // Pending native prefix and prompt discovery comes from registered
        // descriptors/prompt hints rather than a hardcoded renderer table.
        editor.handle_key(KeyEvent::char('g'));
        let g_hints = compute_key_hints_for(&editor, &engine, false).expect("g hints");
        for key in ["g", "J", "j", "k"] {
            assert!(
                g_hints.entries.iter().any(|e| e.next_key == key),
                "missing g continuation {key}"
            );
        }
        editor.handle_key(KeyEvent::plain(KeyCode::Esc));
        editor.handle_key(KeyEvent::char('f'));
        let f_hints = compute_key_hints_for(&editor, &engine, false).expect("f prompt hints");
        assert!(f_hints.entries.iter().any(|e| e.next_key == "<char>"));
        editor.handle_key(KeyEvent::plain(KeyCode::Esc));
        engine.clear_pending();
        let _ = std::fs::remove_dir_all(&root);
    }
}
