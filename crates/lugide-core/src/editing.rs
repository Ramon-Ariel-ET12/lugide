use crate::editor::{BlockChange, Editor, InsertEntry, Operator, Pending};
use crate::motions::OpRange;
use crate::{Buffer, Cursor, EditorAction, EditorEvent, MessageLevel};

impl Editor {
    pub(crate) fn run_operator(
        &mut self,
        op: Operator,
        range: OpRange,
        register: Option<char>,
        _actions: &mut Vec<EditorAction>,
    ) {
        let bid = self.active_buffer_id();
        if !self.active_buffer().is_text() {
            self.notify(
                MessageLevel::Error,
                "E382: Cannot edit a terminal buffer here",
            );
            return;
        }
        self.input.operator = None;
        self.input.count = None;
        self.input.pending = Pending::None;
        self.input.register = None;

        self.active_buffer_mut().begin_group();
        let mut insert_cursor: Option<Cursor> = None;
        let mut block_change: Option<BlockChange> = None;

        match range {
            OpRange::Lines {
                start_line,
                end_line,
            } => {
                let (sl, el, text, line_count) = {
                    let buf = self.active_buffer();
                    let count = buf.line_count();
                    let sl = start_line.min(count.saturating_sub(1));
                    let el = end_line.min(count.saturating_sub(1)).max(sl);
                    let mut text = String::new();
                    for (i, line) in (sl..=el).enumerate() {
                        if i > 0 {
                            text.push('\n');
                        }
                        if let Some(l) = buf.line(line) {
                            text.push_str(&l);
                        }
                    }
                    (sl, el, text, count)
                };
                let _ = line_count;
                match op {
                    Operator::Yank => {
                        self.record_register(register, text, true, true);
                    }
                    Operator::Delete | Operator::Change => {
                        self.record_register(register, text, true, false);
                        let old_cursor = self.active_cursor();
                        let buf = self.active_buffer_mut();
                        if op == Operator::Delete {
                            delete_lines(buf, sl, el);
                        } else {
                            change_lines(buf, sl, el);
                        }
                        let new_last = buf.line_count().saturating_sub(1);
                        if op == Operator::Delete {
                            let line = sl.min(new_last);
                            let len = buf.line_len(line);
                            let max_col = if len == 0 { 0 } else { len - 1 };
                            let c = Cursor {
                                line,
                                col: old_cursor.col.min(max_col),
                            };
                            if let Some(w) = self.window_mut(self.active_window) {
                                w.cursor = c;
                                w.desired_col = None;
                            }
                        } else {
                            let line = sl.min(new_last);
                            insert_cursor = Some(Cursor { line, col: 0 });
                        }
                    }
                }
            }
            OpRange::Chars { start, end } => {
                let (start, end, text) = {
                    let buf = self.active_buffer();
                    let len = buf.char_len();
                    let s = start.min(len);
                    let e = end.clamp(s, len);
                    let text = buf.slice_chars(s, e);
                    (s, e, text)
                };
                if start >= end && op != Operator::Change {
                    if let Some(buf) = self.buffer_mut(bid) {
                        buf.end_group();
                    }
                    self.ensure_cursor_visible(self.active_window);
                    return;
                }
                match op {
                    Operator::Yank => {
                        if !text.is_empty() {
                            self.record_register(register, text, false, true);
                        }
                    }
                    Operator::Delete | Operator::Change => {
                        if !text.is_empty() {
                            self.record_register(register, text, false, false);
                        }
                        let buf = self.active_buffer_mut();
                        if start < end {
                            buf.edit_range(start, end, "");
                        }
                        if op == Operator::Delete {
                            let c = buf.clamp_normal(buf.cursor_at_offset(start));
                            if let Some(w) = self.window_mut(self.active_window) {
                                w.cursor = c;
                                w.desired_col = None;
                            }
                        } else {
                            let c = buf.cursor_at_offset(start);
                            let c = buf.clamp_insert(c);
                            insert_cursor = Some(c);
                        }
                    }
                }
            }
            OpRange::Block {
                start_line,
                end_line,
                start_col,
                end_col,
            } => {
                let (sl, el) = {
                    let buf = self.active_buffer();
                    let count = buf.line_count();
                    let sl = start_line.min(count.saturating_sub(1));
                    let el = end_line.min(count.saturating_sub(1)).max(sl);
                    (sl, el)
                };
                let mut block_lines = Vec::new();
                {
                    let buf = self.active_buffer();
                    for line in sl..=el {
                        let chars = buf.line_chars(line);
                        let from = start_col.min(chars.len());
                        let to = end_col.min(chars.len()).max(from);
                        block_lines.push(chars[from..to].iter().collect::<String>());
                    }
                }
                let text = block_lines.join("\n");
                match op {
                    Operator::Yank => {
                        if !text.is_empty() {
                            self.record_register(register, text, false, true);
                        }
                    }
                    Operator::Delete | Operator::Change => {
                        if !text.is_empty() {
                            self.record_register(register, text, false, false);
                        }
                        let buf = self.active_buffer_mut();
                        for line in sl..=el {
                            let len = buf.line_len(line);
                            let from = start_col.min(len);
                            let to = end_col.min(len).max(from);
                            if from < to {
                                let start = buf.char_offset(line, from);
                                let end = buf.char_offset(line, to);
                                buf.edit_range(start, end, "");
                            }
                        }
                        let line = sl.min(buf.line_count().saturating_sub(1));
                        let len = buf.line_len(line);
                        if op == Operator::Delete {
                            let max_col = if len == 0 { 0 } else { len - 1 };
                            let c = Cursor {
                                line,
                                col: start_col.min(max_col),
                            };
                            if let Some(w) = self.window_mut(self.active_window) {
                                w.cursor = c;
                                w.desired_col = None;
                            }
                        } else {
                            let col = start_col.min(len);
                            insert_cursor = Some(Cursor { line, col });
                            block_change = Some(BlockChange {
                                start_line: sl,
                                end_line: el,
                                col: start_col,
                            });
                        }
                    }
                }
            }
        }

        if let Some(cursor) = insert_cursor {
            self.pending_block_change = block_change;
            if let Some(w) = self.window_mut(self.active_window) {
                w.cursor = cursor;
                w.desired_col = None;
            }
            self.enter_insert_at_cursor(InsertEntry::LowerI, 1);
        } else if let Some(buf) = self.buffer_mut(bid) {
            buf.end_group();
        }
        self.ensure_cursor_visible(self.active_window);
    }

    pub(crate) fn record_register(
        &mut self,
        register: Option<char>,
        text: String,
        linewise: bool,
        is_yank: bool,
    ) {
        self.registers
            .record(register, text.clone(), linewise, is_yank);
        if let Some(reg @ ('+' | '*')) = register {
            let clipboard_text = if linewise && !text.ends_with('\n') {
                format!("{text}\n")
            } else {
                text
            };
            self.pending_actions.push(EditorAction::ClipboardCopy {
                register: reg,
                text: clipboard_text,
                linewise,
            });
        }
    }

    pub(crate) fn paste(&mut self, before: bool, count: usize, _actions: &mut Vec<EditorAction>) {
        if !self.active_buffer().is_text() {
            self.notify(MessageLevel::Error, "E382: Cannot put in a terminal buffer");
            return;
        }
        let reg = self.input.register.take();
        if let Some(system @ ('+' | '*')) = reg {
            self.pending_actions.push(EditorAction::ClipboardPaste {
                register: system,
                before,
                count: count.max(1),
                visual: None,
            });
            return;
        }
        let Some(content) = self.registers.read(reg) else {
            return;
        };
        self.paste_content(before, count, content);
    }

    pub(crate) fn paste_content(
        &mut self,
        before: bool,
        count: usize,
        content: crate::registers::RegisterContent,
    ) {
        if !self.active_buffer().is_text() {
            return;
        }
        let count = count.max(1);
        let bid = self.active_buffer_id();
        let cursor = self.active_cursor();
        self.active_buffer_mut().begin_group();
        if content.linewise {
            let mut block = String::new();
            for copy in 0..count {
                if copy > 0 {
                    block.push('\n');
                }
                block.push_str(&content.text);
            }
            let insert_text = if before {
                format!("{block}\n")
            } else {
                format!("\n{block}")
            };
            let offset = {
                let buf = self.active_buffer();
                if before {
                    buf.line_start_offset(cursor.line)
                } else {
                    buf.line_end_offset(cursor.line)
                }
            };
            let is_append_at_end = !before && cursor.line + 1 >= self.active_buffer().line_count();
            if let Some(buf) = self.buffer_mut(bid) {
                buf.edit_range(offset, offset, &insert_text);
                if is_append_at_end {
                    let last_line = buf.line_count().saturating_sub(1);
                    // Opening a new line at the end of a no-eol file makes the previous line eol.
                    if !buf.eol() && count > 0 {
                        buf.set_eol(true);
                    }
                    let _ = last_line;
                }
            }
            let new_line = if before { cursor.line } else { cursor.line + 1 };
            let new_line = new_line.min(self.active_buffer().line_count().saturating_sub(1));
            if let Some(w) = self.window_mut(self.active_window) {
                w.cursor = Cursor {
                    line: new_line,
                    col: 0,
                };
                w.desired_col = None;
            }
        } else {
            let mut text = String::new();
            for _ in 0..count {
                text.push_str(&content.text);
            }
            if !text.is_empty() {
                let line_len = self.active_buffer().line_len(cursor.line);
                let insert_col = if before {
                    cursor.col.min(line_len)
                } else if line_len == 0 {
                    0
                } else {
                    (cursor.col + 1).min(line_len)
                };
                let (off, new_cursor) = {
                    let buf = self.active_buffer();
                    let off = buf.char_offset(cursor.line, insert_col);
                    let end = off + text.chars().count();
                    let len = buf.char_len();
                    let end = end.min(len);
                    let c = if end == 0 {
                        Cursor { line: 0, col: 0 }
                    } else {
                        buf.clamp_normal(buf.cursor_at_offset(end.saturating_sub(1)))
                    };
                    (off, c)
                };
                if let Some(buf) = self.buffer_mut(bid) {
                    buf.edit_range(off, off, &text);
                }
                if let Some(w) = self.window_mut(self.active_window) {
                    w.cursor = new_cursor;
                    w.desired_col = None;
                }
            }
        }
        if let Some(buf) = self.buffer_mut(bid) {
            buf.end_group();
        }
        self.ensure_cursor_visible(self.active_window);
    }

    /// Apply text fetched asynchronously from the system clipboard.
    pub fn apply_clipboard_paste(
        &mut self,
        register: char,
        before: bool,
        count: usize,
        visual: Option<crate::VisualSelection>,
        text: String,
    ) {
        if !self.active_buffer().is_text() {
            self.notify(
                MessageLevel::Error,
                "E382: Cannot paste into a terminal buffer",
            );
            return;
        }
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let (linewise, content_text) = if let Some(stripped) = normalized.strip_suffix('\n') {
            (true, stripped.to_string())
        } else {
            (false, normalized)
        };
        self.registers
            .record(Some(register), content_text.clone(), linewise, false);
        let content = crate::registers::RegisterContent {
            text: content_text,
            linewise,
        };
        if let Some(selection) = visual {
            self.visual_paste_content(selection.kind, selection.anchor, selection.cursor, content);
        } else {
            self.paste_content(before, count, content);
        }
    }

    pub(crate) fn join_lines(&mut self, count: usize, with_space: bool) {
        let bid = self.active_buffer_id();
        let cursor = self.active_cursor();
        let last = self.active_buffer().line_count().saturating_sub(1);
        let end_line = (cursor.line + count.max(2).saturating_sub(1)).min(last);
        if end_line <= cursor.line {
            return;
        }
        let (start_off, end_off, replacement, join_col) = {
            let buf = self.active_buffer();
            let mut result = buf.line(cursor.line).unwrap_or_default();
            let join_col = result.chars().count();
            for line in cursor.line + 1..=end_line {
                let next = buf.line(line).unwrap_or_default();
                let trimmed = next.trim_start();
                let last_char = result.chars().last();
                let need_space = with_space
                    && !result.is_empty()
                    && !trimmed.is_empty()
                    && !last_char.is_some_and(|c| c == ' ' || c == '\t');
                if need_space {
                    result.push(' ');
                }
                result.push_str(trimmed);
            }
            let start_off = buf.line_start_offset(cursor.line);
            let end_off = buf.line_end_offset(end_line);
            (start_off, end_off, result, join_col)
        };
        if let Some(buf) = self.buffer_mut(bid) {
            buf.begin_group();
            buf.edit_range(start_off, end_off, &replacement);
            buf.end_group();
        }
        let max_col = replacement.chars().count().saturating_sub(1);
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = Cursor {
                line: cursor.line,
                col: join_col.min(max_col),
            };
            w.desired_col = None;
        }
        self.ensure_cursor_visible(self.active_window);
    }

    pub(crate) fn join_lines_no_space(&mut self, count: usize) {
        self.join_lines(count, false);
    }

    pub(crate) fn delete_char_forward(&mut self, count: usize) {
        if !self.active_buffer().is_text() {
            return;
        }
        let cursor = self.active_cursor();
        let reg = self.input.register.take();
        let bid = self.active_buffer_id();
        let len = self.active_buffer().line_len(cursor.line);
        if cursor.col >= len {
            return;
        }
        let end_col = (cursor.col + count.max(1)).min(len);
        let (start_off, end_off, text) = {
            let buf = self.active_buffer();
            (
                buf.char_offset(cursor.line, cursor.col),
                buf.char_offset(cursor.line, end_col),
                buf.slice_chars(
                    buf.char_offset(cursor.line, cursor.col),
                    buf.char_offset(cursor.line, end_col),
                ),
            )
        };
        if text.is_empty() {
            return;
        }
        if let Some(buf) = self.buffer_mut(bid) {
            buf.begin_group();
            buf.edit_range(start_off, end_off, "");
            buf.end_group();
        }
        self.record_register(reg, text, false, false);
        let c = {
            let buf = self.active_buffer();
            buf.clamp_normal(buf.cursor_at_offset(start_off))
        };
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = c;
            w.desired_col = None;
        }
        self.ensure_cursor_visible(self.active_window);
    }

    pub(crate) fn delete_char_backward(&mut self, count: usize) {
        if !self.active_buffer().is_text() {
            return;
        }
        let cursor = self.active_cursor();
        let reg = self.input.register.take();
        if cursor.col == 0 {
            return;
        }
        let n = count.max(1).min(cursor.col);
        let start_col = cursor.col - n;
        let bid = self.active_buffer_id();
        let (start_off, end_off, text) = {
            let buf = self.active_buffer();
            let s = buf.char_offset(cursor.line, start_col);
            let e = buf.char_offset(cursor.line, cursor.col);
            (s, e, buf.slice_chars(s, e))
        };
        if let Some(buf) = self.buffer_mut(bid) {
            buf.begin_group();
            buf.edit_range(start_off, end_off, "");
            buf.end_group();
        }
        self.record_register(reg, text, false, false);
        let c = {
            let buf = self.active_buffer();
            let len = buf.line_len(cursor.line);
            Cursor {
                line: cursor.line,
                col: start_col.min(if len == 0 { 0 } else { len - 1 }),
            }
        };
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = c;
            w.desired_col = None;
        }
        self.ensure_cursor_visible(self.active_window);
    }

    pub(crate) fn substitute_chars(&mut self, count: usize) {
        if !self.active_buffer().is_text() {
            return;
        }
        let cursor = self.active_cursor();
        let len = self.active_buffer().line_len(cursor.line);
        if cursor.col >= len {
            self.input.register = None;
            self.enter_insert_at_cursor(InsertEntry::LowerI, 1);
            return;
        }
        let end_col = (cursor.col + count.max(1)).min(len);
        let (start_off, end_off) = {
            let buf = self.active_buffer();
            (
                buf.char_offset(cursor.line, cursor.col),
                buf.char_offset(cursor.line, end_col),
            )
        };
        let register = self.input.register.take();
        let range = OpRange::Chars {
            start: start_off,
            end: end_off,
        };
        self.run_operator(Operator::Change, range, register, &mut Vec::new());
    }

    pub(crate) fn undo_command(&mut self, count: usize) {
        let bid = self.active_buffer_id();
        if !self.active_buffer().is_text() {
            return;
        }
        let result = self.buffer_mut(bid).and_then(|b| b.undo(count));
        if let Some(n) = result {
            self.clamp_all_cursors();
            self.emit(EditorEvent::BufferChanged { buffer: bid });
            self.notify(MessageLevel::Info, format!("{n} change(s) undone"));
        } else {
            self.notify(MessageLevel::Info, "Already at oldest change");
        }
        self.input.pending = Pending::None;
        self.input.operator = None;
        self.input.count = None;
        self.input.register = None;
        self.ensure_cursor_visible(self.active_window);
    }

    pub(crate) fn redo_command(&mut self, count: usize) {
        let bid = self.active_buffer_id();
        if !self.active_buffer().is_text() {
            return;
        }
        let result = self.buffer_mut(bid).and_then(|b| b.redo(count));
        if let Some(n) = result {
            self.clamp_all_cursors();
            self.emit(EditorEvent::BufferChanged { buffer: bid });
            self.notify(MessageLevel::Info, format!("{n} change(s) redone"));
        } else {
            self.notify(MessageLevel::Info, "Already at newest change");
        }
        self.input.pending = Pending::None;
        self.input.operator = None;
        self.input.count = None;
        self.input.register = None;
        self.ensure_cursor_visible(self.active_window);
    }
}

pub(crate) fn delete_lines(buf: &mut Buffer, start_line: usize, end_line: usize) {
    let count = buf.line_count();
    if start_line >= count {
        return;
    }
    let s = start_line;
    let e = end_line.min(count.saturating_sub(1)).max(s);
    let len = buf.text.len_chars();
    let start = if e + 1 < count {
        buf.line_start_offset(s)
    } else if s == 0 {
        0
    } else {
        buf.line_start_offset(s).saturating_sub(1)
    };
    let end = if e + 1 < count {
        buf.line_start_offset(e + 1)
    } else {
        len
    };
    if start < end {
        buf.edit_range(start, end, "");
    }
}

pub(crate) fn change_lines(buf: &mut Buffer, start_line: usize, end_line: usize) {
    let count = buf.line_count();
    if start_line >= count {
        return;
    }
    let s = start_line;
    let e = end_line.min(count.saturating_sub(1)).max(s);
    if e + 1 < count {
        let start = buf.line_start_offset(s);
        let end = buf.line_start_offset(e + 1);
        buf.edit_range(start, end, "\n");
    } else {
        let len = buf.text.len_chars();
        let start = buf.line_start_offset(s).min(len);
        buf.edit_range(start, len, "");
    }
}
