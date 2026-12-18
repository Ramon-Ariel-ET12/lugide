use crate::buffer::{load_file, normalize_path};
use crate::registers::Registers;
use crate::search_state::SearchState;
use crate::window::{LayoutNode, SplitDir};
use crate::{
    Buffer, BufferId, CommandLine, Cursor, EditorAction, EditorEvent, ExtensionBufferInfo,
    ExtensionCommandInfo, FileFormat, MessageLevel, Mode, TerminalId, VisualSelection, Window,
    WindowId, WindowRect,
};
use lugide_config::{
    canonical_option_name, is_boolean_option, OptionValue, Options, OptionsOverrides, UiConfig,
};
use lugide_input::{KeyCode, KeyEvent};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operator {
    Delete,
    Change,
    Yank,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OperatorPending {
    pub op: Operator,
    pub count: usize,
    pub register: Option<char>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Pending {
    #[default]
    None,
    G,
    Z,
    Find {
        forward: bool,
        till: bool,
    },
    ReplaceChar,
    Register,
    TextObject {
        around: bool,
    },
    Window,
    TerminalEscape,
    InsertRegister,
    MacroRecord,
    MacroReplay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InsertEntry {
    LowerI,
    UpperI,
    LowerA,
    UpperA,
    OpenBelow,
    OpenAbove,
}

#[derive(Clone, Debug)]
pub(crate) struct BlockChange {
    pub start_line: usize,
    pub end_line: usize,
    pub col: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct InsertSession {
    pub entry: InsertEntry,
    pub count: usize,
    pub typed: String,
    pub replace: bool,
    pub replace_backups: Vec<Option<char>>,
    pub block_change: Option<BlockChange>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FindRepeat {
    pub forward: bool,
    pub till: bool,
    pub ch: char,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct InputState {
    pub count: Option<usize>,
    pub register: Option<char>,
    pub operator: Option<OperatorPending>,
    pub pending: Pending,
    pub insert: Option<InsertSession>,
    pub visual_anchor: Option<Cursor>,
    pub last_find: Option<FindRepeat>,
    pub last_visual: Option<VisualSelection>,
}

#[derive(Clone, Debug)]
pub(crate) struct Capture {
    pub keys: Vec<KeyEvent>,
    pub generation: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct ConfirmState {
    pub pattern: lugide_search::SearchPattern,
    pub pattern_raw: String,
    pub replacement: String,
    pub global: bool,
    pub line: usize,
    pub last_line: usize,
    pub search_from: usize,
    pub current: Option<(usize, usize)>,
    pub current_repl: String,
    pub prompt: String,
    pub total: usize,
}

#[derive(Clone, Debug)]
pub struct Editor {
    pub(crate) mode: Mode,
    pub(crate) buffers: Vec<Buffer>,
    pub(crate) windows: Vec<Window>,
    pub(crate) layout: LayoutNode,
    pub(crate) active_window: WindowId,
    pub(crate) next_buffer_id: BufferId,
    pub(crate) next_window_id: WindowId,
    pub(crate) next_terminal_id: TerminalId,
    pub(crate) registers: Registers,
    pub(crate) cwd: PathBuf,
    pub(crate) global_options: Options,
    pub(crate) buffer_default_options: OptionsOverrides,
    pub(crate) window_default_options: OptionsOverrides,
    pub(crate) buffer_options: HashMap<BufferId, HashMap<&'static str, OptionValue>>,
    pub(crate) window_options: HashMap<WindowId, HashMap<&'static str, OptionValue>>,
    pub(crate) search: SearchState,
    pub(crate) cmdline: Option<CommandLine>,
    pub(crate) cmd_history: Vec<String>,
    pub(crate) cmd_history_index: Option<usize>,
    pub(crate) cmd_draft: String,
    pub(crate) cmdline_search_origin: Option<Cursor>,
    pub(crate) cmdline_search_original_pattern: Option<String>,
    pub(crate) cmdline_search_original_suppressed: bool,
    pub(crate) message_history: crate::MessageHistory,
    pub(crate) confirm: Option<ConfirmState>,
    pub(crate) dir_confirm: Option<lugide_fs::FsPlan>,
    pub(crate) input: InputState,
    pub(crate) extension_commands: Vec<ExtensionCommandInfo>,
    pub(crate) events: Vec<EditorEvent>,
    pub(crate) quit_requested: bool,
    pub(crate) last_area: (u16, u16),
    pub(crate) capture: Option<Capture>,
    pub(crate) last_change_keys: Option<Vec<KeyEvent>>,
    pub(crate) replaying: bool,
    pub(crate) pending_block_change: Option<BlockChange>,
    pub(crate) pending_actions: Vec<EditorAction>,
    pub(crate) macros: HashMap<char, Vec<KeyEvent>>,
    pub(crate) recording_macro: Option<char>,
    pub(crate) recording_keys: Vec<KeyEvent>,
    pub(crate) last_macro: Option<char>,
    pub(crate) macro_stack: Vec<char>,
    pub(crate) multicursor: crate::multicursor::MultiCursorState,
    pub(crate) recent_files: Vec<PathBuf>,
    pub(crate) statusline_config: lugide_config::StatuslineConfig,
    pub(crate) ui_config: UiConfig,
    pub(crate) notifications: crate::NotificationCenter,
    pub(crate) floating_terminals: crate::FloatingTerminalManager,
}

impl Editor {
    pub fn new(options: Options, cwd: PathBuf) -> Self {
        let mut editor = Self {
            mode: Mode::Normal,
            buffers: Vec::new(),
            windows: Vec::new(),
            layout: LayoutNode::leaf(1),
            active_window: 1,
            next_buffer_id: 1,
            next_window_id: 1,
            next_terminal_id: 1,
            registers: Registers::default(),
            cwd,
            global_options: options,
            buffer_default_options: OptionsOverrides::default(),
            window_default_options: OptionsOverrides::default(),
            buffer_options: HashMap::new(),
            window_options: HashMap::new(),
            search: SearchState::new(),
            cmdline: None,
            cmd_history: Vec::new(),
            cmd_history_index: None,
            cmd_draft: String::new(),
            cmdline_search_origin: None,
            cmdline_search_original_pattern: None,
            cmdline_search_original_suppressed: false,
            message_history: crate::MessageHistory::default(),
            confirm: None,
            dir_confirm: None,
            input: InputState::default(),
            extension_commands: Vec::new(),
            events: Vec::new(),
            quit_requested: false,
            last_area: (80, 24),
            capture: None,
            last_change_keys: None,
            replaying: false,
            pending_block_change: None,
            pending_actions: Vec::new(),
            macros: HashMap::new(),
            recording_macro: None,
            recording_keys: Vec::new(),
            last_macro: None,
            macro_stack: Vec::new(),
            multicursor: crate::multicursor::MultiCursorState::default(),
            recent_files: Vec::new(),
            statusline_config: lugide_config::StatuslineConfig::default(),
            ui_config: UiConfig::default(),
            notifications: crate::NotificationCenter::new(),
            floating_terminals: crate::FloatingTerminalManager::default(),
        };
        let bid = editor.next_buffer_id;
        editor.next_buffer_id += 1;
        editor.buffers.push(Buffer::new_text(
            bid,
            None,
            String::new(),
            FileFormat::Lf,
            true,
            false,
        ));
        let wid = 1;
        editor.next_window_id = 2;
        editor.windows.push(Window::new(wid, bid));
        editor.layout = LayoutNode::leaf(wid);
        editor
    }

    pub(crate) fn create_text_buffer(
        &mut self,
        path: Option<PathBuf>,
        text: String,
        format: FileFormat,
        eol: bool,
        empty_terminated_line: bool,
    ) -> BufferId {
        let id = self.next_buffer_id;
        self.next_buffer_id += 1;
        self.buffers.push(Buffer::new_text(
            id,
            path,
            text,
            format,
            eol,
            empty_terminated_line,
        ));
        id
    }

    pub(crate) fn open_path_in_new_buffer(&mut self, path: &Path) -> Result<BufferId, String> {
        if path.is_dir() {
            return self.open_directory_in_new_buffer(path, false);
        }
        let normalized = normalize_path(path);
        if let Some(existing) = self
            .buffers
            .iter()
            .find(|b| b.path().is_some_and(|p| normalize_path(p) == normalized))
            .map(Buffer::id)
        {
            self.note_recent(path);
            return Ok(existing);
        }
        match load_file(path) {
            Ok((text, format, eol)) => {
                let empty_terminated = text.is_empty() && eol;
                let id =
                    self.create_text_buffer(Some(normalized), text, format, eol, empty_terminated);
                self.note_recent(path);
                self.emit(EditorEvent::BufferOpened {
                    buffer: id,
                    path: Some(path.to_path_buf()),
                });
                Ok(id)
            }
            Err(err) if err == "ENOENT" => {
                let id = self.create_text_buffer(
                    Some(normalized),
                    String::new(),
                    FileFormat::Lf,
                    true,
                    false,
                );
                self.note_recent(path);
                self.emit(EditorEvent::BufferOpened {
                    buffer: id,
                    path: Some(path.to_path_buf()),
                });
                Ok(id)
            }
            Err(err) => Err(err),
        }
    }

    pub fn open_files(&mut self, paths: &[PathBuf]) {
        if paths.is_empty() {
            return;
        }
        let mut first_done = false;
        let initial_id = self.buffers.first().map(|b| b.id());
        for raw in paths {
            let p = if raw.is_absolute() {
                raw.clone()
            } else {
                self.cwd.join(raw)
            };
            if !first_done && initial_id.is_some() && self.windows.len() == 1 {
                let normalized = normalize_path(&p);
                if p.is_dir() {
                    if let Some(id) = initial_id {
                        if let Ok(buffer) = Buffer::new_directory(id, normalized.clone(), false) {
                            if let Some(buf) = self.buffers.first_mut() {
                                *buf = buffer;
                            }
                            self.emit(EditorEvent::BufferOpened {
                                buffer: id,
                                path: Some(p.clone()),
                            });
                            first_done = true;
                            continue;
                        }
                    }
                }
                match load_file(&p) {
                    Ok((text, format, eol)) => {
                        let empty_terminated = text.is_empty() && eol;
                        if let Some(buf) = self.buffers.first_mut() {
                            *buf = Buffer::new_text(
                                buf.id(),
                                Some(normalized),
                                text,
                                format,
                                eol,
                                empty_terminated,
                            );
                        }
                        if let Some(bid) = initial_id {
                            self.emit(EditorEvent::BufferOpened {
                                buffer: bid,
                                path: Some(p.clone()),
                            });
                        }
                        first_done = true;
                        continue;
                    }
                    Err(err) if err == "ENOENT" => {
                        if let Some(buf) = self.buffers.first_mut() {
                            *buf = Buffer::new_text(
                                buf.id(),
                                Some(normalized),
                                String::new(),
                                FileFormat::Lf,
                                true,
                                false,
                            );
                        }
                        if let Some(bid) = initial_id {
                            self.emit(EditorEvent::BufferOpened {
                                buffer: bid,
                                path: Some(p.clone()),
                            });
                        }
                        first_done = true;
                        continue;
                    }
                    Err(err) => {
                        self.notify(MessageLevel::Error, err);
                        continue;
                    }
                }
            }
            match self.open_path_in_new_buffer(&p) {
                Ok(id) => {
                    if !first_done {
                        if let Some(w) = self.windows.first_mut() {
                            w.buffer = id;
                            w.cursor = Cursor { line: 0, col: 0 };
                            w.top_line = 0;
                            w.left_col = 0;
                        }
                        first_done = true;
                    }
                }
                Err(err) => {
                    self.notify(MessageLevel::Error, err);
                }
            }
        }
        self.clamp_all_cursors();
        for raw in paths {
            let p = if raw.is_absolute() {
                raw.clone()
            } else {
                self.cwd.join(raw)
            };
            if p.is_file() {
                self.note_recent(&p);
            }
        }
    }

    pub(crate) fn emit(&mut self, event: EditorEvent) {
        self.events.push(event);
    }

    pub(crate) fn set_mode(&mut self, mode: Mode) {
        if self.mode != mode {
            let from = self.mode;
            self.mode = mode;
            self.emit(EditorEvent::ModeChanged { from, to: mode });
        }
    }

    pub(crate) fn window_index(&self, id: WindowId) -> Option<usize> {
        self.windows.iter().position(|w| w.id == id)
    }

    pub(crate) fn buffer_index(&self, id: BufferId) -> Option<usize> {
        self.buffers.iter().position(|b| b.id == id)
    }

    pub fn window(&self, id: WindowId) -> Option<&Window> {
        self.windows.iter().find(|w| w.id == id)
    }

    pub(crate) fn window_mut(&mut self, id: WindowId) -> Option<&mut Window> {
        self.windows.iter_mut().find(|w| w.id == id)
    }

    pub fn buffer(&self, id: BufferId) -> Option<&Buffer> {
        self.buffers.iter().find(|b| b.id == id)
    }

    pub(crate) fn buffer_mut(&mut self, id: BufferId) -> Option<&mut Buffer> {
        self.buffers.iter_mut().find(|b| b.id == id)
    }

    pub(crate) fn active_buffer_id(&self) -> BufferId {
        self.window(self.active_window)
            .map(|w| w.buffer)
            .unwrap_or_else(|| self.buffers.first().map(|b| b.id()).unwrap_or(1))
    }

    pub(crate) fn active_cursor(&self) -> Cursor {
        self.window(self.active_window)
            .map(|w| w.cursor)
            .unwrap_or(Cursor { line: 0, col: 0 })
    }

    pub(crate) fn active_buffer(&self) -> &Buffer {
        let bid = self.active_buffer_id();
        self.buffer(bid).unwrap_or_else(|| &self.buffers[0])
    }

    pub(crate) fn active_buffer_mut(&mut self) -> &mut Buffer {
        let bid = self.active_buffer_id();
        let idx = self.buffer_index(bid).unwrap_or(0);
        &mut self.buffers[idx]
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Vec<EditorAction> {
        let mut actions = self.handle_key_internal(key, false);
        actions.append(&mut self.pending_actions);
        actions
    }

    pub(crate) fn handle_key_internal(
        &mut self,
        key: KeyEvent,
        replaying: bool,
    ) -> Vec<EditorAction> {
        // Stop macro recording with a plain `q` in a clean Normal state.
        // The stop key itself is not forwarded to Normal dispatch or recorded.
        if !replaying
            && self.mode == Mode::Normal
            && self.state_clean()
            && self.confirm.is_none()
            && self.recording_macro.is_some()
            && matches!(key.code, KeyCode::Char('q'))
            && key.modifiers == Default::default()
        {
            self.stop_macro_recording();
            return Vec::new();
        }
        if !replaying {
            if let Some(register) = self.recording_macro {
                self.recording_keys.push(key);
                if self.recording_keys.len() > MAX_MACRO_KEYS {
                    self.recording_keys.truncate(MAX_MACRO_KEYS);
                    self.stop_macro_recording();
                    self.notify(
                        MessageLevel::Warning,
                        format!("Macro @{register} reached the {MAX_MACRO_KEYS}-key limit"),
                    );
                }
            }
        }
        let in_repeat_blocked_mode = matches!(self.mode, Mode::CommandLine | Mode::Terminal);
        if !replaying {
            if in_repeat_blocked_mode {
                self.capture = None;
            } else if self.capture.is_none()
                && self.mode == Mode::Normal
                && self.state_clean()
                && self.confirm.is_none()
            {
                let generation = self.active_buffer().edit_serial;
                self.capture = Some(Capture {
                    keys: Vec::new(),
                    generation,
                });
            }
            if let Some(cap) = &mut self.capture {
                cap.keys.push(key);
            }
        }
        let before_cursor = self.active_cursor();
        let before_serial = self.active_buffer().edit_serial;
        let mut actions = self.dispatch_key(key);
        actions.append(&mut self.pending_actions);
        let after_serial = self.active_buffer().edit_serial;
        if after_serial != before_serial {
            let bid = self.active_buffer_id();
            self.emit(EditorEvent::BufferChanged { buffer: bid });
        }
        let after_cursor = self.active_cursor();
        if after_cursor != before_cursor {
            let bid = self.active_buffer_id();
            self.emit(EditorEvent::CursorMoved {
                buffer: bid,
                line: after_cursor.line,
                col: after_cursor.col,
            });
        }
        if !replaying {
            if matches!(self.mode, Mode::CommandLine | Mode::Terminal) {
                self.capture = None;
            } else if self.mode == Mode::Normal && self.state_clean() && self.confirm.is_none() {
                if let Some(cap) = self.capture.take() {
                    if self.active_buffer().edit_serial != cap.generation
                        && !is_dot_repeat_sequence(&cap.keys)
                    {
                        self.last_change_keys = Some(cap.keys);
                    }
                }
            }
        }
        actions
    }

    fn stop_macro_recording(&mut self) {
        let Some(register) = self.recording_macro.take() else {
            return;
        };
        let keys = std::mem::take(&mut self.recording_keys);
        let count = keys.len();
        self.macros.insert(register, keys);
        self.notify(
            MessageLevel::Info,
            format!("Recorded @{register} ({count} keys)"),
        );
    }

    /// Register currently being recorded, for UI feedback.
    pub fn macro_recording(&self) -> Option<char> {
        self.recording_macro
    }

    /// Access recorded macro registers (for tests and configuration inspection).
    pub fn macro_keys(&self, register: char) -> Option<&[KeyEvent]> {
        self.macros
            .get(&register.to_ascii_lowercase())
            .map(Vec::as_slice)
    }

    pub(crate) fn start_macro_recording(&mut self, register: char) {
        if !register.is_ascii_alphabetic() {
            self.notify(
                MessageLevel::Error,
                format!("E354: Invalid register name: '{register}'"),
            );
            return;
        }
        let register = register.to_ascii_lowercase();
        self.recording_macro = Some(register);
        self.recording_keys.clear();
    }

    pub(crate) fn play_macro(
        &mut self,
        register: char,
        count: usize,
        actions: &mut Vec<EditorAction>,
    ) {
        let register = if register == '@' {
            match self.last_macro {
                Some(last) => last,
                None => {
                    self.notify(MessageLevel::Error, "E748: No previously used register");
                    return;
                }
            }
        } else {
            let lower = register.to_ascii_lowercase();
            if !register.is_ascii_alphabetic() {
                self.notify(
                    MessageLevel::Error,
                    format!("E354: Invalid register name: '{register}'"),
                );
                return;
            }
            if !self.macros.contains_key(&lower) {
                self.notify(
                    MessageLevel::Error,
                    format!("E748: No previously used register: {register}"),
                );
                return;
            }
            lower
        };
        if self.macro_stack.contains(&register) {
            self.notify(
                MessageLevel::Error,
                format!("E223: Recursive macro invocation: @{register}"),
            );
            return;
        }
        if self.macro_stack.len() >= MAX_MACRO_DEPTH {
            self.notify(MessageLevel::Error, "E223: Macro recursion limit reached");
            return;
        }
        let Some(keys) = self.macros.get(&register).cloned() else {
            return;
        };
        self.last_macro = Some(register);
        self.macro_stack.push(register);
        // Changes made during one playback form one undo group per buffer.
        let buffer_count = self.buffers.len();
        for buffer in self.buffers.iter_mut().take(buffer_count) {
            buffer.begin_transaction();
        }
        let repeat = count.max(1);
        'replay: for _ in 0..repeat {
            for key in &keys {
                let produced = self.handle_key_internal(*key, true);
                actions.extend(produced);
                if self.quit_requested {
                    break 'replay;
                }
            }
        }
        for idx in (0..buffer_count).rev() {
            if idx < self.buffers.len() {
                self.buffers[idx].end_transaction();
            }
        }
        self.macro_stack.pop();
        self.ensure_cursor_visible(self.active_window);
    }

    fn state_clean(&self) -> bool {
        self.mode == Mode::Normal
            && self.input.pending == Pending::None
            && self.input.operator.is_none()
            && self.input.count.is_none()
            && self.input.register.is_none()
            && self.input.insert.is_none()
            && self.confirm.is_none()
    }

    fn dispatch_key(&mut self, key: KeyEvent) -> Vec<EditorAction> {
        if self.dir_confirm.is_some() {
            return self.handle_dir_confirm_key(key);
        }
        if self.confirm.is_some() {
            return self.handle_confirm_key(key);
        }
        match self.mode {
            Mode::Normal => self.handle_normal_key(key),
            Mode::Insert => self.handle_insert_key(key, false),
            Mode::Replace => self.handle_insert_key(key, true),
            Mode::Visual(kind) => self.handle_visual_key(key, kind),
            Mode::CommandLine => self.handle_cmdline_key(key),
            Mode::Terminal => self.handle_terminal_key(key),
        }
    }

    pub fn handle_paste(&mut self, text: &str) -> Vec<EditorAction> {
        match self.mode {
            Mode::Insert | Mode::Replace => {
                for ch in text.chars() {
                    if ch == '\n' || ch == '\r' {
                        self.insert_newline();
                    } else if ch == '\t' {
                        self.insert_tab();
                    } else {
                        self.insert_char(ch);
                    }
                }
                self.ensure_cursor_visible(self.active_window);
                Vec::new()
            }
            Mode::CommandLine => {
                if let Some(cl) = &mut self.cmdline {
                    insert_text_at_cursor(cl, text.replace(['\n', '\r'], " "));
                }
                Vec::new()
            }
            Mode::Terminal => {
                let Some(id) = self.current_terminal_id() else {
                    return Vec::new();
                };
                vec![EditorAction::TerminalPaste {
                    id,
                    text: text.to_string(),
                }]
            }
            Mode::Normal => {
                if !self.active_buffer().is_text() {
                    return Vec::new();
                }
                let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
                if normalized.is_empty() {
                    return Vec::new();
                }
                let bid = self.active_buffer_id();
                let cursor = self.active_cursor();
                let inserted_len = normalized.chars().count();
                let (offset, ends_with_newline) = {
                    let buf = self.active_buffer();
                    let off = buf.char_offset(cursor.line, cursor.col);
                    let eol = normalized.ends_with('\n');
                    (off, eol)
                };
                if let Some(buf) = self.buffer_mut(bid) {
                    buf.begin_group();
                    buf.edit_range(offset, offset, &normalized);
                    if ends_with_newline && offset + inserted_len >= buf.text.len_chars() {
                        buf.set_eol(true);
                    }
                    buf.end_group();
                }
                let new_cursor = {
                    let buf = self.active_buffer();
                    let end = (offset + inserted_len).min(buf.text.len_chars());
                    let raw = buf.cursor_at_offset(end.saturating_sub(1));
                    buf.clamp_normal(raw)
                };
                if let Some(w) = self.window_mut(self.active_window) {
                    w.cursor = new_cursor;
                    w.desired_col = None;
                }
                self.emit(EditorEvent::BufferChanged { buffer: bid });
                self.ensure_cursor_visible(self.active_window);
                Vec::new()
            }
            Mode::Visual(_) => Vec::new(),
        }
    }

    /// Apply a newly activated persistent configuration's option values.
    ///
    /// Runtime `:setlocal` overrides are cleared so the new configuration is
    /// applied consistently to all existing buffers and windows.
    pub fn apply_config_options(
        &mut self,
        options: Options,
        buffer_defaults: OptionsOverrides,
        window_defaults: OptionsOverrides,
    ) {
        self.global_options = options;
        self.buffer_default_options = buffer_defaults;
        self.window_default_options = window_defaults;
        self.buffer_options.clear();
        self.window_options.clear();
    }

    pub(crate) fn effective_options_map(&self, window_id: WindowId) -> Options {
        let mut opts = self.global_options.clone();
        self.buffer_default_options.apply_to(&mut opts);
        self.window_default_options.apply_to(&mut opts);
        if let Some(w) = self.window(window_id) {
            if let Some(local) = self.buffer_options.get(&w.buffer) {
                for (name, value) in local {
                    let _ = opts.set(name, *value);
                }
            }
            if let Some(local) = self.window_options.get(&window_id) {
                for (name, value) in local {
                    let _ = opts.set(name, *value);
                }
            }
            if self
                .buffer(w.buffer)
                .is_some_and(|b| b.terminal_id().is_some())
            {
                opts.wrap = false;
                opts.number = false;
                opts.relativenumber = false;
                opts.scrolloff = 0;
            } else if self.buffer(w.buffer).is_some_and(|b| b.is_directory()) {
                // Directory columns are rendered one entry per row.
                opts.wrap = false;
            }
        }
        opts
    }

    pub fn effective_options(&self, window: WindowId) -> Options {
        self.effective_options_map(window)
    }

    pub(crate) fn active_options(&self) -> Options {
        self.effective_options_map(self.active_window)
    }

    pub(crate) fn set_option_value(
        &mut self,
        scope: crate::ex_impl::OptionScope,
        name: &str,
        value: OptionValue,
        toggle: Option<bool>,
    ) -> Result<(), String> {
        let canonical =
            canonical_option_name(name).ok_or_else(|| format!("E518: Unknown option: {name}"))?;
        let is_bool = is_boolean_option(canonical).unwrap_or(false);
        let is_global = matches!(
            canonical,
            "ignorecase"
                | "smartcase"
                | "hlsearch"
                | "wrapscan"
                | "showmode"
                | "ruler"
                | "jumpstep"
        );
        let is_window = matches!(
            canonical,
            "number" | "relativenumber" | "wrap" | "scrolloff" | "sidescrolloff"
        );
        let is_buffer = matches!(
            canonical,
            "tabstop" | "shiftwidth" | "expandtab" | "autoindent"
        );
        let current = match scope {
            crate::ex_impl::OptionScope::Global => self
                .global_options
                .get(canonical)
                .ok_or_else(|| format!("E518: Unknown option: {name}"))?,
            crate::ex_impl::OptionScope::Local | crate::ex_impl::OptionScope::Set => self
                .active_options()
                .get(canonical)
                .ok_or_else(|| format!("E518: Unknown option: {name}"))?,
        };
        let new_value = match (current, toggle) {
            (_, Some(t)) => {
                if is_bool {
                    OptionValue::Bool(t)
                } else {
                    return Err(format!("E474: Invalid argument: {name}"));
                }
            }
            (OptionValue::Bool(_), None) => {
                if let Some(b) = value.as_bool() {
                    OptionValue::Bool(b)
                } else {
                    return Err(format!("E474: Invalid value for option '{canonical}'"));
                }
            }
            (OptionValue::Int(_), None) => {
                if let Some(n) = value.as_int() {
                    OptionValue::Int(n)
                } else {
                    return Err(format!("E474: Invalid value for option '{canonical}'"));
                }
            }
        };
        if is_bool && new_value.as_bool().is_none() {
            return Err(format!("E474: Invalid value for option '{canonical}'"));
        }
        if !is_bool && new_value.as_int().is_none() {
            return Err(format!("E474: Invalid value for option '{canonical}'"));
        }
        match scope {
            crate::ex_impl::OptionScope::Global => {
                self.global_options
                    .set(canonical, new_value)
                    .map_err(|e| e.to_string())?;
            }
            crate::ex_impl::OptionScope::Local => {
                if is_global {
                    self.global_options
                        .set(canonical, new_value)
                        .map_err(|e| e.to_string())?;
                } else if is_window {
                    let wid = self.active_window;
                    self.window_options
                        .entry(wid)
                        .or_default()
                        .insert(canonical, new_value);
                } else if is_buffer {
                    let bid = self.active_buffer_id();
                    self.buffer_options
                        .entry(bid)
                        .or_default()
                        .insert(canonical, new_value);
                } else {
                    self.global_options
                        .set(canonical, new_value)
                        .map_err(|e| e.to_string())?;
                }
            }
            crate::ex_impl::OptionScope::Set => {
                if is_global {
                    self.global_options
                        .set(canonical, new_value)
                        .map_err(|e| e.to_string())?;
                } else {
                    self.global_options
                        .set(canonical, new_value)
                        .map_err(|e| e.to_string())?;
                    if is_window {
                        let wid = self.active_window;
                        self.window_options
                            .entry(wid)
                            .or_default()
                            .insert(canonical, new_value);
                    } else if is_buffer {
                        let bid = self.active_buffer_id();
                        self.buffer_options
                            .entry(bid)
                            .or_default()
                            .insert(canonical, new_value);
                    }
                }
                if canonical == "hlsearch" {
                    if let Some(true) = new_value.as_bool() {
                        self.search.suppressed = false;
                    }
                }
            }
        }
        Ok(())
    }

    pub(crate) fn ensure_cursor_visible(&mut self, window_id: WindowId) {
        let Some(widx) = self.window_index(window_id) else {
            return;
        };
        let buffer_id = self.windows[widx].buffer;
        let is_terminal = self
            .buffer(buffer_id)
            .is_some_and(|b| b.terminal_id().is_some());
        if is_terminal {
            return;
        }
        let opts = self.effective_options_map(window_id);
        let height = self.windows[widx].view_height.max(1);
        let width = self.windows[widx].view_width.max(1);
        let raw_cursor = self.windows[widx].cursor;
        let current_top = self.windows[widx].top_line;
        let current_left = self.windows[widx].left_col;
        let insert = matches!(self.mode, Mode::Insert | Mode::Replace);
        let Some(buffer) = self.buffer(buffer_id) else {
            return;
        };
        let mut cursor = if insert {
            buffer.clamp_insert(raw_cursor)
        } else {
            buffer.clamp_normal(raw_cursor)
        };
        let folds = opts.foldenable;
        if folds {
            if let Some(fold) = buffer.hidden_fold_covering(cursor.line) {
                cursor.line = fold.start_line;
                cursor.col = 0;
            }
        }
        let line_count = buffer.line_count().max(1);
        let gutter = if opts.number || opts.relativenumber {
            digits_for_count(line_count) + 1
        } else {
            0
        };
        let text_width = width.saturating_sub(gutter).max(1);
        let wrap_width = text_width;
        let tabstop = opts.tabstop.max(1);
        let cursor_display_col = cursor_display_column(buffer, cursor, tabstop);
        let subrow = if opts.wrap && buffer.is_text() {
            let line = buffer.line(cursor.line).unwrap_or_default();
            crate::wrap_nav::cursor_cell(&line, cursor.col, wrap_width, tabstop).0
        } else {
            0
        };
        let mut top = current_top.min(line_count.saturating_sub(1));
        top = buffer.snap_to_visible_line(top, folds);
        if top > cursor.line {
            top = cursor.line;
        }
        let scrolloff = opts.scrolloff.min(height.saturating_sub(1) / 2);
        let mut guard = 0usize;
        let max_guard = line_count.saturating_mul(4).saturating_add(32);
        loop {
            guard += 1;
            if guard > max_guard {
                break;
            }
            if top > cursor.line {
                top = cursor.line;
            }
            let mut rows_before = 0usize;
            let mut line = top;
            let mut reached = line == cursor.line;
            let mut inner_guard = 0usize;
            while line < cursor.line {
                rows_before = rows_before.saturating_add(buffer_display_rows(
                    buffer, line, opts.wrap, wrap_width, tabstop, folds,
                ));
                let Some(next) = buffer.next_visible_line(line, folds) else {
                    break;
                };
                if next <= line {
                    break;
                }
                line = next;
                inner_guard += 1;
                if inner_guard > line_count.saturating_add(2) {
                    break;
                }
                if line == cursor.line {
                    reached = true;
                    break;
                }
            }
            if !reached && top != cursor.line {
                top = buffer.snap_to_visible_line(cursor.line, folds);
                continue;
            }
            let cursor_row = rows_before.saturating_add(subrow);
            if cursor_row < scrolloff && top > 0 {
                if let Some(prev) = buffer.previous_visible_line(top, folds) {
                    if prev < top {
                        top = prev;
                        continue;
                    }
                }
            }
            if cursor_row + scrolloff >= height && top < cursor.line {
                if let Some(next) = buffer.next_visible_line(top, folds) {
                    if next <= cursor.line && next > top {
                        top = next;
                        continue;
                    }
                }
            }
            if cursor_row >= height && top < cursor.line {
                if let Some(next) = buffer.next_visible_line(top, folds) {
                    if next <= cursor.line && next > top {
                        top = next;
                        continue;
                    }
                }
            }
            break;
        }
        let left = if opts.wrap {
            0
        } else {
            let mut left = current_left;
            let side_margin = opts.sidescrolloff.min(text_width.saturating_sub(1) / 2);
            if cursor_display_col < left.saturating_add(side_margin) {
                left = cursor_display_col.saturating_sub(side_margin);
            }
            if cursor_display_col.saturating_add(side_margin) >= left.saturating_add(text_width) {
                left = cursor_display_col
                    .saturating_add(side_margin)
                    .saturating_add(1)
                    .saturating_sub(text_width);
            }
            left
        };
        let w = &mut self.windows[widx];
        w.top_line = top;
        w.left_col = left;
        w.cursor = cursor;
    }

    pub fn set_view_sizes(&mut self, sizes: &[(WindowId, u16, u16)]) {
        for (wid, w, h) in sizes {
            if let Some(win) = self.window_mut(*wid) {
                win.view_width = (*w as usize).max(1);
                win.view_height = (*h as usize).max(1);
            }
        }
        let ids: Vec<WindowId> = self.windows.iter().map(|w| w.id).collect();
        for id in ids {
            self.ensure_cursor_visible(id);
        }
    }

    pub fn set_window_scroll(&mut self, window: WindowId, top_line: usize, left_col: usize) {
        let max_line = self
            .window(window)
            .and_then(|w| {
                self.buffer(w.buffer)
                    .map(|b| b.line_count().saturating_sub(1))
            })
            .unwrap_or(0);
        let folds_enabled = self.effective_options_map(window).foldenable;
        let top_line = self
            .window(window)
            .and_then(|win| self.buffer(win.buffer))
            .map(|buffer| buffer.snap_to_visible_line(top_line.min(max_line), folds_enabled))
            .unwrap_or_else(|| top_line.min(max_line));
        if let Some(win) = self.window_mut(window) {
            win.top_line = top_line;
            win.left_col = left_col;
        }
    }

    pub fn note_screen_size(&mut self, width: u16, height: u16) {
        self.last_area = (width.max(1), height.max(1));
    }

    pub fn layout(&self, width: u16, height: u16) -> Vec<WindowRect> {
        let mut out = Vec::new();
        let area = WindowRect {
            window: 0,
            x: 0,
            y: 0,
            width: width.max(1),
            height: height.max(1),
        };
        self.layout.place(area, &mut out);
        out
    }

    pub(crate) fn split_current_window(
        &mut self,
        dir: SplitDir,
        buffer: Option<BufferId>,
    ) -> WindowId {
        let mut current = self.active_window;
        if !self.layout.contains(current) || self.window(current).is_none() {
            let mut leaves = Vec::new();
            self.layout.leaves(&mut leaves);
            if let Some(found) = leaves.into_iter().find(|id| self.window(*id).is_some()) {
                current = found;
                self.active_window = found;
            } else if let Some(first) = self.windows.first().map(|w| w.id) {
                current = first;
                self.active_window = first;
                self.layout = LayoutNode::leaf(first);
            } else {
                return current;
            }
        }
        let new_id = self.next_window_id;
        if !self.layout.split_leaf(current, new_id, dir, true) {
            return current;
        }
        self.next_window_id += 1;
        let bid = buffer.unwrap_or_else(|| self.active_buffer_id());
        self.windows.push(Window::new(new_id, bid));
        self.active_window = new_id;
        self.ensure_cursor_visible(new_id);
        new_id
    }

    pub(crate) fn focus_window(&mut self, id: WindowId) {
        if self.window(id).is_some() && self.layout.contains(id) {
            self.active_window = id;
            self.input.visual_anchor = None;
            self.input.pending = Pending::None;
            self.input.operator = None;
            self.input.count = None;
            self.input.register = None;
            self.ensure_cursor_visible(id);
        }
    }

    /// Exchange the active window's geometric slot with the next layout leaf.
    /// The layout tree keeps the same shape; subsequent directional navigation
    /// must follow the new geometry.
    pub(crate) fn swap_active_with_next_window(&mut self) {
        let mut order = Vec::new();
        self.layout.leaves(&mut order);
        if order.len() < 2 {
            return;
        }
        let Some(pos) = order.iter().position(|w| *w == self.active_window) else {
            return;
        };
        let next = order[(pos + 1) % order.len()];
        if self.layout.swap_leaves(self.active_window, next) {
            self.input.visual_anchor = None;
            self.input.pending = Pending::None;
            self.input.operator = None;
            self.input.count = None;
            self.input.register = None;
            self.ensure_cursor_visible(self.active_window);
        }
    }

    pub(crate) fn focus_next_window(&mut self) {
        let mut order = Vec::new();
        self.layout.leaves(&mut order);
        if order.len() < 2 {
            return;
        }
        if let Some(pos) = order.iter().position(|w| *w == self.active_window) {
            let next = order[(pos + 1) % order.len()];
            self.focus_window(next);
        }
    }

    pub(crate) fn focus_direction(&mut self, dir: SplitDir, forward: bool) {
        let (w, h) = self.last_area;
        let all_rects = self.layout(w, h.saturating_sub(1).max(1));
        let rects: Vec<WindowRect> = all_rects
            .into_iter()
            .filter(|r| self.window(r.window).is_some())
            .collect();
        if rects.is_empty() {
            return;
        }
        let Some(active_rect) = rects
            .iter()
            .find(|r| r.window == self.active_window)
            .copied()
        else {
            if let Some(first) = rects.first() {
                self.focus_window(first.window);
            }
            return;
        };
        let cursor_screen = self.window(self.active_window).map(|win| {
            let row = win.cursor.line.saturating_sub(win.top_line);
            let col = win.cursor.col.saturating_sub(win.left_col);
            (
                active_rect
                    .x
                    .saturating_add(col.min(active_rect.width.saturating_sub(1) as usize) as u16),
                active_rect
                    .y
                    .saturating_add(row.min(active_rect.height.saturating_sub(1) as usize) as u16),
            )
        });
        let target = spatial_neighbor(&rects, self.active_window, dir, forward, cursor_screen);
        if let Some(id) = target {
            self.focus_window(id);
        }
    }

    pub(crate) fn close_window_actions(
        &mut self,
        id: WindowId,
        force: bool,
    ) -> Result<Vec<EditorAction>, String> {
        if self.windows.len() <= 1 {
            return Err("E444: Cannot close last window".to_string());
        }
        let Some(widx) = self.window_index(id) else {
            return Ok(Vec::new());
        };
        let buffer_id = self.windows[widx].buffer;
        let modified = self
            .buffer(buffer_id)
            .map(|b| b.is_modified())
            .unwrap_or(false);
        let is_terminal = self
            .buffer(buffer_id)
            .is_some_and(|b| b.terminal_id().is_some());
        if modified && !force && !is_terminal {
            let other_window_shows = self
                .windows
                .iter()
                .any(|w| w.id != id && w.buffer == buffer_id);
            if !other_window_shows {
                return Err("E37: No write since last change (add ! to override)".to_string());
            }
        }
        let mut actions = Vec::new();
        let was_active = self.active_window == id;
        self.windows.remove(widx);
        self.window_options.remove(&id);
        self.layout.remove_leaf(id);
        if was_active {
            let mut order = Vec::new();
            self.layout.leaves(&mut order);
            if let Some(next) = order
                .into_iter()
                .rev()
                .find(|id| self.window(*id).is_some())
            {
                self.active_window = next;
            }
        }
        let still_shown = self.windows.iter().any(|w| w.buffer == buffer_id);
        if is_terminal && !still_shown {
            if let Some(tid) = self.buffer(buffer_id).and_then(|b| b.terminal_id()) {
                actions.push(EditorAction::CloseTerminal(tid));
            }
            self.buffers.retain(|b| b.id() != buffer_id);
            self.buffer_options.remove(&buffer_id);
            self.emit(EditorEvent::BufferClosed { buffer: buffer_id });
        }
        if was_active {
            self.ensure_cursor_visible(self.active_window);
        }
        Ok(actions)
    }

    pub(crate) fn terminal_ids(&self) -> Vec<TerminalId> {
        let mut ids: Vec<TerminalId> = self
            .buffers
            .iter()
            .filter_map(|b| b.terminal_id())
            .collect();
        for inst in self.floating_terminals.all() {
            if !ids.contains(&inst.terminal_id) {
                ids.push(inst.terminal_id);
            }
        }
        ids
    }

    pub(crate) fn current_terminal_id(&self) -> Option<TerminalId> {
        if let Some(id) = self.active_floating_terminal_id() {
            return Some(id);
        }
        self.active_buffer().terminal_id()
    }

    pub(crate) fn request_quit(&mut self, force: bool, all: bool) -> Vec<EditorAction> {
        if all || self.windows.len() <= 1 {
            if !force {
                let modified: Vec<String> = self
                    .buffers
                    .iter()
                    .filter(|b| b.is_modified())
                    .map(|b| b.display_name())
                    .collect();
                if !modified.is_empty() {
                    self.notify(
                        MessageLevel::Error,
                        "E37: No write since last change (add ! to override)",
                    );
                    return Vec::new();
                }
            }
            let mut actions = Vec::new();
            for tid in self.terminal_ids() {
                actions.push(EditorAction::CloseTerminal(tid));
            }
            self.quit_requested = true;
            actions.push(EditorAction::Quit);
            actions
        } else {
            let wid = self.active_window;
            match self.close_window_actions(wid, force) {
                Ok(actions) => actions,
                Err(err) => {
                    self.notify(MessageLevel::Error, err);
                    Vec::new()
                }
            }
        }
    }

    pub(crate) fn active_buffer_info(&self) -> ExtensionBufferInfo {
        let w = self.window(self.active_window);
        let (line, col) = w
            .map(|w| (w.cursor.line + 1, w.cursor.col + 1))
            .unwrap_or((1, 1));
        ExtensionBufferInfo {
            id: self.active_buffer_id(),
            path: self.active_buffer().path().map(|p| p.display().to_string()),
            modified: self.active_buffer().is_modified(),
            line_count: self.active_buffer().line_count(),
            cursor_line: line,
            cursor_col: col,
            mode: crate::mode_slug(self.mode).to_string(),
        }
    }

    pub(crate) fn clamp_all_cursors(&mut self) {
        for i in 0..self.windows.len() {
            let bid = self.windows[i].buffer;
            let Some(buf) = self.buffer(bid) else {
                continue;
            };
            let c = if matches!(self.mode, Mode::Insert | Mode::Replace) {
                buf.clamp_insert(self.windows[i].cursor)
            } else {
                buf.clamp_normal(self.windows[i].cursor)
            };
            self.windows[i].cursor = c;
            let wid = self.windows[i].id;
            self.ensure_cursor_visible(wid);
        }
    }
}

fn buffer_display_rows(
    buffer: &Buffer,
    line: usize,
    wrap: bool,
    wrap_width: usize,
    tabstop: usize,
    folds_enabled: bool,
) -> usize {
    if folds_enabled && buffer.closed_fold_at(line).is_some() {
        let header_rows = if wrap {
            let text = buffer.line(line).unwrap_or_default();
            crate::wrap_nav::line_visual_rows(&text, wrap_width.max(1), tabstop).max(1)
        } else {
            1
        };
        return header_rows.saturating_add(1);
    }
    if wrap {
        let text = buffer.line(line).unwrap_or_default();
        crate::wrap_nav::line_visual_rows(&text, wrap_width.max(1), tabstop).max(1)
    } else {
        1
    }
}

pub(crate) fn digits_for_count(n: usize) -> usize {
    let mut n = n.max(1);
    let mut d = 1;
    while n >= 10 {
        n /= 10;
        d += 1;
    }
    d
}

pub(crate) fn cursor_display_column(buffer: &Buffer, cursor: Cursor, tabstop: usize) -> usize {
    let chars = buffer.line_chars(cursor.line);
    let mut col = 0usize;
    let ts = tabstop.max(1);
    for (i, ch) in chars.iter().enumerate() {
        if i >= cursor.col {
            break;
        }
        if *ch == '\t' {
            col += ts - (col % ts);
        } else {
            col += unicode_width::UnicodeWidthChar::width(*ch).unwrap_or(0);
        }
    }
    col
}

pub(crate) fn insert_text_at_cursor(cl: &mut CommandLine, text: String) {
    let byte_idx = char_to_byte(&cl.text, cl.cursor);
    cl.text.insert_str(byte_idx, &text);
    cl.cursor += text.chars().count();
}

pub(crate) fn char_to_byte(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(i, _)| i)
        .unwrap_or(s.len())
}

pub(crate) const MAX_MACRO_KEYS: usize = 10_000;
pub(crate) const MAX_MACRO_DEPTH: usize = 32;

fn is_dot_repeat_sequence(keys: &[KeyEvent]) -> bool {
    let mut idx = 0;
    while idx < keys.len() {
        match &keys[idx].code {
            KeyCode::Char(c) if c.is_ascii_digit() && !(idx == 0 && *c == '0') => idx += 1,
            KeyCode::Char('.') if idx == keys.len() - 1 => return true,
            _ => return false,
        }
    }
    false
}

/// Deterministic geometry-based directional neighbor selection.
///
/// Only candidates strictly in the requested direction are considered. Candidates
/// with positive orthogonal overlap win over non-overlapping ones; within each
/// group we prefer the nearest facing edge, then larger overlap, then the
/// smallest offset from the active cursor's orthogonal screen coordinate, then
/// center distance, with layout order as the stable final tie-breaker.
pub(crate) fn spatial_neighbor(
    rects: &[WindowRect],
    active: WindowId,
    dir: SplitDir,
    forward: bool,
    cursor_screen: Option<(u16, u16)>,
) -> Option<WindowId> {
    let active_rect = rects.iter().find(|r| r.window == active)?;
    let ax = active_rect.x as i32;
    let ay = active_rect.y as i32;
    let aw = active_rect.width as i32;
    let ah = active_rect.height as i32;
    let aright = ax + aw;
    let abottom = ay + ah;

    type SpatialKey = (u8, i32, i32, i32, i32, usize);
    let mut best: Option<(WindowId, SpatialKey)> = None;
    for (order, r) in rects.iter().enumerate() {
        if r.window == active {
            continue;
        }
        let rx = r.x as i32;
        let ry = r.y as i32;
        let rw = r.width as i32;
        let rh = r.height as i32;
        let rright = rx + rw;
        let rbottom = ry + rh;
        let (directional, gap, overlap, cursor_offset) = match (dir, forward) {
            (SplitDir::Vertical, true) => {
                if rx < aright {
                    continue;
                }
                let overlap = overlap_len(ay, abottom, ry, rbottom);
                let cursor_offset =
                    cursor_orthogonal_offset(cursor_screen.map(|c| c.1), ry, rbottom);
                (true, rx - aright, overlap, cursor_offset)
            }
            (SplitDir::Vertical, false) => {
                if rright > ax {
                    continue;
                }
                let overlap = overlap_len(ay, abottom, ry, rbottom);
                let cursor_offset =
                    cursor_orthogonal_offset(cursor_screen.map(|c| c.1), ry, rbottom);
                (true, ax - rright, overlap, cursor_offset)
            }
            (SplitDir::Horizontal, true) => {
                if ry < abottom {
                    continue;
                }
                let overlap = overlap_len(ax, aright, rx, rright);
                let cursor_offset =
                    cursor_orthogonal_offset(cursor_screen.map(|c| c.0), rx, rright);
                (true, ry - abottom, overlap, cursor_offset)
            }
            (SplitDir::Horizontal, false) => {
                if rbottom > ay {
                    continue;
                }
                let overlap = overlap_len(ax, aright, rx, rright);
                let cursor_offset =
                    cursor_orthogonal_offset(cursor_screen.map(|c| c.0), rx, rright);
                (true, ay - rbottom, overlap, cursor_offset)
            }
        };
        if !directional {
            continue;
        }
        let phase = if overlap > 0 { 0u8 } else { 1u8 };
        let orth_center = if matches!(dir, SplitDir::Vertical) {
            ((ay * 2 + ah) - (ry * 2 + rh)).abs()
        } else {
            ((ax * 2 + aw) - (rx * 2 + rw)).abs()
        };
        let key = (phase, gap, -overlap, cursor_offset, orth_center, order);
        if best.as_ref().is_none_or(|(_, best_key)| key < *best_key) {
            best = Some((r.window, key));
        }
    }
    best.map(|(id, _)| id)
}

fn overlap_len(a_start: i32, a_end: i32, b_start: i32, b_end: i32) -> i32 {
    (a_end.min(b_end) - a_start.max(b_start)).max(0)
}

fn cursor_orthogonal_offset(cursor: Option<u16>, cand_start: i32, cand_end: i32) -> i32 {
    let Some(cursor) = cursor else {
        return 0;
    };
    let c = cursor as i32;
    if c < cand_start {
        cand_start - c
    } else if c >= cand_end {
        c - cand_end + 1
    } else {
        0
    }
}

#[cfg(test)]
mod spatial_tests {
    use super::*;

    fn rect(window: WindowId, x: u16, y: u16, width: u16, height: u16) -> WindowRect {
        WindowRect {
            window,
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn direction_navigation_is_geometric_and_never_diagonal() {
        // T-shape: top row A | B, bottom full-width C.
        let rects = vec![
            rect(1, 0, 0, 49, 19),
            rect(2, 50, 0, 50, 19),
            rect(3, 0, 20, 100, 19),
        ];
        assert_eq!(
            spatial_neighbor(&rects, 1, SplitDir::Vertical, true, None),
            Some(2)
        );
        assert_eq!(
            spatial_neighbor(&rects, 2, SplitDir::Vertical, false, None),
            Some(1)
        );
        assert_eq!(
            spatial_neighbor(&rects, 1, SplitDir::Horizontal, true, None),
            Some(3)
        );
        assert_eq!(
            spatial_neighbor(&rects, 2, SplitDir::Horizontal, true, None),
            Some(3)
        );
        // C spans the whole width: neither left nor right pane is to its left/right.
        assert_eq!(
            spatial_neighbor(&rects, 3, SplitDir::Vertical, false, None),
            None
        );
        assert_eq!(
            spatial_neighbor(&rects, 3, SplitDir::Vertical, true, None),
            None
        );
        assert_eq!(
            spatial_neighbor(&rects, 1, SplitDir::Vertical, false, None),
            None
        );
        assert_eq!(
            spatial_neighbor(&rects, 1, SplitDir::Horizontal, false, None),
            None
        );
    }

    #[test]
    fn unequal_quadrants_prefer_overlap_then_axis_gap_then_offset() {
        let rects = vec![
            rect(1, 0, 0, 30, 12),
            rect(2, 31, 0, 69, 12),
            rect(3, 0, 13, 30, 17),
            rect(4, 31, 13, 69, 17),
        ];
        assert_eq!(
            spatial_neighbor(&rects, 1, SplitDir::Horizontal, true, None),
            Some(3)
        );
        assert_eq!(
            spatial_neighbor(&rects, 2, SplitDir::Horizontal, true, None),
            Some(4)
        );
        assert_eq!(
            spatial_neighbor(&rects, 3, SplitDir::Horizontal, false, None),
            Some(1)
        );
        assert_eq!(
            spatial_neighbor(&rects, 1, SplitDir::Vertical, true, None),
            Some(2)
        );
        assert_eq!(
            spatial_neighbor(&rects, 4, SplitDir::Vertical, false, None),
            Some(3)
        );
        // Partial vertical overlap still picks the nearest overlapping candidate.
        let partial = vec![
            rect(1, 0, 0, 20, 10),
            rect(2, 21, 0, 20, 5),
            rect(3, 21, 6, 20, 4),
            rect(4, 42, 0, 20, 10),
        ];
        assert_eq!(
            spatial_neighbor(&partial, 1, SplitDir::Vertical, true, None),
            Some(2)
        );
    }

    #[test]
    fn full_height_pane_uses_cursor_row_for_right_split_tiebreak() {
        let rects = vec![
            rect(1, 0, 0, 49, 40),
            rect(2, 50, 0, 50, 19),
            rect(3, 50, 21, 50, 19),
        ];
        assert_eq!(
            spatial_neighbor(&rects, 1, SplitDir::Vertical, true, Some((10, 2))),
            Some(2)
        );
        assert_eq!(
            spatial_neighbor(&rects, 1, SplitDir::Vertical, true, Some((10, 30))),
            Some(3)
        );
        let equal = vec![
            rect(10, 0, 0, 20, 20),
            rect(20, 21, 0, 20, 9),
            rect(30, 21, 11, 20, 9),
        ];
        assert_eq!(
            spatial_neighbor(&equal, 10, SplitDir::Vertical, true, None),
            Some(20)
        );
        assert_eq!(
            spatial_neighbor(&equal, 10, SplitDir::Vertical, true, None),
            Some(20)
        );
    }

    #[test]
    fn no_overlap_fallback_uses_predictable_distance_and_never_crosses_direction() {
        let rects = vec![rect(1, 0, 20, 20, 10), rect(2, 21, 0, 20, 10)];
        assert_eq!(
            spatial_neighbor(&rects, 2, SplitDir::Vertical, false, None),
            Some(1)
        );
        assert_eq!(
            spatial_neighbor(&rects, 2, SplitDir::Vertical, true, None),
            None
        );
        assert_eq!(
            spatial_neighbor(&rects, 2, SplitDir::Horizontal, true, None),
            Some(1)
        );
        assert_eq!(
            spatial_neighbor(&rects, 1, SplitDir::Horizontal, false, None),
            Some(2)
        );
        assert_eq!(
            spatial_neighbor(&rects, 1, SplitDir::Horizontal, true, None),
            None
        );
    }
}
