use crate::editor::{Editor, Pending};
use crate::{
    Buffer, BufferId, CommandLine, Cursor, EditorAction, EditorEvent, ExtensionActionRequest,
    ExtensionBufferInfo, ExtensionCommandInfo, ExtensionTextEdit, MessageLevel, Mode,
    NotificationClass, TerminalId, Window, WindowId,
};
use lugide_config::OptionValue;
use std::path::{Path, PathBuf};

impl Editor {
    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn input_count_for_test(&self) -> Option<usize> {
        self.input.count
    }

    pub fn current_window(&self) -> &Window {
        self.window(self.active_window)
            .unwrap_or_else(|| &self.windows[0])
    }

    pub fn active_window_id(&self) -> WindowId {
        self.active_window
    }

    pub fn windows(&self) -> &[Window] {
        &self.windows
    }

    pub fn current_buffer(&self) -> &Buffer {
        self.active_buffer()
    }

    pub fn buffers(&self) -> &[Buffer] {
        &self.buffers
    }

    pub fn cmdline(&self) -> Option<&CommandLine> {
        self.cmdline.as_ref()
    }

    pub fn message_history(&self) -> &crate::MessageHistory {
        &self.message_history
    }

    pub fn search_pattern(&self) -> Option<&str> {
        self.search.pattern.as_deref()
    }

    pub fn should_quit(&self) -> bool {
        self.quit_requested
    }

    pub fn drain_events(&mut self) -> Vec<EditorEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn cwd(&self) -> &Path {
        &self.cwd
    }

    pub fn search_options(&self) -> lugide_search::SearchOptions {
        let options = self.active_options();
        lugide_search::SearchOptions {
            ignorecase: options.ignorecase,
            smartcase: options.smartcase,
            wrapscan: options.wrapscan,
        }
    }

    pub fn recent_files(&self) -> &[PathBuf] {
        &self.recent_files
    }

    pub(crate) fn note_recent(&mut self, path: &Path) {
        let normalized = crate::buffer::normalize_path(path);
        self.recent_files
            .retain(|existing| crate::buffer::normalize_path(existing) != normalized);
        self.recent_files.insert(0, path.to_path_buf());
        if self.recent_files.len() > 100 {
            self.recent_files.truncate(100);
        }
    }

    /// Open a file or directory in the active window (used by the native finder).
    pub fn open_path(&mut self, path: &Path) -> Result<(), String> {
        let resolved = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.cwd.join(path)
        };
        if self.active_buffer().is_directory() && self.active_buffer().is_modified() {
            return Err(
                "E37: No write since last change before leaving directory buffer (use :w to apply or :e! to discard)"
                    .to_string(),
            );
        }
        if resolved.is_dir() {
            self.open_directory_in_current(&resolved, false)?;
            return Ok(());
        }
        let normalized = crate::buffer::normalize_path(&resolved);
        if let Some(existing) = self
            .buffers
            .iter()
            .find(|b| {
                !b.is_directory()
                    && b.path()
                        .is_some_and(|p| crate::buffer::normalize_path(p) == normalized)
            })
            .map(Buffer::id)
        {
            self.switch_to_buffer(existing);
            self.note_recent(&resolved);
            return Ok(());
        }
        let id = self.open_path_in_new_buffer(&resolved)?;
        self.switch_to_buffer(id);
        self.note_recent(&resolved);
        Ok(())
    }

    /// Open a file or directory in the active window and place the cursor at
    /// the given zero-based line and column. Used by grep-style finder results.
    pub fn open_path_at(&mut self, path: &Path, line: usize, column: usize) -> Result<(), String> {
        self.open_path(path)?;
        self.jump_active_cursor(line, column);
        Ok(())
    }

    /// Focus an existing buffer and place the cursor at a zero-based location.
    pub fn focus_buffer_at(
        &mut self,
        id: BufferId,
        line: usize,
        column: usize,
    ) -> Result<(), String> {
        if self.buffer(id).is_none() {
            return Err("buffer no longer exists".to_string());
        }
        let switched = self.switch_to_buffer(id);
        if !switched {
            return Err("cannot leave the current buffer".to_string());
        }
        if self.active_buffer_id() != id {
            return Err("focus was refused by the current buffer".to_string());
        }
        self.jump_active_cursor(line, column);
        Ok(())
    }

    fn jump_active_cursor(&mut self, line: usize, column: usize) {
        let buffer_id = self.active_buffer_id();
        let Some(buffer) = self.buffer(buffer_id) else {
            return;
        };
        let line_count = buffer.line_count();
        if line_count == 0 {
            return;
        }
        let line = line.min(line_count.saturating_sub(1));
        let max_col = buffer.line(line).map(|l| l.chars().count()).unwrap_or(0);
        let column = column.min(max_col);
        let window_id = self.active_window;
        if let Some(window) = self.window_mut(window_id) {
            window.cursor = Cursor { line, col: column };
            window.top_line = line.saturating_sub(2);
            window.left_col = 0;
            window.desired_col = None;
        }
        self.visual_anchor_none();
        self.ensure_cursor_visible(window_id);
    }

    fn visual_anchor_none(&mut self) {
        self.input.visual_anchor = None;
    }

    /// Focus an existing buffer by id (used by the buffer finder).
    pub fn focus_buffer(&mut self, id: BufferId) -> bool {
        if self.buffer(id).is_none() {
            return false;
        }
        if !self.switch_to_buffer(id) {
            // The switch was refused (for example an unsaved directory
            // buffer); the editor already reported the reason.
            return true;
        }
        if let Some(path) = self.active_buffer().path().map(Path::to_path_buf) {
            if !self.active_buffer().is_directory() {
                self.note_recent(&path);
            }
        }
        true
    }

    /// True when native modal input is waiting for a continuation key.
    pub fn has_native_prefix(&self) -> bool {
        self.input.pending != Pending::None
            || self.input.operator.is_some()
            || self.input.count.is_some()
            || self.input.register.is_some()
    }

    /// Abandon a native modal prefix when a configured mapping takes over.
    pub fn clear_native_prefix(&mut self) {
        self.input.pending = Pending::None;
        self.input.operator = None;
        self.input.count = None;
        self.input.register = None;
    }

    /// True when a native editor sequence (operator, text object, g/z/Ctrl-w,
    /// register or parameter prompt) is awaiting another key.
    pub fn has_active_native_sequence(&self) -> bool {
        self.input.pending != Pending::None
            || self.input.operator.is_some()
            || self.input.register.is_some()
            || self.input.count.is_some()
    }

    /// Remove the most recent native prefix layer (used by Which-Key Backspace).
    /// Returns true when a prefix was consumed.
    pub fn rewind_native_prefix(&mut self) -> bool {
        if self.input.pending != Pending::None {
            self.input.pending = Pending::None;
            return true;
        }
        if self.input.operator.is_some() {
            self.input.operator = None;
            self.input.count = None;
            self.input.register = None;
            return true;
        }
        if self.input.register.is_some() {
            self.input.register = None;
            return true;
        }
        if self.input.count.is_some() {
            self.input.count = None;
            return true;
        }
        false
    }

    pub fn notify(&mut self, level: MessageLevel, text: impl Into<String>) {
        self.notify_with_class(NotificationClass::UserFacing, level, text);
    }

    /// Emit a structured event. Only `UserFacing` events create toasts and
    /// appear in the user-facing message log; UI transitions and diagnostics
    /// are retained for debugging without interrupting the user.
    pub fn notify_with_class(
        &mut self,
        class: NotificationClass,
        level: MessageLevel,
        text: impl Into<String>,
    ) {
        let text = text.into();
        self.message_history.push_class(class, level, text.clone());
        if class == NotificationClass::UserFacing {
            let config = self.ui_config.notifications.clone();
            self.notifications
                .push_class(class, level, text, &config, std::time::Instant::now());
        }
    }

    pub fn log_ui_transition(&mut self, level: MessageLevel, text: impl Into<String>) {
        self.notify_with_class(NotificationClass::UiTransition, level, text);
    }

    pub fn log_diagnostic(&mut self, level: MessageLevel, text: impl Into<String>) {
        self.notify_with_class(NotificationClass::InternalDiagnostic, level, text);
    }

    /// Handle terminal process termination. Floating terminal panels are closed
    /// and cleaned up for every exit status (including 0), their buffer/PTY
    /// references are removed, and editor focus returns to the previous window.
    pub fn on_terminal_exit(&mut self, id: TerminalId, status: Option<i32>) -> Vec<EditorAction> {
        self.handle_terminal_exit(id, status, true)
    }

    /// Cleanup after the host failed to launch a terminal. The caller already
    /// reports the real spawn error, so no misleading exit notification is
    /// emitted.
    pub fn on_terminal_launch_failure(&mut self, id: TerminalId) -> Vec<EditorAction> {
        self.handle_terminal_exit(id, None, false)
    }

    fn handle_terminal_exit(
        &mut self,
        id: TerminalId,
        status: Option<i32>,
        report_exit: bool,
    ) -> Vec<EditorAction> {
        if let Some(instance) = self.floating_terminals.find_by_terminal_id(id).cloned() {
            self.floating_terminals.remove(instance.instance);
            if self.mode == Mode::Terminal {
                self.set_mode(Mode::Normal);
            }
            self.input.pending = Pending::None;
            self.input.count = None;
            self.input.register = None;
            self.input.operator = None;
            self.input.insert = None;
            self.input.visual_anchor = None;
            if self.buffer(instance.buffer_id).is_some() {
                if let Some(index) = self.buffer_index(instance.buffer_id) {
                    self.buffers.remove(index);
                }
                self.buffer_options.remove(&instance.buffer_id);
                self.emit(EditorEvent::BufferClosed {
                    buffer: instance.buffer_id,
                });
                self.detach_removed_buffer(instance.buffer_id, instance.previous_buffer);
            }
            if instance.visible || self.window(self.active_window).is_none() {
                self.restore_focus_snapshot(instance.previous_window, instance.previous_buffer);
            }
            if report_exit {
                match status {
                    Some(0) | None => self.log_ui_transition(
                        MessageLevel::Info,
                        format!("Floating terminal exited{}", status_suffix(status)),
                    ),
                    Some(code) => self.notify(
                        MessageLevel::Warning,
                        format!("Floating terminal exited with status {code}"),
                    ),
                }
            }
            return vec![EditorAction::CloseTerminal(id)];
        }
        if self.mode == Mode::Terminal && self.current_terminal_id() == Some(id) {
            self.set_mode(Mode::Normal);
        }
        let active_shows_terminal = self
            .window(self.active_window)
            .and_then(|w| self.buffer(w.buffer))
            .and_then(|b| b.terminal_id())
            == Some(id);
        if active_shows_terminal {
            if let Some(w) = self.window_mut(self.active_window) {
                w.cursor = Cursor { line: 0, col: 0 };
            }
        }
        if report_exit {
            match status {
                Some(0) | None => self.log_ui_transition(
                    MessageLevel::Info,
                    format!("[Terminal {id} exited{}]", status_suffix(status)),
                ),
                Some(code) => self.notify(
                    MessageLevel::Warning,
                    format!("[Terminal {id} exited with status {code}]"),
                ),
            }
        }
        Vec::new()
    }

    pub fn set_extension_commands(&mut self, commands: Vec<ExtensionCommandInfo>) {
        self.extension_commands = commands;
    }

    pub fn extension_buffer_info(&self) -> Option<ExtensionBufferInfo> {
        Some(self.active_buffer_info())
    }

    pub fn extension_get_text(&self, buffer: Option<BufferId>) -> Result<String, String> {
        let id = buffer.unwrap_or_else(|| self.active_buffer_id());
        let buf = self
            .buffer(id)
            .ok_or_else(|| format!("buffer {id} not found"))?;
        if !buf.is_text() {
            return Err("active buffer is a terminal".to_string());
        }
        Ok(buf.serialized_text())
    }

    pub fn extension_apply_edits(&mut self, edits: &[ExtensionTextEdit]) -> Result<(), String> {
        let bid = self.active_buffer_id();
        if !self.active_buffer().is_text() {
            return Err("active buffer is a terminal".to_string());
        }
        let mut ranges: Vec<(usize, usize, String)> = {
            let buf = self
                .buffer(bid)
                .ok_or_else(|| "no active buffer".to_string())?;
            let len = buf.char_len();
            let pos = |line_1: usize, col_1: usize| -> usize {
                let line = line_1.saturating_sub(1);
                let col = col_1.saturating_sub(1);
                if line >= buf.line_count() {
                    len
                } else {
                    buf.char_offset(line, col)
                }
            };
            let mut resolved = Vec::with_capacity(edits.len());
            for edit in edits {
                let start = pos(edit.start_line, edit.start_col);
                let end = pos(edit.end_line, edit.end_col);
                if end < start {
                    return Err("invalid edit range: end before start".to_string());
                }
                resolved.push((start, end, edit.text.clone()));
            }
            resolved.sort_by_key(|(start, end, _)| (*start, *end));
            for pair in resolved.windows(2) {
                if pair[1].0 < pair[0].1 {
                    return Err("invalid edit range: edits overlap".to_string());
                }
            }
            resolved
        };
        let buf = self
            .buffer_mut(bid)
            .ok_or_else(|| "no active buffer".to_string())?;
        buf.begin_group();
        for (start, end, text) in ranges.drain(..).rev() {
            buf.edit_range(start, end, &text);
        }
        buf.end_group();
        self.clamp_all_cursors();
        self.emit(EditorEvent::BufferChanged { buffer: bid });
        Ok(())
    }

    pub fn extension_request_action(
        &mut self,
        action: ExtensionActionRequest,
    ) -> Result<Vec<EditorAction>, String> {
        match action {
            ExtensionActionRequest::OpenFile(path) => {
                self.cmd_edit_public(Some(path), false)?;
                Ok(Vec::new())
            }
            ExtensionActionRequest::Save => {
                if self.cmd_write_public(None, false) {
                    Ok(Vec::new())
                } else {
                    Err("save failed".to_string())
                }
            }
            ExtensionActionRequest::Quit { bang } => Ok(self.request_quit(bang, false)),
            ExtensionActionRequest::SetOption { name, value } => {
                let scope = crate::ex_impl::OptionScope::Set;
                if let Some(canonical) = lugide_config::canonical_option_name(&name) {
                    let is_bool = lugide_config::is_boolean_option(canonical).unwrap_or(false);
                    let val = if is_bool {
                        let lower = value.trim().to_ascii_lowercase();
                        let b = match lower.as_str() {
                            "1" | "true" | "on" | "yes" => true,
                            "0" | "false" | "off" | "no" => false,
                            _ => return Err(format!("invalid boolean value: {value}")),
                        };
                        OptionValue::Bool(b)
                    } else {
                        let n = value
                            .trim()
                            .parse::<usize>()
                            .map_err(|_| format!("invalid numeric value: {value}"))?;
                        OptionValue::Int(n)
                    };
                    self.set_option_value(scope, canonical, val, None)?;
                    Ok(Vec::new())
                } else {
                    Err(format!("unknown option: {name}"))
                }
            }
            ExtensionActionRequest::SetCursor { line, col } => {
                let bid = self.active_buffer_id();
                let cursor = {
                    let buf = self
                        .buffer(bid)
                        .ok_or_else(|| "no active buffer".to_string())?;
                    buf.clamp_normal(Cursor {
                        line: line.saturating_sub(1),
                        col: col.saturating_sub(1),
                    })
                };
                if let Some(w) = self.window_mut(self.active_window) {
                    w.cursor = cursor;
                    w.desired_col = None;
                }
                self.ensure_cursor_visible(self.active_window);
                Ok(Vec::new())
            }
            ExtensionActionRequest::ShowMessage(text) => {
                self.notify(MessageLevel::Info, text);
                Ok(Vec::new())
            }
        }
    }

    pub(crate) fn set_terminal_mode_from_normal(&mut self) -> Vec<EditorAction> {
        let Some(tid) = self.current_terminal_id() else {
            return Vec::new();
        };
        self.set_mode(Mode::Terminal);
        self.input.pending = Pending::None;
        vec![EditorAction::TerminalScroll {
            id: tid,
            delta: 0,
            to_bottom: true,
        }]
    }
}

fn status_suffix(status: Option<i32>) -> String {
    match status {
        Some(code) => format!(" with status {code}"),
        None => String::new(),
    }
}
