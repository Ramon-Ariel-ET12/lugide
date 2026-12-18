use crate::buffer::{normalize_path, resolve_path, write_file_checked};
use crate::editor::{Editor, Pending};
use crate::help::HELP_TEXT;
use crate::window::SplitDir;
use crate::{Buffer, BufferId, Cursor, EditorAction, EditorEvent, FileFormat, MessageLevel, Mode};
use lugide_config::{canonical_option_name, expand_tilde, is_boolean_option, OptionValue};
use lugide_ex::{
    BufferTarget, ExCommand, ExInvocation, FindKind, LineAddr, MapActionKind, MapCommand,
    MapTarget, RangeSpec, ResizeAmount, SetCommand, SetItem, SubstituteCommand,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OptionScope {
    Set,
    Local,
    Global,
}

impl Editor {
    /// Execute an Ex command string directly (used by terminal-mode mappings).
    pub fn execute_ex_text(&mut self, text: &str) -> Vec<EditorAction> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        match lugide_ex::parse(trimmed) {
            Ok(invocation) => self.dispatch_ex(invocation),
            Err(err) => {
                self.notify(MessageLevel::Error, err.to_string());
                Vec::new()
            }
        }
    }

    pub(crate) fn dispatch_ex(&mut self, invocation: ExInvocation) -> Vec<EditorAction> {
        let range = invocation.range;
        let command = invocation.command;
        if range.is_some() && !matches!(command, ExCommand::Substitute(_)) {
            self.notify(MessageLevel::Error, "E481: No range allowed");
            return Vec::new();
        }
        match command {
            ExCommand::Edit { path, bang } => {
                if let Err(err) = self.cmd_edit(path, bang) {
                    self.notify(MessageLevel::Error, err);
                }
                Vec::new()
            }
            ExCommand::Write { path, bang } => {
                self.cmd_write(path, bang);
                Vec::new()
            }
            ExCommand::WriteQuit { bang } => {
                if self.cmd_write(None, bang) {
                    self.quit_after_write(false)
                } else {
                    Vec::new()
                }
            }
            ExCommand::Exit { bang } => {
                let modified = self.active_buffer().is_modified();
                if modified && !self.cmd_write(None, bang) {
                    return Vec::new();
                }
                self.quit_after_write(bang)
            }
            ExCommand::Quit { bang, all } => self.request_quit(bang, all),
            ExCommand::Split {
                vertical,
                path,
                bang: _,
            } => {
                let dir = if vertical {
                    SplitDir::Vertical
                } else {
                    SplitDir::Horizontal
                };
                if let Some(raw) = path {
                    let resolved = resolve_path(&self.cwd, &raw);
                    match self.open_path_in_new_buffer(&resolved) {
                        Ok(bid) => {
                            self.split_current_window(dir, Some(bid));
                            self.clamp_all_cursors();
                        }
                        Err(err) => self.notify(MessageLevel::Error, err),
                    }
                } else {
                    self.split_current_window(dir, None);
                }
                Vec::new()
            }
            ExCommand::Close { bang } => {
                let wid = self.active_window;
                match self.close_window_actions(wid, bang) {
                    Ok(actions) => actions,
                    Err(err) => {
                        self.notify(MessageLevel::Error, err);
                        Vec::new()
                    }
                }
            }
            ExCommand::Only { bang } => {
                let keep = self.active_window;
                let mut actions = Vec::new();
                let ids: Vec<usize> = self
                    .windows
                    .iter()
                    .map(|w| w.id)
                    .filter(|id| *id != keep)
                    .collect();
                for wid in ids {
                    if self.window(wid).is_none() {
                        continue;
                    }
                    match self.close_window_actions(wid, bang) {
                        Ok(a) => actions.extend(a),
                        Err(err) => {
                            self.notify(MessageLevel::Error, err);
                            break;
                        }
                    }
                }
                self.focus_window(keep);
                actions
            }
            ExCommand::BNext { count, bang: _ } => {
                self.switch_buffer_offset(count.unwrap_or(1) as isize);
                Vec::new()
            }
            ExCommand::BPrevious { count, bang: _ } => {
                self.switch_buffer_offset(-(count.unwrap_or(1) as isize));
                Vec::new()
            }
            ExCommand::Buffer { target } => {
                self.cmd_buffer(target);
                Vec::new()
            }
            ExCommand::Set(set) => {
                self.cmd_set(set);
                Vec::new()
            }
            ExCommand::Pwd => {
                self.notify(MessageLevel::Info, self.cwd.display().to_string());
                Vec::new()
            }
            ExCommand::Cd { path } => {
                self.cmd_cd(path);
                Vec::new()
            }
            ExCommand::Terminal { command } => self.open_floating_terminal_command(command),
            ExCommand::NoHighlightSearch => {
                self.search.suppressed = true;
                Vec::new()
            }
            ExCommand::Help { topic } => {
                let title = match topic {
                    Some(t) => format!("Lugide Help: {t}"),
                    None => "Lugide Help".to_string(),
                };
                vec![EditorAction::OpenPager {
                    title,
                    content: HELP_TEXT.to_string(),
                }]
            }
            ExCommand::Shell => vec![EditorAction::InteractiveShell {
                cwd: self.cwd.clone(),
            }],
            ExCommand::BangCommand { command } => {
                if command.trim().is_empty() {
                    self.notify(MessageLevel::Error, "E471: Argument required");
                    Vec::new()
                } else {
                    vec![EditorAction::ShellCommand {
                        command,
                        cwd: self.cwd.clone(),
                    }]
                }
            }
            ExCommand::RebuildExtensions => vec![EditorAction::RebuildExtensions],
            ExCommand::Substitute(cmd) => {
                self.cmd_substitute(cmd, range);
                Vec::new()
            }
            ExCommand::Map(map) => self.cmd_map(map),
            ExCommand::ListBuffers => {
                self.cmd_list_buffers();
                Vec::new()
            }
            ExCommand::Find { kind } => {
                let kind = match kind {
                    FindKind::Files => crate::FinderKind::Files,
                    FindKind::Buffers => crate::FinderKind::Buffers,
                    FindKind::Recent => crate::FinderKind::Recent,
                    FindKind::Directories => crate::FinderKind::Directories,
                    FindKind::Grep => crate::FinderKind::Grep,
                    FindKind::GitFiles => crate::FinderKind::GitFiles,
                    FindKind::Commands => crate::FinderKind::Commands,
                };
                vec![EditorAction::OpenFinder { kind }]
            }
            ExCommand::Directory { path, bang } => {
                if let Err(err) = self.cmd_directory(path, bang) {
                    self.notify(MessageLevel::Error, err);
                }
                Vec::new()
            }
            ExCommand::DirectoryCopy { destination } => {
                if let Err(err) = self.cmd_directory_copy(&destination) {
                    self.notify(MessageLevel::Error, err);
                }
                Vec::new()
            }
            ExCommand::Messages { clear } => {
                self.cmd_messages(clear);
                Vec::new()
            }
            ExCommand::Keymaps => vec![EditorAction::ShowKeymaps],
            ExCommand::Resize { vertical, amount } => {
                self.cmd_resize(vertical, amount);
                Vec::new()
            }
            ExCommand::Unknown { name, bang, args } => {
                if args.trim().is_empty() {
                    match name.as_str() {
                        "LugideConfigInit" if !bang => return vec![EditorAction::ConfigInit],
                        "LugideMigrateConfig" if !bang => {
                            return vec![EditorAction::MigrateLegacyConfig]
                        }
                        "TerminalToggle" => return self.toggle_floating_terminal(),
                        "TerminalClose" => return self.close_floating_terminal(bang),
                        _ => {}
                    }
                }
                let cmd_name = name.clone();
                if let Some(info) = self
                    .extension_commands
                    .iter()
                    .find(|c| c.name == cmd_name)
                    .cloned()
                {
                    let mut all_args: Vec<String> =
                        args.split_whitespace().map(|s| s.to_string()).collect();
                    if bang && all_args.is_empty() {
                        all_args = Vec::new();
                    }
                    return vec![EditorAction::RunExtensionCommand {
                        command: cmd_name,
                        args: all_args,
                        extension: Some(info.extension),
                    }];
                }
                let shown = if bang {
                    format!("{name}!")
                } else {
                    name.clone()
                };
                self.notify(
                    MessageLevel::Error,
                    format!("E492: Not an editor command: {shown}"),
                );
                Vec::new()
            }
        }
    }

    fn quit_after_write(&mut self, force: bool) -> Vec<EditorAction> {
        if self.windows.len() > 1 {
            let wid = self.active_window;
            match self.close_window_actions(wid, force) {
                Ok(actions) => actions,
                Err(err) => {
                    self.notify(MessageLevel::Error, err);
                    Vec::new()
                }
            }
        } else {
            self.request_quit(force, false)
        }
    }

    pub(crate) fn cmd_edit_public(
        &mut self,
        path: Option<String>,
        bang: bool,
    ) -> Result<(), String> {
        self.cmd_edit(path, bang)
    }

    pub(crate) fn cmd_write_public(&mut self, path: Option<String>, bang: bool) -> bool {
        self.cmd_write(path, bang)
    }

    fn cmd_edit(&mut self, path: Option<String>, bang: bool) -> Result<(), String> {
        if path.is_none() && self.active_buffer().is_directory() {
            return self.reload_directory_buffer(false, bang);
        }
        let Some(raw) = path else {
            let Some(current_path) = self.active_buffer().path().map(|p| p.to_path_buf()) else {
                return Err("E32: No file name".to_string());
            };
            if self.active_buffer().is_modified() && !bang {
                return Err("E37: No write since last change (add ! to override)".to_string());
            }
            return match crate::buffer::load_file(&current_path) {
                Ok((text, format, eol)) => {
                    let bid = self.active_buffer_id();
                    if let Some(buf) = self.buffer_mut(bid) {
                        buf.replace_all_for_reload(text, format, eol);
                    }
                    self.clamp_all_cursors();
                    self.emit(EditorEvent::BufferChanged { buffer: bid });
                    self.notify(
                        MessageLevel::Info,
                        format!("\"{}\" reloaded", current_path.display()),
                    );
                    Ok(())
                }
                Err(err) => Err(if err == "ENOENT" {
                    format!("E484: Can't open file {}", current_path.display())
                } else {
                    err
                }),
            };
        };
        let resolved = resolve_path(&self.cwd, &raw);
        let normalized = normalize_path(&resolved);
        if resolved.is_dir() {
            if self.active_buffer().is_directory()
                && self
                    .active_buffer()
                    .path()
                    .is_some_and(|p| normalize_path(p) == normalized)
            {
                return self.reload_directory_buffer(false, bang);
            }
            if let Some(existing) = self
                .buffers
                .iter()
                .find(|b| {
                    b.is_directory() && b.path().is_some_and(|p| normalize_path(p) == normalized)
                })
                .map(|b| b.id())
            {
                self.switch_to_buffer(existing);
                return Ok(());
            }
            if self.active_buffer().is_modified() && !bang {
                return Err("E37: No write since last change (add ! to override)".to_string());
            }
            self.open_directory_in_current(&resolved, false)?;
            let count = self
                .active_buffer()
                .directory_model()
                .map(|model| model.entries.len())
                .unwrap_or(0);
            self.notify(
                MessageLevel::Info,
                format!("\"{}\" [Directory] {count} entries", resolved.display()),
            );
            return Ok(());
        }
        if resolved.is_file() {
            self.note_recent(&resolved);
        }
        if self
            .active_buffer()
            .path()
            .is_some_and(|p| normalize_path(p) == normalized)
        {
            if self.active_buffer().is_modified() && !bang {
                return Err("E37: No write since last change (add ! to override)".to_string());
            }
            return match crate::buffer::load_file(&resolved) {
                Ok((text, format, eol)) => {
                    let bid = self.active_buffer_id();
                    if let Some(buf) = self.buffer_mut(bid) {
                        buf.replace_all_for_reload(text, format, eol);
                    }
                    self.clamp_all_cursors();
                    self.emit(EditorEvent::BufferChanged { buffer: bid });
                    self.notify(
                        MessageLevel::Info,
                        format!("\"{}\" reloaded", resolved.display()),
                    );
                    Ok(())
                }
                Err(err) => Err(if err == "ENOENT" {
                    format!("E484: Can't open file {}", resolved.display())
                } else {
                    err
                }),
            };
        }
        if self.active_buffer().is_directory() && self.active_buffer().is_modified() && !bang {
            return Err(
                "E37: No write since last change before leaving directory buffer (use :w to apply or :e! to discard)"
                    .to_string(),
            );
        }
        if let Some(existing) = self
            .buffers
            .iter()
            .find(|b| b.path().is_some_and(|p| normalize_path(p) == normalized))
            .map(|b| b.id())
        {
            self.switch_to_buffer(existing);
            return Ok(());
        }
        let current_id = self.active_buffer_id();
        let current_modified = self.active_buffer().is_modified();
        if current_modified && !bang {
            return Err("E37: No write since last change (add ! to override)".to_string());
        }
        let use_current = self.buffers.len() == 1
            && self.buffers[0].id() == current_id
            && self.buffers[0].path().is_none()
            && !self.buffers[0].is_modified()
            && self.buffers[0].line_count() == 1
            && self.buffers[0].line_len(0) == 0;
        match crate::buffer::load_file(&resolved) {
            Ok((text, format, eol)) => {
                let empty_terminated = text.is_empty() && eol;
                if use_current {
                    if let Some(buf) = self.buffer_mut(current_id) {
                        *buf = Buffer::new_text(
                            current_id,
                            Some(normalized),
                            text,
                            format,
                            eol,
                            empty_terminated,
                        );
                    }
                    self.reset_active_window_view();
                    self.emit(EditorEvent::BufferOpened {
                        buffer: current_id,
                        path: Some(resolved.clone()),
                    });
                    self.emit(EditorEvent::BufferChanged { buffer: current_id });
                } else {
                    if bang && current_modified {
                        self.discard_current_buffer(current_id);
                    }
                    let id = self.create_text_buffer(
                        Some(normalized),
                        text,
                        format,
                        eol,
                        empty_terminated,
                    );
                    self.emit(EditorEvent::BufferOpened {
                        buffer: id,
                        path: Some(resolved.clone()),
                    });
                    self.switch_to_buffer(id);
                }
                self.notify(
                    MessageLevel::Info,
                    format!(
                        "\"{}\" {}L",
                        resolved.display(),
                        self.active_buffer().line_count()
                    ),
                );
                Ok(())
            }
            Err(err) if err == "ENOENT" => {
                let id = if use_current {
                    if let Some(buf) = self.buffer_mut(current_id) {
                        *buf = Buffer::new_text(
                            current_id,
                            Some(normalized),
                            String::new(),
                            FileFormat::Lf,
                            true,
                            false,
                        );
                    }
                    self.reset_active_window_view();
                    current_id
                } else {
                    if bang && current_modified {
                        self.discard_current_buffer(current_id);
                    }
                    let id = self.create_text_buffer(
                        Some(normalized),
                        String::new(),
                        FileFormat::Lf,
                        true,
                        false,
                    );
                    self.switch_to_buffer(id);
                    id
                };
                self.emit(EditorEvent::BufferOpened {
                    buffer: id,
                    path: Some(resolved.clone()),
                });
                self.notify(
                    MessageLevel::Info,
                    format!("\"{}\" [New]", resolved.display()),
                );
                Ok(())
            }
            Err(err) => Err(err),
        }
    }

    pub(crate) fn reset_active_window_view(&mut self) {
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = Cursor { line: 0, col: 0 };
            w.top_line = 0;
            w.left_col = 0;
            w.desired_col = None;
        }
        self.ensure_cursor_visible(self.active_window);
    }

    fn discard_current_buffer(&mut self, bid: BufferId) {
        let shown_elsewhere = self
            .windows
            .iter()
            .any(|w| w.buffer == bid && w.id != self.active_window);
        if !shown_elsewhere {
            if let Some(idx) = self.buffer_index(bid) {
                let was_terminal = self.buffers[idx].terminal_id();
                self.buffers.remove(idx);
                self.buffer_options.remove(&bid);
                if let Some(tid) = was_terminal {
                    let _ = tid;
                }
                self.emit(EditorEvent::BufferClosed { buffer: bid });
            }
        }
    }

    fn cmd_write(&mut self, path: Option<String>, bang: bool) -> bool {
        if self.active_buffer().is_directory() {
            return self.write_directory_buffer(path, bang);
        }
        if !self.active_buffer().is_text() {
            self.notify(
                MessageLevel::Error,
                "E382: Cannot write, 'buftype' option is set",
            );
            return false;
        }
        let current_path = self.active_buffer().path().map(|p| p.to_path_buf());
        let target = match &path {
            Some(raw) => resolve_path(&self.cwd, raw),
            None => match &current_path {
                Some(p) => p.clone(),
                None => {
                    self.notify(MessageLevel::Error, "E32: No file name");
                    return false;
                }
            },
        };
        let target_norm = normalize_path(&target);
        let same_as_current = current_path
            .as_ref()
            .is_some_and(|p| normalize_path(p) == target_norm);
        let target_entry_exists = std::fs::symlink_metadata(&target).is_ok();
        if !same_as_current && target_entry_exists && !bang {
            self.notify(MessageLevel::Error, "E13: File exists (add ! to override)");
            return false;
        }
        let serialized = self.active_buffer().serialized_text();
        let format = self.active_buffer().file_format();
        let (expected_stamp, expect_absent) = if same_as_current {
            match self.active_buffer().file_stamp() {
                Some(stamp) => (Some(stamp), false),
                None => (None, true),
            }
        } else {
            (None, !target_entry_exists)
        };
        match write_file_checked(
            &target,
            &serialized,
            format,
            expected_stamp.as_ref(),
            expect_absent,
            bang,
        ) {
            Ok(stamp) => {
                let bid = self.active_buffer_id();
                let lines = self.active_buffer().line_count();
                if let Some(buf) = self.buffer_mut(bid) {
                    if buf.path().is_none() {
                        buf.set_path(Some(target_norm));
                        buf.set_file_stamp(Some(stamp));
                        buf.mark_saved();
                    } else if same_as_current {
                        buf.set_file_stamp(Some(stamp));
                        buf.mark_saved();
                    }
                }
                if target.is_file() {
                    self.note_recent(&target);
                }
                self.emit(EditorEvent::BufferSaved {
                    buffer: bid,
                    path: Some(target.clone()),
                });
                self.emit(EditorEvent::BufferChanged { buffer: bid });
                self.notify(
                    MessageLevel::Info,
                    format!("\"{}\" {lines}L written", target.display()),
                );
                true
            }
            Err(err) => {
                self.notify(MessageLevel::Error, err);
                false
            }
        }
    }

    fn cmd_buffer(&mut self, target: BufferTarget) {
        let found = match &target {
            BufferTarget::Number(n) => self.buffers.iter().find(|b| b.id() == *n).map(|b| b.id()),
            BufferTarget::Name(name) => {
                let trimmed = name.trim();
                self.buffers
                    .iter()
                    .find(|b| {
                        b.path().is_some_and(|p| {
                            p.to_string_lossy().ends_with(trimmed)
                                || p.file_name()
                                    .and_then(|f| f.to_str())
                                    .is_some_and(|f| f == trimmed)
                        }) || (b.path().is_none() && b.display_name() == trimmed)
                    })
                    .map(|b| b.id())
            }
        };
        match found {
            Some(bid) => {
                self.switch_to_buffer(bid);
            }
            None => self.notify(
                MessageLevel::Error,
                match target {
                    BufferTarget::Number(n) => format!("E86: Buffer {n} does not exist"),
                    BufferTarget::Name(n) => format!("E94: No matching buffer for {n}"),
                },
            ),
        }
    }

    pub(crate) fn switch_to_buffer(&mut self, bid: BufferId) -> bool {
        if self.buffer(bid).is_none() {
            return false;
        }
        if bid != self.active_buffer_id()
            && self.active_buffer().is_directory()
            && self.active_buffer().is_modified()
        {
            self.notify(
                MessageLevel::Error,
                "E37: No write since last change before leaving directory buffer (use :w to apply or :e! to discard)"
                    .to_string(),
            );
            return false;
        }
        self.multicursor_clear();
        let is_term = self.buffer(bid).is_some_and(|b| b.terminal_id().is_some());
        if let Some(w) = self.window_mut(self.active_window) {
            w.buffer = bid;
            w.top_line = 0;
            w.left_col = 0;
            w.desired_col = None;
            w.cursor = Cursor { line: 0, col: 0 };
        }
        if is_term {
            self.set_mode(Mode::Normal);
        }
        self.input.visual_anchor = None;
        self.input.operator = None;
        self.input.pending = Pending::None;
        self.input.count = None;
        self.input.register = None;
        self.clamp_all_cursors();
        true
    }

    fn switch_buffer_offset(&mut self, offset: isize) {
        if self.buffers.is_empty() {
            return;
        }
        let current = self.active_buffer_id();
        let Some(pos) = self.buffer_index(current) else {
            return;
        };
        let len = self.buffers.len();
        let next = (pos as isize + offset).rem_euclid(len as isize) as usize;
        let bid = self.buffers[next].id();
        if bid != current {
            self.switch_to_buffer(bid);
        }
    }

    fn cmd_list_buffers(&mut self) {
        let current = self.active_buffer_id();
        let mut parts = Vec::new();
        for b in &self.buffers {
            let flags = if b.id() == current { " %a" } else { "   " };
            let modified = if b.is_modified() { "+" } else { " " };
            parts.push(format!(
                "{} {}{} \"{}\" {}L",
                b.id(),
                flags,
                modified,
                b.display_name(),
                b.line_count()
            ));
        }
        self.notify(MessageLevel::Info, parts.join(" | "));
    }

    fn cmd_messages(&mut self, clear: bool) {
        if clear {
            self.message_history.clear();
            self.notifications.clear();
            return;
        }
        let content = self.message_history.format_for_display();
        self.pending_actions.push(EditorAction::OpenPager {
            title: "Messages".to_string(),
            content,
        });
    }

    fn cmd_cd(&mut self, path: Option<String>) {
        let target = match path {
            Some(raw) => resolve_path(&self.cwd, &raw),
            None => expand_tilde("~"),
        };
        let target = if target.is_absolute() {
            target
        } else {
            self.cwd.join(target)
        };
        match target.canonicalize() {
            Ok(p) if p.is_dir() => {
                self.cwd = p;
            }
            _ => self.notify(
                MessageLevel::Error,
                format!(
                    "E344: Can't find directory in directory path: {}",
                    target.display()
                ),
            ),
        }
    }

    fn cmd_substitute(&mut self, cmd: SubstituteCommand, range: Option<RangeSpec>) {
        let last = self.active_buffer().line_count().saturating_sub(1);
        let cursor = self.active_cursor();
        let (start, end) = match range {
            None => (cursor.line, cursor.line),
            Some(RangeSpec::Whole) => (0, last),
            Some(RangeSpec::Visual) => match self.input.last_visual {
                Some(sel) => (
                    sel.anchor.line.min(sel.cursor.line),
                    sel.anchor.line.max(sel.cursor.line),
                ),
                None => (cursor.line, cursor.line),
            },
            Some(RangeSpec::Lines { start, end }) => {
                let resolve = |addr: LineAddr| -> usize {
                    match addr {
                        LineAddr::Number(n) => n.saturating_sub(1),
                        LineAddr::Current => cursor.line,
                        LineAddr::Last => last,
                    }
                };
                let a = resolve(start).min(last);
                let b = resolve(end).min(last);
                (a.min(b), a.max(b))
            }
        };
        self.start_substitute(crate::cmdline::SubstituteRequest {
            pattern: cmd.pattern,
            replacement: cmd.replacement,
            global: cmd.global,
            ignore_case: cmd.ignore_case,
            confirm: cmd.confirm,
            start_line: start,
            end_line: end,
        });
    }

    fn cmd_map(&mut self, map: MapCommand) -> Vec<EditorAction> {
        let modes: Vec<Option<&'static str>> = match map.target {
            MapTarget::Normal => vec![Some("n")],
            MapTarget::Visual => vec![Some("v")],
            MapTarget::Insert => vec![Some("i")],
            MapTarget::Command => vec![Some("c")],
            MapTarget::Terminal => vec![Some("t")],
            MapTarget::NormalVisual => vec![Some("n"), Some("v")],
        };
        match map.action {
            MapActionKind::List => vec![EditorAction::ListMappings],
            MapActionKind::Set => {
                let (Some(lhs), Some(rhs)) = (map.lhs, map.rhs) else {
                    return vec![EditorAction::ListMappings];
                };
                let mut actions = Vec::new();
                for mode in modes.into_iter().flatten() {
                    actions.push(EditorAction::SetMapping {
                        mode: mode.to_string(),
                        lhs: lhs.clone(),
                        rhs: rhs.clone(),
                        recursive: map.recursive,
                    });
                }
                actions
            }
            MapActionKind::Remove => {
                let Some(lhs) = map.lhs else {
                    self.notify(MessageLevel::Error, "E471: Argument required");
                    return Vec::new();
                };
                let mut actions = Vec::new();
                for mode in modes.into_iter().flatten() {
                    actions.push(EditorAction::RemoveMapping {
                        mode: mode.to_string(),
                        lhs: lhs.clone(),
                    });
                }
                actions
            }
            MapActionKind::Clear => {
                let mode = match map.target {
                    MapTarget::NormalVisual => None,
                    MapTarget::Normal => Some("n".to_string()),
                    MapTarget::Visual => Some("v".to_string()),
                    MapTarget::Insert => Some("i".to_string()),
                    MapTarget::Command => Some("c".to_string()),
                    MapTarget::Terminal => Some("t".to_string()),
                };
                vec![EditorAction::ClearMappings { mode }]
            }
        }
    }

    fn cmd_resize(&mut self, vertical: bool, amount: ResizeAmount) {
        let dir = if vertical {
            SplitDir::Vertical
        } else {
            SplitDir::Horizontal
        };
        match amount {
            ResizeAmount::Absolute(n) => self.resize_active(dir, n as isize, true),
            ResizeAmount::Relative(d) => self.resize_active(dir, d as isize, false),
            ResizeAmount::Reset => self.layout.equalize(),
        }
    }

    fn cmd_set(&mut self, set: SetCommand) {
        let scope = match set.scope {
            lugide_ex::SetScope::Set => OptionScope::Set,
            lugide_ex::SetScope::SetLocal => OptionScope::Local,
            lugide_ex::SetScope::SetGlobal => OptionScope::Global,
        };
        if set.items.is_empty() {
            self.show_changed_options(scope);
            return;
        }
        let mut messages = Vec::new();
        for item in set.items {
            match item {
                SetItem::Query { name } => match self.query_option(scope, &name) {
                    Some(text) => messages.push(text),
                    None => {
                        self.notify(MessageLevel::Error, format!("E518: Unknown option: {name}"));
                        return;
                    }
                },
                SetItem::Assign { name, value } => {
                    if let Err(err) = self.assign_option(scope, &name, &value) {
                        self.notify(MessageLevel::Error, err);
                        return;
                    }
                }
                SetItem::Invert { name } => {
                    if let Err(err) = self.toggle_option(scope, &name) {
                        self.notify(MessageLevel::Error, err);
                        return;
                    }
                }
                SetItem::Bare { name } => {
                    if name == "all" {
                        messages.push(self.all_options_text(scope));
                        continue;
                    }
                    if let Some(canonical) = canonical_option_name(&name) {
                        if is_boolean_option(canonical).unwrap_or(false) {
                            if let Err(err) = self.set_option_value(
                                scope,
                                canonical,
                                OptionValue::Bool(true),
                                None,
                            ) {
                                self.notify(MessageLevel::Error, err);
                                return;
                            }
                        } else {
                            match self.query_option(scope, canonical) {
                                Some(text) => messages.push(text),
                                None => {
                                    self.notify(
                                        MessageLevel::Error,
                                        format!("E518: Unknown option: {name}"),
                                    );
                                    return;
                                }
                            }
                        }
                        continue;
                    }
                    if let Some(rest) = name.strip_prefix("no") {
                        if let Some(canonical) = canonical_option_name(rest) {
                            if is_boolean_option(canonical).unwrap_or(false) {
                                if let Err(err) = self.set_option_value(
                                    scope,
                                    canonical,
                                    OptionValue::Bool(false),
                                    None,
                                ) {
                                    self.notify(MessageLevel::Error, err);
                                    return;
                                }
                                continue;
                            }
                        }
                    }
                    if let Some(rest) = name.strip_prefix("inv") {
                        if let Some(canonical) = canonical_option_name(rest) {
                            if is_boolean_option(canonical).unwrap_or(false) {
                                if let Err(err) = self.toggle_option(scope, canonical) {
                                    self.notify(MessageLevel::Error, err);
                                    return;
                                }
                                continue;
                            }
                        }
                    }
                    self.notify(MessageLevel::Error, format!("E518: Unknown option: {name}"));
                    return;
                }
            }
        }
        if !messages.is_empty() {
            self.notify(MessageLevel::Info, messages.join(" "));
        }
    }

    fn query_option(&self, scope: OptionScope, name: &str) -> Option<String> {
        let canonical = canonical_option_name(name)?;
        let value = match scope {
            OptionScope::Global => self.global_options.get(canonical)?,
            OptionScope::Local | OptionScope::Set => {
                self.effective_options(self.active_window).get(canonical)?
            }
        };
        Some(match value {
            OptionValue::Bool(true) => format!("  {canonical}"),
            OptionValue::Bool(false) => format!("  no{canonical}"),
            OptionValue::Int(v) => format!("  {canonical}={v}"),
        })
    }

    fn assign_option(&mut self, scope: OptionScope, name: &str, raw: &str) -> Result<(), String> {
        let canonical =
            canonical_option_name(name).ok_or_else(|| format!("E518: Unknown option: {name}"))?;
        let is_bool = is_boolean_option(canonical).unwrap_or(false);
        if is_bool {
            let lower = raw.trim().to_ascii_lowercase();
            let value = match lower.as_str() {
                "1" | "true" | "on" | "yes" => true,
                "0" | "false" | "off" | "no" => false,
                _ => {
                    return Err(format!(
                        "E474: Invalid value '{raw}' for option '{canonical}'"
                    ))
                }
            };
            self.set_option_value(scope, canonical, OptionValue::Bool(value), None)
        } else {
            let parsed = raw
                .trim()
                .parse::<usize>()
                .map_err(|_| format!("E474: Invalid value '{raw}' for option '{canonical}'"))?;
            self.set_option_value(scope, canonical, OptionValue::Int(parsed), None)
        }
    }

    fn toggle_option(&mut self, scope: OptionScope, name: &str) -> Result<(), String> {
        let canonical =
            canonical_option_name(name).ok_or_else(|| format!("E518: Unknown option: {name}"))?;
        if !is_boolean_option(canonical).unwrap_or(false) {
            return Err(format!("E474: Invalid option for inversion: {canonical}"));
        }
        let current = match scope {
            OptionScope::Global => self
                .global_options
                .get(canonical)
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            OptionScope::Local | OptionScope::Set => self
                .effective_options(self.active_window)
                .get(canonical)
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        };
        self.set_option_value(
            scope,
            canonical,
            OptionValue::Bool(!current),
            Some(!current),
        )
    }

    fn show_changed_options(&mut self, scope: OptionScope) {
        let current = match scope {
            OptionScope::Global => self.global_options.clone(),
            OptionScope::Local | OptionScope::Set => self.active_options(),
        };
        let defaults = lugide_config::Options::default();
        let mut parts = Vec::new();
        for name in lugide_config::Options::names() {
            if current.get(name) != defaults.get(name) {
                parts.push(format!(
                    "{name}={}",
                    current.get(name).map(|v| v.display()).unwrap_or_default()
                ));
            }
        }
        if parts.is_empty() {
            self.notify(MessageLevel::Info, "No options changed");
        } else {
            self.notify(MessageLevel::Info, parts.join(" "));
        }
    }

    fn all_options_text(&self, scope: OptionScope) -> String {
        let current = match scope {
            OptionScope::Global => self.global_options.clone(),
            OptionScope::Local | OptionScope::Set => self.active_options(),
        };
        let mut parts = Vec::new();
        for name in lugide_config::Options::names() {
            if let Some(v) = current.get(name) {
                parts.push(format!("{name}={}", v.display()));
            }
        }
        parts.join(" ")
    }
}
