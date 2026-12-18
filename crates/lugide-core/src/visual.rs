use crate::editor::{Editor, FindRepeat, Operator, Pending};
use crate::motions::{find_text_object, MotionSpec, OpRange};
use crate::normal::JumpDirection;
use crate::{Cursor, EditorAction, Mode, VisualKind, VisualSelection};
use lugide_input::{KeyCode, KeyEvent};

impl Editor {
    pub fn visual_selection(&self) -> Option<VisualSelection> {
        let Mode::Visual(kind) = self.mode else {
            return None;
        };
        let anchor = self.input.visual_anchor?;
        let cursor = self.active_cursor();
        Some(VisualSelection {
            kind,
            anchor,
            cursor,
        })
    }

    pub(crate) fn handle_visual_key(
        &mut self,
        key: KeyEvent,
        kind: VisualKind,
    ) -> Vec<EditorAction> {
        let mut actions = Vec::new();
        // Pending sub-states.
        match self.input.pending {
            Pending::Register => {
                if let KeyCode::Char(c) = key.code {
                    if c.is_ascii_alphanumeric() || matches!(c, '"' | '_' | '+' | '*' | '-') {
                        self.input.register = Some(c);
                    }
                }
                self.input.pending = Pending::None;
                return actions;
            }
            Pending::G => {
                self.input.pending = Pending::None;
                if matches!(key.code, KeyCode::Char('g')) {
                    let count = self.input.count.take();
                    let line = count.map(|n| n.saturating_sub(1)).unwrap_or(0);
                    self.move_motion(&MotionSpec::GotoLine { line }, 1);
                } else {
                    self.input.count = None;
                }
                return actions;
            }
            Pending::Find { forward, till } => {
                self.input.pending = Pending::None;
                if let KeyCode::Char(ch) = key.code {
                    if !key.modifiers.ctrl && !key.modifiers.alt {
                        self.input.last_find = Some(FindRepeat { forward, till, ch });
                        let count = self.input.count.take().unwrap_or(1);
                        self.move_motion(&MotionSpec::FindChar { forward, till, ch }, count);
                    }
                } else {
                    self.input.count = None;
                }
                return actions;
            }
            Pending::TextObject { around } => {
                self.input.pending = Pending::None;
                let object = match key.code {
                    KeyCode::Char(c) => c,
                    _ => {
                        self.input.count = None;
                        return actions;
                    }
                };
                let count = self.input.count.take().unwrap_or(1);
                let cursor = self.active_cursor();
                let range = {
                    let buf = self.active_buffer();
                    find_text_object(buf, cursor, around, object, count)
                };
                if let Some(range) = range {
                    if let Some((start, end)) = self.range_endpoints(range) {
                        self.input.visual_anchor = Some(start);
                        if let Some(w) = self.window_mut(self.active_window) {
                            w.cursor = end;
                            w.desired_col = None;
                        }
                        self.set_mode(Mode::Visual(VisualKind::Char));
                    }
                }
                self.ensure_cursor_visible(self.active_window);
                return actions;
            }
            Pending::ReplaceChar => {
                self.input.pending = Pending::None;
                if let KeyCode::Char(ch) = key.code {
                    if !key.modifiers.ctrl && !key.modifiers.alt {
                        self.visual_replace_char(ch, &mut actions);
                    }
                }
                self.input.count = None;
                return actions;
            }
            Pending::Z => {
                self.input.pending = Pending::None;
                let count = self.input.count.take();
                if matches!(key.code, KeyCode::Char('z')) {
                    let cursor = self.active_cursor();
                    let height = self
                        .window(self.active_window)
                        .map(|w| w.view_height)
                        .unwrap_or(22);
                    if let Some(w) = self.window_mut(self.active_window) {
                        w.top_line = cursor.line.saturating_sub(height / 2);
                    }
                }
                let _ = count;
                return actions;
            }
            _ => {}
        }

        if key.modifiers.ctrl && !key.modifiers.alt {
            if let KeyCode::Char(c) = key.code {
                match c.to_ascii_lowercase() {
                    'c' => {
                        self.exit_visual(false);
                        return actions;
                    }
                    'v' => {
                        if kind == VisualKind::Block {
                            self.exit_visual(false);
                        } else {
                            self.set_mode(Mode::Visual(VisualKind::Block));
                        }
                        return actions;
                    }
                    'd' | 'u' => {
                        let count = self.input.count.take().unwrap_or(1);
                        if c.eq_ignore_ascii_case(&'d') {
                            self.visual_scroll(1, count);
                        } else {
                            self.visual_scroll(-1, count);
                        }
                        return actions;
                    }
                    'r' => {
                        let count = self.input.count.take();
                        let _ = count;
                        return actions;
                    }
                    _ => return actions,
                }
            }
            if matches!(key.code, KeyCode::Esc) {
                self.exit_visual(false);
            }
            return actions;
        }

        if let KeyCode::Char(c) = key.code {
            if c.is_ascii_digit() && !(c == '0' && self.input.count.is_none()) {
                let d = c.to_digit(10).unwrap_or(0) as usize;
                let cur = self.input.count.unwrap_or(0);
                self.input.count = Some(cur.saturating_mul(10).saturating_add(d).min(100_000));
                return actions;
            }
        }
        if matches!(key.code, KeyCode::Char('"')) {
            self.input.pending = Pending::Register;
            return actions;
        }

        let count = self.input.count.take();
        let plain = !key.modifiers.ctrl && !key.modifiers.alt;
        match key.code {
            KeyCode::Esc => self.exit_visual(false),
            KeyCode::Left => {
                let count = count.unwrap_or(1);
                if key.modifiers.shift {
                    self.jump_move(JumpDirection::Left, count);
                } else {
                    self.move_motion(&MotionSpec::CharLeft, count);
                }
            }
            KeyCode::Right => {
                let count = count.unwrap_or(1);
                if key.modifiers.shift {
                    self.jump_move(JumpDirection::Right, count);
                } else {
                    self.move_motion(&MotionSpec::CharRight, count);
                }
            }
            KeyCode::Down => {
                let count = count.unwrap_or(1);
                if key.modifiers.shift {
                    self.jump_move(JumpDirection::Down, count);
                } else if self.active_options().wrap
                    && self.active_buffer().is_text()
                    && self.move_visual_vertical(count as isize)
                {
                } else {
                    self.move_motion(&MotionSpec::LineDown, count);
                }
            }
            KeyCode::Up => {
                let count = count.unwrap_or(1);
                if key.modifiers.shift {
                    self.jump_move(JumpDirection::Up, count);
                } else if self.active_options().wrap
                    && self.active_buffer().is_text()
                    && self.move_visual_vertical(-(count as isize))
                {
                } else {
                    self.move_motion(&MotionSpec::LineUp, count);
                }
            }
            KeyCode::Home => self.move_motion(&MotionSpec::LineStart, 1),
            KeyCode::End => self.move_motion(&MotionSpec::LineEnd, 1),
            KeyCode::PageDown => self.visual_page(1),
            KeyCode::PageUp => self.visual_page(-1),
            KeyCode::Char(c) if plain => match c {
                'h' => self.move_motion(&MotionSpec::CharLeft, count.unwrap_or(1)),
                'l' => self.move_motion(&MotionSpec::CharRight, count.unwrap_or(1)),
                'j' => {
                    let count = count.unwrap_or(1);
                    if self.active_options().wrap
                        && self.active_buffer().is_text()
                        && self.move_visual_vertical(count as isize)
                    {
                    } else {
                        self.move_motion(&MotionSpec::LineDown, count);
                    }
                }
                'k' => {
                    let count = count.unwrap_or(1);
                    if self.active_options().wrap
                        && self.active_buffer().is_text()
                        && self.move_visual_vertical(-(count as isize))
                    {
                    } else {
                        self.move_motion(&MotionSpec::LineUp, count);
                    }
                }
                '0' => self.move_motion(&MotionSpec::LineStart, 1),
                '^' => self.move_motion(&MotionSpec::FirstNonBlank, 1),
                '$' => self.move_motion(&MotionSpec::LineEnd, count.unwrap_or(1)),
                'w' => {
                    self.move_motion(&MotionSpec::WordForward { big: false }, count.unwrap_or(1))
                }
                'W' => self.move_motion(&MotionSpec::WordForward { big: true }, count.unwrap_or(1)),
                'b' => {
                    self.move_motion(&MotionSpec::WordBackward { big: false }, count.unwrap_or(1))
                }
                'B' => {
                    self.move_motion(&MotionSpec::WordBackward { big: true }, count.unwrap_or(1))
                }
                'e' => self.move_motion(&MotionSpec::WordEnd { big: false }, count.unwrap_or(1)),
                'E' => self.move_motion(&MotionSpec::WordEnd { big: true }, count.unwrap_or(1)),
                'G' => {
                    let line = count
                        .map(|n| n.saturating_sub(1))
                        .unwrap_or_else(|| self.active_buffer().line_count().saturating_sub(1));
                    self.move_motion(&MotionSpec::GotoLine { line }, 1);
                }
                'g' => {
                    self.input.pending = Pending::G;
                    self.input.count = count;
                }
                'H' => self.jump_move(JumpDirection::Left, count.unwrap_or(1)),
                'J' => self.jump_move(JumpDirection::Down, count.unwrap_or(1)),
                'K' => self.jump_move(JumpDirection::Up, count.unwrap_or(1)),
                'L' => self.jump_move(JumpDirection::Right, count.unwrap_or(1)),
                'M' => self.move_motion(&MotionSpec::ScreenMiddle, 1),
                '{' => self.move_motion(&MotionSpec::ParagraphBackward, 1),
                '}' => self.move_motion(&MotionSpec::ParagraphForward, 1),
                'f' => {
                    self.input.pending = Pending::Find {
                        forward: true,
                        till: false,
                    };
                    self.input.count = count;
                }
                'F' => {
                    self.input.pending = Pending::Find {
                        forward: false,
                        till: false,
                    };
                    self.input.count = count;
                }
                't' => {
                    self.input.pending = Pending::Find {
                        forward: true,
                        till: true,
                    };
                    self.input.count = count;
                }
                'T' => {
                    self.input.pending = Pending::Find {
                        forward: false,
                        till: true,
                    };
                    self.input.count = count;
                }
                ';' | ',' => {
                    if let Some(mut find) = self.input.last_find {
                        if c == ',' {
                            find.forward = !find.forward;
                        }
                        self.move_motion(
                            &MotionSpec::FindChar {
                                forward: find.forward,
                                till: find.till,
                                ch: find.ch,
                            },
                            count.unwrap_or(1),
                        );
                    }
                }
                'i' | 'a' => {
                    self.input.pending = Pending::TextObject { around: c == 'a' };
                    self.input.count = count;
                }
                'o' => {
                    let anchor = self.input.visual_anchor;
                    let cursor = self.active_cursor();
                    if let Some(a) = anchor {
                        if let Some(w) = self.window_mut(self.active_window) {
                            w.cursor = a;
                            w.desired_col = None;
                        }
                        self.input.visual_anchor = Some(cursor);
                        self.ensure_cursor_visible(self.active_window);
                    }
                }
                'O' => {
                    if kind == VisualKind::Block {
                        let anchor = self.input.visual_anchor;
                        let cursor = self.active_cursor();
                        if let Some(a) = anchor {
                            let new_anchor = Cursor {
                                line: a.line,
                                col: cursor.col,
                            };
                            let new_cursor = Cursor {
                                line: cursor.line,
                                col: a.col,
                            };
                            self.input.visual_anchor = Some(new_anchor);
                            if let Some(w) = self.window_mut(self.active_window) {
                                w.cursor = new_cursor;
                            }
                            self.ensure_cursor_visible(self.active_window);
                        }
                    }
                }
                'v' => {
                    if kind == VisualKind::Char {
                        self.exit_visual(false);
                    } else {
                        self.set_mode(Mode::Visual(VisualKind::Char));
                    }
                }
                'V' => {
                    if kind == VisualKind::Line {
                        self.exit_visual(false);
                    } else {
                        self.set_mode(Mode::Visual(VisualKind::Line));
                    }
                }
                'd' | 'x' => {
                    self.apply_visual_operator(Operator::Delete, count, &mut actions);
                }
                'c' | 's' => {
                    self.apply_visual_operator(Operator::Change, count, &mut actions);
                }
                'y' => {
                    self.apply_visual_operator(Operator::Yank, count, &mut actions);
                }
                'r' => {
                    self.input.pending = Pending::ReplaceChar;
                    self.input.count = count;
                }
                'p' | 'P' => {
                    self.visual_paste();
                }
                '~' => {
                    self.visual_toggle_case(&mut actions);
                }
                ':' => {
                    if let Some(sel) = self.visual_selection() {
                        self.input.last_visual = Some(sel);
                    }
                    self.input.visual_anchor = None;
                    self.input.count = None;
                    self.input.register = None;
                    self.enter_cmdline(crate::CmdlineKind::Ex, "'<,'>");
                }
                _ => {}
            },
            _ => {}
        }
        actions
    }

    fn exit_visual(&mut self, _keep_last: bool) {
        if let Some(sel) = self.visual_selection() {
            self.input.last_visual = Some(sel);
        }
        self.input.visual_anchor = None;
        self.input.pending = Pending::None;
        self.input.count = None;
        self.input.register = None;
        self.set_mode(Mode::Normal);
        self.ensure_cursor_visible(self.active_window);
    }

    fn visual_scroll(&mut self, direction: isize, count: usize) {
        let height = self
            .window(self.active_window)
            .map(|w| w.view_height)
            .unwrap_or(22)
            .max(1);
        let cursor = self.active_cursor();
        let folds = self.active_options().foldenable;
        let max_top = self.active_buffer().line_count().saturating_sub(height);
        let mut line = self
            .window(self.active_window)
            .map(|w| w.top_line)
            .unwrap_or(0);
        for _ in 0..count.max(1) {
            let next = if direction > 0 {
                self.active_buffer().next_visible_line(line, folds)
            } else {
                self.active_buffer().previous_visible_line(line, folds)
            };
            if let Some(next) = next {
                line = next;
            }
        }
        if direction > 0 {
            line = line.min(cursor.line);
        }
        line = line.min(max_top);
        line = self.active_buffer().snap_to_visible_line(line, folds);
        if let Some(w) = self.window_mut(self.active_window) {
            w.top_line = line;
        }
    }

    fn visual_page(&mut self, direction: isize) {
        let height = self
            .window(self.active_window)
            .map(|w| w.view_height)
            .unwrap_or(22)
            .max(1);
        let step = height.saturating_sub(1).max(1);
        let spec = if direction > 0 {
            MotionSpec::LineDown
        } else {
            MotionSpec::LineUp
        };
        self.move_motion(&spec, step);
    }

    fn range_endpoints(&self, range: OpRange) -> Option<(Cursor, Cursor)> {
        let buf = self.active_buffer();
        match range {
            OpRange::Chars { start, end } => {
                if start >= end {
                    return None;
                }
                let start_c = buf.clamp_normal(buf.cursor_at_offset(start));
                let end_c = buf.clamp_normal(buf.cursor_at_offset(end.saturating_sub(1)));
                Some((start_c, end_c))
            }
            OpRange::Lines {
                start_line,
                end_line,
            } => {
                let s = Cursor {
                    line: start_line,
                    col: 0,
                };
                let e = Cursor {
                    line: end_line,
                    col: buf.line_len(end_line).saturating_sub(1),
                };
                Some((s, buf.clamp_normal(e)))
            }
            OpRange::Block { .. } => None,
        }
    }

    pub(crate) fn visual_range(
        &self,
        kind: VisualKind,
        anchor: Cursor,
        cursor: Cursor,
    ) -> Option<OpRange> {
        let buf = self.active_buffer();
        let anchor = buf.clamp_normal(anchor);
        let cursor = buf.clamp_normal(cursor);
        match kind {
            VisualKind::Char => {
                let a_off = buf.char_offset(anchor.line, anchor.col);
                let c_off = buf.char_offset(cursor.line, cursor.col);
                let (start_off, end_pos) = if a_off <= c_off {
                    (a_off, cursor)
                } else {
                    (c_off, anchor)
                };
                let end_off = buf.char_offset(end_pos.line, end_pos.col)
                    + usize::from(end_pos.col < buf.line_len(end_pos.line));
                if end_off <= start_off {
                    None
                } else {
                    Some(OpRange::Chars {
                        start: start_off,
                        end: end_off,
                    })
                }
            }
            VisualKind::Line => {
                let start_line = anchor.line.min(cursor.line);
                let end_line = anchor.line.max(cursor.line);
                Some(OpRange::Lines {
                    start_line,
                    end_line,
                })
            }
            VisualKind::Block => {
                let start_line = anchor.line.min(cursor.line);
                let end_line = anchor.line.max(cursor.line);
                let start_col = anchor.col.min(cursor.col);
                let end_col = anchor.col.max(cursor.col) + 1;
                Some(OpRange::Block {
                    start_line,
                    end_line,
                    start_col,
                    end_col,
                })
            }
        }
    }

    fn apply_visual_operator(
        &mut self,
        op: Operator,
        _count: Option<usize>,
        actions: &mut Vec<EditorAction>,
    ) {
        let Mode::Visual(kind) = self.mode else {
            return;
        };
        let Some(anchor) = self.input.visual_anchor else {
            self.exit_visual(false);
            return;
        };
        let cursor = self.active_cursor();
        let register = self.input.register.take();
        let range = self.visual_range(kind, anchor, cursor);
        self.input.visual_anchor = None;
        self.input.pending = Pending::None;
        self.input.count = None;
        self.set_mode(Mode::Normal);
        if let Some(range) = range {
            self.run_operator(op, range, register, actions);
        }
        self.ensure_cursor_visible(self.active_window);
    }

    fn visual_paste(&mut self) {
        let Mode::Visual(kind) = self.mode else {
            return;
        };
        let Some(anchor) = self.input.visual_anchor else {
            self.exit_visual(false);
            return;
        };
        let cursor = self.active_cursor();
        let reg = self.input.register.take();
        if let Some(system @ ('+' | '*')) = reg {
            let selection = VisualSelection {
                kind,
                anchor,
                cursor,
            };
            self.exit_visual(false);
            self.pending_actions.push(EditorAction::ClipboardPaste {
                register: system,
                before: false,
                count: 1,
                visual: Some(selection),
            });
            return;
        }
        let Some(content) = self.registers.read(reg) else {
            self.exit_visual(false);
            return;
        };
        self.visual_paste_content(kind, anchor, cursor, content);
    }

    pub(crate) fn visual_paste_content(
        &mut self,
        kind: VisualKind,
        anchor: Cursor,
        cursor: Cursor,
        content: crate::registers::RegisterContent,
    ) {
        let Some(range) = self.visual_range(kind, anchor, cursor) else {
            self.exit_visual(false);
            return;
        };
        let bid = self.active_buffer_id();
        self.input.visual_anchor = None;
        self.input.pending = Pending::None;
        self.input.count = None;
        self.set_mode(Mode::Normal);
        let new_cursor = {
            let Some(buf) = self.buffer_mut(bid) else {
                return;
            };
            buf.begin_group();
            let cursor_after_delete = match range {
                OpRange::Chars { start, end } => {
                    buf.edit_range(start, end, "");
                    let len = buf.line_count().saturating_sub(1);
                    let c = buf.cursor_at_offset(start);
                    buf.clamp_normal(Cursor {
                        line: c.line.min(len),
                        col: c.col,
                    })
                }
                OpRange::Lines {
                    start_line,
                    end_line,
                } => {
                    crate::editing::delete_lines(buf, start_line, end_line);
                    let line = start_line.min(buf.line_count().saturating_sub(1));
                    Cursor { line, col: 0 }
                }
                OpRange::Block {
                    start_line,
                    end_line,
                    start_col,
                    end_col,
                } => {
                    for line in start_line..=end_line {
                        let len = buf.line_len(line);
                        let from = start_col.min(len);
                        let to = end_col.min(len).max(from);
                        if from < to {
                            let s = buf.char_offset(line, from);
                            let e = buf.char_offset(line, to);
                            buf.edit_range(s, e, "");
                        }
                    }
                    let line = start_line.min(buf.line_count().saturating_sub(1));
                    let len = buf.line_len(line);
                    let max_col = if len == 0 { 0 } else { len - 1 };
                    Cursor {
                        line,
                        col: start_col.min(max_col),
                    }
                }
            };
            if content.linewise {
                let line = cursor_after_delete
                    .line
                    .min(buf.line_count().saturating_sub(1));
                let off = buf.line_start_offset(line);
                let insert_text = if content.text.is_empty() {
                    "\n".to_string()
                } else {
                    format!("{}\n", content.text)
                };
                buf.edit_range(off, off, &insert_text);
                Cursor { line, col: 0 }
            } else if content.text.is_empty() {
                cursor_after_delete
            } else {
                let off = buf.char_offset(cursor_after_delete.line, cursor_after_delete.col);
                buf.edit_range(off, off, &content.text);
                let end = off + content.text.chars().count();
                if end == 0 {
                    cursor_after_delete
                } else {
                    buf.clamp_normal(buf.cursor_at_offset(end.saturating_sub(1)))
                }
            }
        };
        if let Some(buf) = self.buffer_mut(bid) {
            buf.end_group();
        }
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = new_cursor;
            w.desired_col = None;
        }
        self.ensure_cursor_visible(self.active_window);
    }

    fn visual_replace_char(&mut self, ch: char, actions: &mut Vec<EditorAction>) {
        let _ = actions;
        let Mode::Visual(kind) = self.mode else {
            return;
        };
        let Some(anchor) = self.input.visual_anchor else {
            return;
        };
        let cursor = self.active_cursor();
        let (start_line, end_line) = (anchor.line.min(cursor.line), anchor.line.max(cursor.line));
        let bid = self.active_buffer_id();
        let Some(buf) = self.buffer(bid) else {
            return;
        };
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        match kind {
            VisualKind::Char => {
                if let Some(OpRange::Chars { start, end }) = self.visual_range(kind, anchor, cursor)
                {
                    let text = buf.slice_chars(start, end);
                    let replaced: String = text
                        .chars()
                        .map(|c| if c == '\n' { '\n' } else { ch })
                        .collect();
                    edits.push((start, end, replaced));
                }
            }
            VisualKind::Block => {
                let start_col = anchor.col.min(cursor.col);
                let end_col = anchor.col.max(cursor.col);
                for line in start_line..=end_line {
                    let len = buf.line_len(line);
                    let from = start_col.min(len);
                    let to = (end_col + 1).min(len);
                    if from < to {
                        let start = buf.char_offset(line, from);
                        let end = buf.char_offset(line, to);
                        let replaced: String = std::iter::repeat_n(ch, to - from).collect();
                        edits.push((start, end, replaced));
                    }
                }
            }
            VisualKind::Line => {}
        }
        let buf = self.buffer_mut(bid);
        if let Some(buf) = buf {
            buf.begin_group();
            for (start, end, text) in edits {
                buf.edit_range(start, end, &text);
            }
            buf.end_group();
        }
        self.input.visual_anchor = None;
        self.set_mode(Mode::Normal);
        self.ensure_cursor_visible(self.active_window);
    }

    fn visual_toggle_case(&mut self, _actions: &mut Vec<EditorAction>) {
        let Mode::Visual(kind) = self.mode else {
            return;
        };
        let Some(anchor) = self.input.visual_anchor else {
            return;
        };
        let cursor = self.active_cursor();
        let bid = self.active_buffer_id();
        let Some(range) = self.visual_range(kind, anchor, cursor) else {
            return;
        };
        let edits: Vec<(usize, usize, String)> = match range {
            OpRange::Chars { start, end } => {
                let text = self.active_buffer().slice_chars(start, end);
                let toggled: String = text
                    .chars()
                    .map(|c| {
                        if c.is_lowercase() {
                            c.to_uppercase().collect::<String>()
                        } else if c.is_uppercase() {
                            c.to_lowercase().collect::<String>()
                        } else {
                            c.to_string()
                        }
                    })
                    .collect();
                vec![(start, end, toggled)]
            }
            OpRange::Lines {
                start_line,
                end_line,
            } => {
                let mut v = Vec::new();
                for line in start_line..=end_line {
                    let start = self.active_buffer().line_start_offset(line);
                    let end = self.active_buffer().line_end_offset(line);
                    let text = self.active_buffer().slice_chars(start, end);
                    let toggled: String = text
                        .chars()
                        .map(|c| {
                            if c.is_lowercase() {
                                c.to_uppercase().collect::<String>()
                            } else if c.is_uppercase() {
                                c.to_lowercase().collect::<String>()
                            } else {
                                c.to_string()
                            }
                        })
                        .collect();
                    v.push((start, end, toggled));
                }
                v
            }
            OpRange::Block { .. } => Vec::new(),
        };
        if let Some(buf) = self.buffer_mut(bid) {
            buf.begin_group();
            for (start, end, text) in edits {
                buf.edit_range(start, end, &text);
            }
            buf.end_group();
        }
        self.input.visual_anchor = None;
        self.set_mode(Mode::Normal);
        self.ensure_cursor_visible(self.active_window);
    }
}
