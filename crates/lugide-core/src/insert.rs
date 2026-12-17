use crate::editor::{Editor, InsertEntry, InsertSession, Pending};
use crate::motions::first_nonblank;
use crate::{Cursor, EditorAction, EditorEvent, MessageLevel, Mode};
use lugide_input::{KeyCode, KeyEvent};

impl Editor {
    pub(crate) fn enter_insert(&mut self, entry: InsertEntry, count: usize) {
        if let Some(tid) = self.active_buffer().terminal_id() {
            self.set_mode(Mode::Terminal);
            let _ = tid;
            self.input.pending = Pending::None;
            self.input.count = None;
            self.input.register = None;
            return;
        }
        self.input.pending = Pending::None;
        self.input.count = None;
        self.input.register = None;
        let bid = self.active_buffer_id();
        let cursor = self.active_cursor();
        let count = count.max(1);
        self.active_buffer_mut().begin_group();
        let (new_cursor, edit) = {
            let buf = self.active_buffer();
            let line_len = buf.line_len(cursor.line);
            match entry {
                InsertEntry::LowerI => (
                    Cursor {
                        line: cursor.line,
                        col: cursor.col.min(line_len),
                    },
                    None,
                ),
                InsertEntry::UpperI => {
                    let chars = buf.line_chars(cursor.line);
                    let first = chars
                        .iter()
                        .position(|c| !c.is_whitespace())
                        .unwrap_or(line_len);
                    (
                        Cursor {
                            line: cursor.line,
                            col: first,
                        },
                        None,
                    )
                }
                InsertEntry::LowerA => {
                    let col = if line_len == 0 {
                        0
                    } else {
                        (cursor.col + 1).min(line_len)
                    };
                    (
                        Cursor {
                            line: cursor.line,
                            col,
                        },
                        None,
                    )
                }
                InsertEntry::UpperA => (
                    Cursor {
                        line: cursor.line,
                        col: line_len,
                    },
                    None,
                ),
                InsertEntry::OpenBelow => {
                    let off = buf.line_end_offset(cursor.line);
                    let text = "\n".repeat(count);
                    (
                        Cursor {
                            line: cursor.line + 1,
                            col: 0,
                        },
                        Some((off, off, text)),
                    )
                }
                InsertEntry::OpenAbove => {
                    let off = buf.line_start_offset(cursor.line);
                    let text = "\n".repeat(count);
                    (
                        Cursor {
                            line: cursor.line,
                            col: 0,
                        },
                        Some((off, off, text)),
                    )
                }
            }
        };
        if let Some((start, end, text)) = edit {
            if let Some(buf) = self.buffer_mut(bid) {
                buf.edit_range(start, end, &text);
            }
        }
        let line_count = self.active_buffer().line_count().saturating_sub(1);
        let new_cursor = {
            let buf = self.active_buffer();
            buf.clamp_insert(Cursor {
                line: new_cursor.line.min(line_count),
                col: new_cursor.col,
            })
        };
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = new_cursor;
            w.desired_col = None;
        }
        let block_change = self.pending_block_change.take();
        self.input.insert = Some(InsertSession {
            entry,
            count,
            typed: String::new(),
            replace: false,
            replace_backups: Vec::new(),
            block_change,
        });
        self.set_mode(Mode::Insert);
        self.ensure_cursor_visible(self.active_window);
        self.emit(EditorEvent::BufferChanged { buffer: bid });
    }

    pub(crate) fn enter_insert_at_cursor(&mut self, entry: InsertEntry, count: usize) {
        if self.active_buffer().terminal_id().is_some() {
            self.set_mode(Mode::Terminal);
            return;
        }
        self.active_buffer_mut().begin_group();
        let line_count = self.active_buffer().line_count().saturating_sub(1);
        let cursor = self.active_cursor();
        let cursor = {
            let buf = self.active_buffer();
            buf.clamp_insert(Cursor {
                line: cursor.line.min(line_count),
                col: cursor.col,
            })
        };
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = cursor;
            w.desired_col = None;
        }
        let block_change = self.pending_block_change.take();
        self.input.insert = Some(InsertSession {
            entry,
            count: count.max(1),
            typed: String::new(),
            replace: false,
            replace_backups: Vec::new(),
            block_change,
        });
        self.set_mode(Mode::Insert);
        self.ensure_cursor_visible(self.active_window);
    }

    pub(crate) fn enter_replace(&mut self) {
        if self.active_buffer().terminal_id().is_some() {
            self.set_mode(Mode::Terminal);
            return;
        }
        self.input.pending = Pending::None;
        self.input.count = None;
        self.input.register = None;
        self.active_buffer_mut().begin_group();
        self.input.insert = Some(InsertSession {
            entry: InsertEntry::LowerI,
            count: 1,
            typed: String::new(),
            replace: true,
            replace_backups: Vec::new(),
            block_change: None,
        });
        self.set_mode(Mode::Replace);
    }

    pub(crate) fn handle_insert_key(&mut self, key: KeyEvent, replace: bool) -> Vec<EditorAction> {
        if self.input.pending == Pending::InsertRegister {
            self.input.pending = Pending::None;
            if let KeyCode::Char(c) = key.code {
                if let Some(content) = self.registers.read(Some(c)) {
                    for ch in content.text.chars() {
                        if ch == '\n' {
                            self.insert_newline();
                        } else if ch == '\t' {
                            self.insert_tab();
                        } else {
                            self.insert_char(ch);
                        }
                    }
                }
            }
            self.ensure_cursor_visible(self.active_window);
            return Vec::new();
        }
        if key.modifiers.ctrl && !key.modifiers.alt {
            match key.code {
                KeyCode::Char(c) => match c.to_ascii_lowercase() {
                    '[' => self.finish_insert(),
                    'r' => {
                        self.input.pending = Pending::InsertRegister;
                    }
                    'w' => self.insert_delete_word_back(),
                    'u' => self.insert_delete_to_line_start(),
                    'h' => self.insert_move_left(),
                    'j' => self.insert_move_down(),
                    'k' => self.insert_move_up(),
                    'c' => {
                        self.finish_insert();
                    }
                    _ => {}
                },
                KeyCode::Esc => self.finish_insert(),
                _ => {}
            }
            self.ensure_cursor_visible(self.active_window);
            return Vec::new();
        }
        if key.modifiers.alt {
            return Vec::new();
        }
        match key.code {
            KeyCode::Esc => self.finish_insert(),
            KeyCode::Enter => self.insert_newline(),
            KeyCode::Tab => self.insert_tab(),
            KeyCode::BackTab => self.insert_backspace(),
            KeyCode::Backspace => {
                if replace {
                    self.replace_backspace();
                } else {
                    self.insert_backspace();
                }
            }
            KeyCode::Delete => self.insert_delete(),
            KeyCode::Left => self.insert_move_left(),
            KeyCode::Right => self.insert_move_right(),
            KeyCode::Up => self.insert_move_up(),
            KeyCode::Down => self.insert_move_down(),
            KeyCode::Home => self.insert_move_home(),
            KeyCode::End => self.insert_move_end(),
            KeyCode::Char(c) => {
                if replace {
                    self.replace_char_at_cursor(c);
                } else {
                    self.insert_char(c);
                }
            }
            _ => {}
        }
        self.ensure_cursor_visible(self.active_window);
        Vec::new()
    }

    fn append_typed(&mut self, text: &str) {
        if let Some(session) = &mut self.input.insert {
            session.typed.push_str(text);
        }
    }

    pub(crate) fn insert_char(&mut self, ch: char) {
        if self.multicursor.active() && self.multicursor_insert_text(&ch.to_string()) {
            return;
        }
        let opts = self.active_options();
        let mut cursor = self.active_cursor();
        let bid = self.active_buffer_id();
        // Smart dedent: typing a closing bracket on a whitespace-only line
        // removes one indentation level before inserting the bracket.
        if opts.autoindent && matches!(ch, '}' | ')' | ']') && cursor.col > 0 {
            let chars = self.active_buffer().line_chars(cursor.line);
            let only_ws = chars
                .iter()
                .take(cursor.col)
                .all(|c| *c == ' ' || *c == '\t');
            if only_ws {
                let width = if opts.shiftwidth > 0 {
                    opts.shiftwidth
                } else {
                    opts.tabstop.max(1)
                };
                let mut remove = 0usize;
                if opts.expandtab {
                    let spaces = chars.iter().rev().take_while(|c| **c == ' ').count();
                    remove = spaces.min(width);
                } else if chars.get(cursor.col - 1) == Some(&'\t') {
                    remove = 1;
                }
                if remove > 0 {
                    let start = self
                        .active_buffer()
                        .char_offset(cursor.line, cursor.col - remove);
                    let end = self.active_buffer().char_offset(cursor.line, cursor.col);
                    if let Some(buf) = self.buffer_mut(bid) {
                        buf.begin_group();
                        buf.edit_range(start, end, "");
                    }
                    cursor.col -= remove;
                    if let Some(w) = self.window_mut(self.active_window) {
                        w.cursor = cursor;
                        w.desired_col = None;
                    }
                }
            }
        }
        let off = self.active_buffer().char_offset(cursor.line, cursor.col);
        if let Some(buf) = self.buffer_mut(bid) {
            buf.begin_group();
            buf.edit_range(off, off, &ch.to_string());
        }
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = Cursor {
                line: cursor.line,
                col: cursor.col + 1,
            };
            w.desired_col = None;
        }
        self.append_typed(&ch.to_string());
    }

    pub(crate) fn insert_newline(&mut self) {
        if self.multicursor.active() && self.multicursor_insert_text("\n") {
            return;
        }
        let cursor = self.active_cursor();
        let bid = self.active_buffer_id();
        let opts = self.active_options();
        let (offset, indent) = {
            let buf = self.active_buffer();
            let line_len = buf.line_len(cursor.line);
            let at_end = cursor.line + 1 >= buf.line_count() && cursor.col >= line_len;
            let indent = if opts.autoindent {
                let chars = buf.line_chars(cursor.line);
                let mut n = 0;
                while n < chars.len() && n < cursor.col && (chars[n] == ' ' || chars[n] == '\t') {
                    n += 1;
                }
                let mut indent: String = chars[..n].iter().collect();
                let before_end: String = chars[..cursor.col.min(chars.len())].iter().collect();
                let before_trimmed = before_end.trim_end();
                let opens_block = before_trimmed.ends_with('{')
                    || before_trimmed.ends_with('[')
                    || before_trimmed.ends_with('(')
                    || (before_trimmed.ends_with(':') && !before_trimmed.ends_with("::"));
                if opens_block {
                    let width = if opts.shiftwidth > 0 {
                        opts.shiftwidth
                    } else {
                        opts.tabstop.max(1)
                    };
                    if opts.expandtab {
                        indent.push_str(&" ".repeat(width));
                    } else {
                        indent.push('\t');
                    }
                }
                indent
            } else {
                String::new()
            };
            let off = buf.char_offset(cursor.line, cursor.col);
            (off, (indent, at_end))
        };
        let (indent, at_end) = indent;
        let inserted = format!("\n{indent}");
        if let Some(buf) = self.buffer_mut(bid) {
            buf.begin_group();
            buf.edit_range(offset, offset, &inserted);
            if at_end {
                buf.set_eol(true);
            }
        }
        let indent_len = indent.chars().count();
        let last_line = self.active_buffer().line_count().saturating_sub(1);
        if let Some(w) = self.window_mut(self.active_window) {
            let line = (cursor.line + 1).min(last_line);
            w.cursor = Cursor {
                line,
                col: indent_len,
            };
            w.desired_col = None;
        }
        self.append_typed(&inserted);
    }

    pub(crate) fn insert_tab(&mut self) {
        if self.multicursor.active() {
            let opts = self.active_options();
            let text = if opts.expandtab {
                let width = if opts.shiftwidth > 0 {
                    opts.shiftwidth
                } else {
                    opts.tabstop.max(1)
                };
                " ".repeat(width)
            } else {
                "\t".to_string()
            };
            if self.multicursor_insert_text(&text) {
                return;
            }
        }
        let opts = self.active_options();
        let text = if opts.expandtab {
            let width = if opts.shiftwidth > 0 {
                opts.shiftwidth
            } else {
                opts.tabstop.max(1)
            };
            " ".repeat(width)
        } else {
            "\t".to_string()
        };
        let cursor = self.active_cursor();
        let bid = self.active_buffer_id();
        let off = self.active_buffer().char_offset(cursor.line, cursor.col);
        if let Some(buf) = self.buffer_mut(bid) {
            buf.begin_group();
            buf.edit_range(off, off, &text);
        }
        let added = text.chars().count();
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = Cursor {
                line: cursor.line,
                col: cursor.col + added,
            };
            w.desired_col = None;
        }
        self.append_typed(&text);
    }

    fn insert_backspace(&mut self) {
        if self.multicursor.active() && self.multicursor_delete(false) {
            return;
        }
        let cursor = self.active_cursor();
        let bid = self.active_buffer_id();
        if cursor.col > 0 {
            let off = self
                .active_buffer()
                .char_offset(cursor.line, cursor.col - 1);
            let end = self.active_buffer().char_offset(cursor.line, cursor.col);
            if let Some(buf) = self.buffer_mut(bid) {
                buf.begin_group();
                buf.edit_range(off, end, "");
            }
            if let Some(w) = self.window_mut(self.active_window) {
                w.cursor = Cursor {
                    line: cursor.line,
                    col: cursor.col - 1,
                };
                w.desired_col = None;
            }
            if let Some(session) = &mut self.input.insert {
                session.typed.pop();
            }
        } else if cursor.line > 0 {
            let prev_line = cursor.line - 1;
            let prev_len = self.active_buffer().line_len(prev_line);
            let off = self.active_buffer().line_end_offset(prev_line);
            if let Some(buf) = self.buffer_mut(bid) {
                buf.begin_group();
                buf.edit_range(off, off + 1, "");
            }
            if let Some(w) = self.window_mut(self.active_window) {
                w.cursor = Cursor {
                    line: prev_line,
                    col: prev_len,
                };
                w.desired_col = None;
            }
            if let Some(session) = &mut self.input.insert {
                session.typed.pop();
            }
        }
    }

    fn insert_delete(&mut self) {
        if self.multicursor.active() && self.multicursor_delete(true) {
            return;
        }
        let cursor = self.active_cursor();
        let bid = self.active_buffer_id();
        let line_len = self.active_buffer().line_len(cursor.line);
        if cursor.col < line_len {
            let off = self.active_buffer().char_offset(cursor.line, cursor.col);
            let end = self
                .active_buffer()
                .char_offset(cursor.line, cursor.col + 1);
            if let Some(buf) = self.buffer_mut(bid) {
                buf.begin_group();
                buf.edit_range(off, end, "");
            }
        } else if cursor.line + 1 < self.active_buffer().line_count() {
            let off = self.active_buffer().line_end_offset(cursor.line);
            if let Some(buf) = self.buffer_mut(bid) {
                buf.begin_group();
                buf.edit_range(off, off + 1, "");
            }
        }
    }

    fn insert_delete_word_back(&mut self) {
        let cursor = self.active_cursor();
        if cursor.col == 0 {
            self.insert_backspace();
            return;
        }
        let chars = self.active_buffer().line_chars(cursor.line);
        let mut col = cursor.col.min(chars.len());
        while col > 0 && chars[col - 1].is_whitespace() {
            col -= 1;
        }
        while col > 0 && !chars[col - 1].is_whitespace() {
            col -= 1;
        }
        let bid = self.active_buffer_id();
        let (start, end) = {
            let buf = self.active_buffer();
            (
                buf.char_offset(cursor.line, col),
                buf.char_offset(cursor.line, cursor.col.min(chars.len())),
            )
        };
        if start < end {
            if let Some(buf) = self.buffer_mut(bid) {
                buf.begin_group();
                buf.edit_range(start, end, "");
            }
            if let Some(w) = self.window_mut(self.active_window) {
                w.cursor = Cursor {
                    line: cursor.line,
                    col,
                };
                w.desired_col = None;
            }
            if let Some(session) = &mut self.input.insert {
                for _ in 0..(cursor.col.saturating_sub(col)) {
                    session.typed.pop();
                }
            }
        }
    }

    fn insert_delete_to_line_start(&mut self) {
        let cursor = self.active_cursor();
        if cursor.col == 0 {
            return;
        }
        let bid = self.active_buffer_id();
        let (start, end) = {
            let buf = self.active_buffer();
            (
                buf.line_start_offset(cursor.line),
                buf.char_offset(cursor.line, cursor.col),
            )
        };
        if let Some(buf) = self.buffer_mut(bid) {
            buf.begin_group();
            buf.edit_range(start, end, "");
        }
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = Cursor {
                line: cursor.line,
                col: 0,
            };
            w.desired_col = None;
        }
        if let Some(session) = &mut self.input.insert {
            for _ in 0..cursor.col {
                session.typed.pop();
            }
        }
    }

    fn insert_move_left(&mut self) {
        let cursor = self.active_cursor();
        if cursor.col > 0 {
            if let Some(w) = self.window_mut(self.active_window) {
                w.cursor = Cursor {
                    line: cursor.line,
                    col: cursor.col - 1,
                };
                w.desired_col = None;
            }
        } else if cursor.line > 0 {
            let line = cursor.line - 1;
            let len = self.active_buffer().line_len(line);
            if let Some(w) = self.window_mut(self.active_window) {
                w.cursor = Cursor { line, col: len };
                w.desired_col = None;
            }
        }
    }

    fn insert_move_right(&mut self) {
        let cursor = self.active_cursor();
        let len = self.active_buffer().line_len(cursor.line);
        if cursor.col < len {
            if let Some(w) = self.window_mut(self.active_window) {
                w.cursor = Cursor {
                    line: cursor.line,
                    col: cursor.col + 1,
                };
                w.desired_col = None;
            }
        } else if cursor.line + 1 < self.active_buffer().line_count() {
            if let Some(w) = self.window_mut(self.active_window) {
                w.cursor = Cursor {
                    line: cursor.line + 1,
                    col: 0,
                };
                w.desired_col = None;
            }
        }
    }

    fn insert_move_up(&mut self) {
        if self.active_options().wrap && self.active_buffer().is_text() {
            self.move_visual_vertical(-1);
            return;
        }
        let cursor = self.active_cursor();
        if cursor.line == 0 {
            return;
        }
        let line = cursor.line - 1;
        let len = self.active_buffer().line_len(line);
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = Cursor {
                line,
                col: cursor.col.min(len),
            };
            w.desired_col = None;
        }
    }

    fn insert_move_down(&mut self) {
        if self.active_options().wrap && self.active_buffer().is_text() {
            self.move_visual_vertical(1);
            return;
        }
        let cursor = self.active_cursor();
        let last = self.active_buffer().line_count().saturating_sub(1);
        if cursor.line >= last {
            return;
        }
        let line = cursor.line + 1;
        let len = self.active_buffer().line_len(line);
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = Cursor {
                line,
                col: cursor.col.min(len),
            };
            w.desired_col = None;
        }
    }

    fn insert_move_home(&mut self) {
        let cursor = self.active_cursor();
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = Cursor {
                line: cursor.line,
                col: 0,
            };
            w.desired_col = None;
        }
    }

    fn insert_move_end(&mut self) {
        let cursor = self.active_cursor();
        let len = self.active_buffer().line_len(cursor.line);
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = Cursor {
                line: cursor.line,
                col: len,
            };
            w.desired_col = None;
        }
    }

    fn replace_char_at_cursor(&mut self, ch: char) {
        let cursor = self.active_cursor();
        let bid = self.active_buffer_id();
        let len = self.active_buffer().line_len(cursor.line);
        let off = self.active_buffer().char_offset(cursor.line, cursor.col);
        if cursor.col < len {
            let original = self
                .active_buffer()
                .line_chars(cursor.line)
                .get(cursor.col)
                .copied();
            if let Some(buf) = self.buffer_mut(bid) {
                buf.begin_group();
                buf.edit_range(off, off + 1, &ch.to_string());
            }
            if let Some(session) = &mut self.input.insert {
                session.replace_backups.push(original);
            }
        } else if let Some(buf) = self.buffer_mut(bid) {
            buf.begin_group();
            buf.edit_range(off, off, &ch.to_string());
            if let Some(session) = &mut self.input.insert {
                session.replace_backups.push(None);
            }
        }
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = Cursor {
                line: cursor.line,
                col: cursor.col + 1,
            };
            w.desired_col = None;
        }
        self.append_typed(&ch.to_string());
    }

    fn replace_backspace(&mut self) {
        let cursor = self.active_cursor();
        if cursor.col == 0 {
            self.insert_backspace();
            return;
        }
        let bid = self.active_buffer_id();
        let new_col = cursor.col - 1;
        let backup = self
            .input
            .insert
            .as_mut()
            .and_then(|s| s.replace_backups.pop());
        match backup {
            Some(Some(orig)) => {
                let off = self.active_buffer().char_offset(cursor.line, new_col);
                let end = self.active_buffer().char_offset(cursor.line, new_col + 1);
                if let Some(buf) = self.buffer_mut(bid) {
                    buf.begin_group();
                    buf.edit_range(off, end, &orig.to_string());
                }
                if let Some(w) = self.window_mut(self.active_window) {
                    w.cursor = Cursor {
                        line: cursor.line,
                        col: new_col,
                    };
                    w.desired_col = None;
                }
            }
            Some(None) => {
                let line_len = self.active_buffer().line_len(cursor.line);
                if new_col < line_len {
                    let off = self.active_buffer().char_offset(cursor.line, new_col);
                    let end = self.active_buffer().char_offset(cursor.line, new_col + 1);
                    if let Some(buf) = self.buffer_mut(bid) {
                        buf.begin_group();
                        buf.edit_range(off, end, "");
                    }
                }
                if let Some(w) = self.window_mut(self.active_window) {
                    w.cursor = Cursor {
                        line: cursor.line,
                        col: new_col,
                    };
                    w.desired_col = None;
                }
            }
            None => {
                self.insert_backspace();
            }
        }
        if let Some(session) = &mut self.input.insert {
            session.typed.pop();
        }
    }

    pub(crate) fn finish_insert(&mut self) {
        let Some(session) = self.input.insert.take() else {
            self.set_mode(Mode::Normal);
            return;
        };
        let bid = self.active_buffer_id();
        // Repeat inserted text for {count}i/a/I/A.
        if !session.replace
            && session.count > 1
            && !session.typed.is_empty()
            && matches!(
                session.entry,
                InsertEntry::LowerI
                    | InsertEntry::UpperI
                    | InsertEntry::LowerA
                    | InsertEntry::UpperA
            )
        {
            let cursor = self.active_cursor();
            let off = self.active_buffer().char_offset(cursor.line, cursor.col);
            let extra = session.typed.repeat(session.count - 1);
            if let Some(buf) = self.buffer_mut(bid) {
                buf.begin_group();
                buf.edit_range(off, off, &extra);
            }
            let end = off + session.typed.chars().count() * (session.count - 1);
            let new_cursor = {
                let buf = self.active_buffer();
                buf.clamp_insert(buf.cursor_at_offset(end))
            };
            if let Some(w) = self.window_mut(self.active_window) {
                w.cursor = new_cursor;
            }
        }
        // Replicate block change text on the other lines.
        if let Some(bc) = &session.block_change {
            let text = session.typed.clone();
            if !text.is_empty() && !text.contains('\n') {
                let mut line = bc.start_line + 1;
                while line <= bc.end_line {
                    let actual = line.min(self.active_buffer().line_count().saturating_sub(1));
                    let len = self.active_buffer().line_len(actual);
                    let col = bc.col.min(len);
                    let off = self.active_buffer().char_offset(actual, col);
                    if let Some(buf) = self.buffer_mut(bid) {
                        buf.begin_group();
                        buf.edit_range(off, off, &text);
                    }
                    line += 1;
                }
            }
        }
        if let Some(buf) = self.buffer_mut(bid) {
            buf.end_group();
        }
        let cursor = self.active_cursor();
        let new_cursor = {
            let buf = self.active_buffer();
            let line = cursor.line.min(buf.line_count().saturating_sub(1));
            let col = if cursor.col > 0 {
                cursor.col - 1
            } else {
                cursor.col
            };
            buf.clamp_normal(Cursor { line, col })
        };
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = new_cursor;
            w.desired_col = None;
        }
        self.input.pending = Pending::None;
        self.input.count = None;
        self.input.register = None;
        self.set_mode(Mode::Normal);
        self.emit(EditorEvent::BufferChanged { buffer: bid });
        self.ensure_cursor_visible(self.active_window);
    }

    pub(crate) fn handle_terminal_key(&mut self, key: KeyEvent) -> Vec<EditorAction> {
        let Some(tid) = self.current_terminal_id() else {
            self.set_mode(Mode::Normal);
            return Vec::new();
        };
        if self.input.pending == Pending::TerminalEscape {
            self.input.pending = Pending::None;
            if key.modifiers.ctrl && key.code == KeyCode::Char('n') {
                self.input.pending = Pending::None;
                self.set_mode(Mode::Normal);
                self.ensure_cursor_visible(self.active_window);
                return Vec::new();
            }
            if key.modifiers.ctrl && key.code == KeyCode::Char('o') {
                // Execute one normal-mode command then return to terminal.
                self.set_mode(Mode::Normal);
                return Vec::new();
            }
            return vec![EditorAction::TerminalInput {
                id: tid,
                keys: vec![KeyEvent::ctrl('\\'), key],
            }];
        }
        if key.modifiers.ctrl && matches!(key.code, KeyCode::Char('\\') | KeyCode::Char('4')) {
            self.input.pending = Pending::TerminalEscape;
            return Vec::new();
        }
        let _ = MessageLevel::Info;
        let _ = first_nonblank;
        vec![EditorAction::TerminalInput {
            id: tid,
            keys: vec![key],
        }]
    }
}
