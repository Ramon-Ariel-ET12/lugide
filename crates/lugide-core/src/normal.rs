use crate::editor::{Editor, FindRepeat, Operator, OperatorPending, Pending};
use crate::motions::{
    compute_motion, find_text_object, op_range_from_motion, word_under_cursor, MotionKind,
    MotionSpec, OpRange,
};
use crate::window::SplitDir;
use crate::{
    CmdlineKind, CommandLine, Cursor, EditorAction, MessageLevel, Mode, VisualKind, WindowId,
};
use lugide_input::{KeyCode, KeyEvent};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JumpDirection {
    Left,
    Right,
    Up,
    Down,
}

impl Editor {
    pub(crate) fn handle_normal_key(&mut self, key: KeyEvent) -> Vec<EditorAction> {
        let mut actions = Vec::new();
        if self.active_buffer().terminal_id().is_some()
            && self.mode == Mode::Normal
            && self.input.pending == Pending::None
        {
            if let Some(tid) = self.active_buffer().terminal_id() {
                if let KeyCode::Char(':') = key.code {
                    self.enter_cmdline(CmdlineKind::Ex, "");
                    return actions;
                }
                if key.modifiers.ctrl && key.code == KeyCode::Char('d') {
                    actions.push(EditorAction::TerminalScroll {
                        id: tid,
                        delta: -5,
                        to_bottom: false,
                    });
                    return actions;
                }
                if key.modifiers.ctrl && key.code == KeyCode::Char('u') {
                    actions.push(EditorAction::TerminalScroll {
                        id: tid,
                        delta: 5,
                        to_bottom: false,
                    });
                    return actions;
                }
                if !key.modifiers.ctrl && !key.modifiers.alt {
                    match key.code {
                        KeyCode::Char('i')
                        | KeyCode::Char('I')
                        | KeyCode::Char('a')
                        | KeyCode::Char('A')
                        | KeyCode::Enter => {
                            actions.extend(self.set_terminal_mode_from_normal());
                            return actions;
                        }
                        KeyCode::Char('j') | KeyCode::Down => {
                            actions.push(EditorAction::TerminalScroll {
                                id: tid,
                                delta: -1,
                                to_bottom: false,
                            });
                            return actions;
                        }
                        KeyCode::Char('k') | KeyCode::Up => {
                            actions.push(EditorAction::TerminalScroll {
                                id: tid,
                                delta: 1,
                                to_bottom: false,
                            });
                            return actions;
                        }
                        KeyCode::PageDown => {
                            actions.push(EditorAction::TerminalScroll {
                                id: tid,
                                delta: -10,
                                to_bottom: false,
                            });
                            return actions;
                        }
                        KeyCode::PageUp => {
                            actions.push(EditorAction::TerminalScroll {
                                id: tid,
                                delta: 10,
                                to_bottom: false,
                            });
                            return actions;
                        }
                        KeyCode::Char('G') => {
                            actions.push(EditorAction::TerminalScroll {
                                id: tid,
                                delta: 0,
                                to_bottom: true,
                            });
                            return actions;
                        }
                        _ => {}
                    }
                }
            }
        }
        if self.active_buffer().is_directory() {
            if let Some(actions) = self.handle_directory_normal_key(key) {
                return actions;
            }
        }
        if self.input.pending == Pending::None && self.input.operator.is_none() {
            let multicursor_key =
                key.modifiers.ctrl && matches!(key.code, KeyCode::Char('n' | 'N' | 'p' | 'P'));
            if self.multicursor.active() || multicursor_key {
                if let Some(actions) = self.handle_multicursor_normal_key(key) {
                    return actions;
                }
            }
        }
        // Esc cancels any active native prefix, operator, count, or register
        // prompt as a single complete cancellation and never reports a mapping
        // error or leaves stale operator state behind.
        if key.code == KeyCode::Esc
            && !key.modifiers.ctrl
            && !key.modifiers.alt
            && (self.input.pending != Pending::None
                || self.input.operator.is_some()
                || self.input.count.is_some()
                || self.input.register.is_some())
        {
            self.clear_normal_state();
            return actions;
        }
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
                    self.handle_motion_with_state(
                        &MotionSpec::GotoLine { line },
                        1,
                        false,
                        &mut actions,
                    );
                } else if matches!(key.code, KeyCode::Char('J')) {
                    let count = self.input.count.take().unwrap_or(2);
                    self.join_lines_no_space(count);
                } else if key.modifiers.ctrl
                    && !key.modifiers.alt
                    && matches!(key.code, KeyCode::Char('j'))
                {
                    let count = self.input.count.take().unwrap_or(2);
                    self.join_lines(count, true);
                } else if matches!(key.code, KeyCode::Char('H')) {
                    let count = self.input.count.take().unwrap_or(1);
                    self.move_motion(&MotionSpec::ScreenTop, count);
                } else if matches!(key.code, KeyCode::Char('M')) {
                    self.input.count = None;
                    self.move_motion(&MotionSpec::ScreenMiddle, 1);
                } else if matches!(key.code, KeyCode::Char('L')) {
                    let count = self.input.count.take().unwrap_or(1);
                    self.move_motion(&MotionSpec::ScreenBottom, count);
                } else if matches!(key.code, KeyCode::Char('j' | 'k')) {
                    let count = self.input.count.take().unwrap_or(1) as isize;
                    let delta = if matches!(key.code, KeyCode::Char('j')) {
                        count
                    } else {
                        -count
                    };
                    self.move_visual_vertical(delta);
                } else {
                    self.input.count = None;
                }
                return actions;
            }
            Pending::Z => {
                self.input.pending = Pending::None;
                self.input.count = None;
                let cursor = self.active_cursor();
                let height = self
                    .window(self.active_window)
                    .map(|w| w.view_height)
                    .unwrap_or(22);
                let fold_enabled = self.active_options().foldenable;
                let mut move_to: Option<usize> = None;
                let max_line = self.active_buffer().line_count().saturating_sub(1);
                match key.code {
                    KeyCode::Char('z') => {
                        let top = cursor.line.saturating_sub(height / 2).min(max_line);
                        let top = self.active_buffer().snap_to_visible_line(top, fold_enabled);
                        if let Some(w) = self.window_mut(self.active_window) {
                            w.top_line = top;
                        }
                    }
                    KeyCode::Char('t') => {
                        let top = self
                            .active_buffer()
                            .snap_to_visible_line(cursor.line, fold_enabled);
                        if let Some(w) = self.window_mut(self.active_window) {
                            w.top_line = top;
                        }
                    }
                    KeyCode::Char('b') => {
                        let top = cursor
                            .line
                            .saturating_sub(height.saturating_sub(1))
                            .min(max_line);
                        let top = self.active_buffer().snap_to_visible_line(top, fold_enabled);
                        if let Some(w) = self.window_mut(self.active_window) {
                            w.top_line = top;
                        }
                    }
                    KeyCode::Char('a') if fold_enabled => {
                        if let Some(fold) = self.active_buffer().fold_at(cursor.line) {
                            let was_closed = self.active_buffer().is_folded_start(fold.start_line);
                            self.active_buffer_mut().toggle_fold_at(cursor.line);
                            if !was_closed && cursor.line > fold.start_line {
                                move_to = Some(fold.start_line);
                            }
                        }
                    }
                    KeyCode::Char('o') if fold_enabled => {
                        self.active_buffer_mut().open_fold_at(cursor.line);
                    }
                    KeyCode::Char('c') if fold_enabled => {
                        if let Some(fold) = self.active_buffer().fold_at(cursor.line) {
                            self.active_buffer_mut().close_fold_at(cursor.line);
                            move_to = Some(fold.start_line);
                        }
                    }
                    KeyCode::Char('R') if fold_enabled => {
                        self.active_buffer_mut().open_all_folds();
                    }
                    KeyCode::Char('M') if fold_enabled => {
                        self.active_buffer_mut().close_all_folds();
                        if let Some(fold) = self.active_buffer().hidden_fold_covering(cursor.line) {
                            move_to = Some(fold.start_line);
                        }
                    }
                    KeyCode::Char('j') if fold_enabled => {
                        if let Some(next) = self
                            .active_buffer()
                            .syntax_folds()
                            .into_iter()
                            .map(|fold| fold.start_line)
                            .find(|start| *start > cursor.line)
                        {
                            move_to = Some(next);
                        }
                    }
                    KeyCode::Char('k') if fold_enabled => {
                        if let Some(prev) = self
                            .active_buffer()
                            .syntax_folds()
                            .into_iter()
                            .map(|fold| fold.start_line)
                            .filter(|start| *start < cursor.line)
                            .max()
                        {
                            move_to = Some(prev);
                        }
                    }
                    _ => {}
                }
                if let Some(line) = move_to {
                    if let Some(w) = self.window_mut(self.active_window) {
                        w.cursor = Cursor { line, col: 0 };
                        w.desired_col = None;
                    }
                    self.ensure_cursor_visible(self.active_window);
                }
                return actions;
            }
            Pending::Find { forward, till } => {
                self.input.pending = Pending::None;
                if let KeyCode::Char(ch) = key.code {
                    if !self.modifiers_plain(&key) {
                        self.input.count = None;
                        return actions;
                    }
                    self.input.last_find = Some(FindRepeat { forward, till, ch });
                    let motion_count = self.input.count.take().unwrap_or(1);
                    let spec = MotionSpec::FindChar { forward, till, ch };
                    self.handle_motion_with_state(&spec, motion_count, false, &mut actions);
                } else {
                    self.input.count = None;
                }
                return actions;
            }
            Pending::ReplaceChar => {
                self.input.pending = Pending::None;
                if let KeyCode::Char(ch) = key.code {
                    if self.modifiers_plain(&key) {
                        let count = self.input.count.take().unwrap_or(1);
                        self.replace_chars(ch, count);
                        self.input.register = None;
                        self.ensure_cursor_visible(self.active_window);
                    } else {
                        self.input.count = None;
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
                        self.input.operator = None;
                        self.input.count = None;
                        return actions;
                    }
                };
                let Some(op) = self.input.operator.take() else {
                    self.input.count = None;
                    return actions;
                };
                let motion_count = self.input.count.take().unwrap_or(1);
                let total = op.count.saturating_mul(motion_count.max(1)).max(1);
                let cursor = self.active_cursor();
                let range = {
                    let buf = self.active_buffer();
                    find_text_object(buf, cursor, around, object, total)
                };
                if let Some(range) = range {
                    self.run_operator(op.op, range, op.register, &mut actions);
                }
                self.ensure_cursor_visible(self.active_window);
                return actions;
            }
            Pending::Window => {
                self.input.pending = Pending::None;
                self.handle_window_command(key, &mut actions);
                self.input.count = None;
                return actions;
            }
            Pending::MacroRecord => {
                self.input.pending = Pending::None;
                self.input.count = None;
                if let KeyCode::Char(register) = key.code {
                    if !key.modifiers.ctrl && !key.modifiers.alt {
                        self.start_macro_recording(register);
                    }
                } else {
                    self.notify(MessageLevel::Error, "E354: Invalid register name");
                }
                return actions;
            }
            Pending::MacroReplay => {
                self.input.pending = Pending::None;
                let count = self.input.count.take().unwrap_or(1);
                if let KeyCode::Char(register) = key.code {
                    if !key.modifiers.ctrl && !key.modifiers.alt {
                        self.play_macro(register, count, &mut actions);
                    }
                } else {
                    self.notify(MessageLevel::Error, "E354: Invalid register name");
                }
                return actions;
            }
            Pending::InsertRegister | Pending::TerminalEscape | Pending::None => {}
        }

        // Plain and ctrl keys in Normal mode.
        if key.modifiers.ctrl && !key.modifiers.alt {
            if let KeyCode::Char(c) = key.code {
                match c.to_ascii_lowercase() {
                    'd' => {
                        self.input.count = None;
                        self.input.register = None;
                        self.half_page(1);
                        return actions;
                    }
                    'u' => {
                        self.input.count = None;
                        self.input.register = None;
                        self.half_page(-1);
                        return actions;
                    }
                    'r' => {
                        let count = self.input.count.take().unwrap_or(1);
                        self.input.register = None;
                        self.redo_command(count);
                        return actions;
                    }
                    'w' => {
                        self.input.count = None;
                        self.input.register = None;
                        self.input.pending = Pending::Window;
                        return actions;
                    }
                    'v' => {
                        self.enter_visual(VisualKind::Block);
                        return actions;
                    }
                    'l' | '[' => {
                        self.input.count = None;
                        self.input.pending = Pending::None;
                        self.input.operator = None;
                        return actions;
                    }
                    _ => {
                        self.input.count = None;
                        self.input.pending = Pending::None;
                        return actions;
                    }
                }
            }
            if matches!(key.code, KeyCode::Esc) {
                self.clear_normal_state();
                return actions;
            }
            return actions;
        }
        if key.modifiers.alt {
            self.clear_normal_state();
            return actions;
        }

        // Counts (0 alone is a motion).
        if let KeyCode::Char(c) = key.code {
            if c.is_ascii_digit() && !(c == '0' && self.input.count.is_none()) {
                let d = c.to_digit(10).unwrap_or(0) as usize;
                let cur = self.input.count.unwrap_or(0);
                self.input.count = Some(cur.saturating_mul(10).saturating_add(d).min(100_000));
                return actions;
            }
        }

        // Register prefix.
        if matches!(key.code, KeyCode::Char('"')) {
            self.input.pending = Pending::Register;
            return actions;
        }

        // Operator pending state.
        if let Some(op) = self.input.operator {
            return self.handle_operator_pending_key(key, op, actions);
        }

        match key.code {
            KeyCode::Esc => {
                self.clear_normal_state();
            }
            KeyCode::Left => {
                let count = self.input.count.take().unwrap_or(1);
                if key.modifiers.shift {
                    self.jump_move(JumpDirection::Left, count);
                } else {
                    self.move_motion(&MotionSpec::CharLeft, count);
                }
            }
            KeyCode::Right => {
                let count = self.input.count.take().unwrap_or(1);
                if key.modifiers.shift {
                    self.jump_move(JumpDirection::Right, count);
                } else {
                    self.move_motion(&MotionSpec::CharRight, count);
                }
            }
            KeyCode::Up => {
                let count = self.input.count.take().unwrap_or(1);
                if key.modifiers.shift {
                    self.jump_move(JumpDirection::Up, count);
                } else {
                    self.move_vertical(-1, count as isize);
                }
            }
            KeyCode::Down => {
                let count = self.input.count.take().unwrap_or(1);
                if key.modifiers.shift {
                    self.jump_move(JumpDirection::Down, count);
                } else {
                    self.move_vertical(1, count as isize);
                }
            }
            KeyCode::Home => {
                self.input.count = None;
                self.move_motion(&MotionSpec::LineStart, 1);
            }
            KeyCode::End => {
                self.input.count = None;
                self.move_motion(&MotionSpec::LineEnd, 1);
            }
            KeyCode::PageDown => {
                self.input.count = None;
                self.page_move(1);
            }
            KeyCode::PageUp => {
                self.input.count = None;
                self.page_move(-1);
            }
            KeyCode::Char(c) => {
                let count = self.input.count.take();
                match c {
                    'h' => self.move_motion(&MotionSpec::CharLeft, count.unwrap_or(1)),
                    'l' => self.move_motion(&MotionSpec::CharRight, count.unwrap_or(1)),
                    'j' => self.move_vertical(1, count.unwrap_or(1) as isize),
                    'k' => self.move_vertical(-1, count.unwrap_or(1) as isize),
                    '0' => self.move_motion(&MotionSpec::LineStart, 1),
                    '^' => self.move_motion(&MotionSpec::FirstNonBlank, 1),
                    '$' => self.move_motion(&MotionSpec::LineEnd, count.unwrap_or(1)),
                    'w' => self
                        .move_motion(&MotionSpec::WordForward { big: false }, count.unwrap_or(1)),
                    'W' => {
                        self.move_motion(&MotionSpec::WordForward { big: true }, count.unwrap_or(1))
                    }
                    'b' => self
                        .move_motion(&MotionSpec::WordBackward { big: false }, count.unwrap_or(1)),
                    'B' => self
                        .move_motion(&MotionSpec::WordBackward { big: true }, count.unwrap_or(1)),
                    'e' => {
                        self.move_motion(&MotionSpec::WordEnd { big: false }, count.unwrap_or(1))
                    }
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
                    'z' => {
                        self.input.pending = Pending::Z;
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
                            self.handle_motion_with_state(
                                &MotionSpec::FindChar {
                                    forward: find.forward,
                                    till: find.till,
                                    ch: find.ch,
                                },
                                count.unwrap_or(1),
                                false,
                                &mut actions,
                            );
                        }
                    }
                    'd' => {
                        self.input.operator = Some(OperatorPending {
                            op: Operator::Delete,
                            count: count.unwrap_or(1),
                            register: self.input.register.take(),
                        });
                    }
                    'c' => {
                        self.input.operator = Some(OperatorPending {
                            op: Operator::Change,
                            count: count.unwrap_or(1),
                            register: self.input.register.take(),
                        });
                    }
                    'y' => {
                        self.input.operator = Some(OperatorPending {
                            op: Operator::Yank,
                            count: count.unwrap_or(1),
                            register: self.input.register.take(),
                        });
                    }
                    'Y' => {
                        let reg = self.input.register.take();
                        self.yank_to_end_of_line(reg, &mut actions);
                    }
                    'i' => {
                        self.enter_insert(crate::editor::InsertEntry::LowerI, count.unwrap_or(1));
                    }
                    'I' => {
                        self.enter_insert(crate::editor::InsertEntry::UpperI, count.unwrap_or(1));
                    }
                    'a' => {
                        self.enter_insert(crate::editor::InsertEntry::LowerA, count.unwrap_or(1));
                    }
                    'A' => {
                        self.enter_insert(crate::editor::InsertEntry::UpperA, count.unwrap_or(1));
                    }
                    'o' => {
                        self.enter_insert(
                            crate::editor::InsertEntry::OpenBelow,
                            count.unwrap_or(1),
                        );
                    }
                    'O' => {
                        self.enter_insert(
                            crate::editor::InsertEntry::OpenAbove,
                            count.unwrap_or(1),
                        );
                    }
                    'R' => {
                        self.input.register = None;
                        self.enter_replace();
                    }
                    'r' => {
                        self.input.pending = Pending::ReplaceChar;
                        self.input.count = count;
                    }
                    'x' => {
                        self.delete_char_forward(count.unwrap_or(1));
                    }
                    'X' => {
                        self.delete_char_backward(count.unwrap_or(1));
                    }
                    's' => {
                        self.substitute_chars(count.unwrap_or(1));
                    }
                    'S' => {
                        let cur = self.active_cursor();
                        let last = self.active_buffer().line_count().saturating_sub(1);
                        let end = (cur.line + count.unwrap_or(1).saturating_sub(1)).min(last);
                        let range = OpRange::Lines {
                            start_line: cur.line,
                            end_line: end,
                        };
                        let reg = self.input.register.take();
                        self.run_operator(Operator::Change, range, reg, &mut actions);
                    }
                    'p' | 'P' => {
                        let before = c == 'P';
                        self.paste(before, count.unwrap_or(1), &mut actions);
                    }
                    'u' => {
                        let n = count.unwrap_or(1);
                        self.undo_command(n);
                    }
                    'U' => {}
                    '.' => {
                        self.repeat_last_change(count, &mut actions);
                    }
                    'q' => {
                        self.input.count = None;
                        self.input.pending = Pending::MacroRecord;
                    }
                    '@' => {
                        self.input.pending = Pending::MacroReplay;
                        self.input.count = count;
                    }
                    'v' => self.enter_visual(VisualKind::Char),
                    'V' => self.enter_visual(VisualKind::Line),
                    ':' => self.enter_cmdline(CmdlineKind::Ex, ""),
                    '/' => self.enter_cmdline(CmdlineKind::SearchForward, ""),
                    '?' => self.enter_cmdline(CmdlineKind::SearchBackward, ""),
                    'n' | 'N' => {
                        let forward = if c == 'n' {
                            self.search.last_forward
                        } else {
                            !self.search.last_forward
                        };
                        self.search_repeat(forward, count.unwrap_or(1));
                    }
                    '*' | '#' => {
                        self.star_search(c == '*');
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        actions
    }

    fn modifiers_plain(&self, key: &KeyEvent) -> bool {
        !key.modifiers.ctrl && !key.modifiers.alt
    }

    pub(crate) fn clear_normal_state(&mut self) {
        self.input.pending = Pending::None;
        self.input.count = None;
        self.input.register = None;
        self.input.operator = None;
    }

    fn handle_operator_pending_key(
        &mut self,
        key: KeyEvent,
        op: OperatorPending,
        mut actions: Vec<EditorAction>,
    ) -> Vec<EditorAction> {
        if key.modifiers.ctrl && !key.modifiers.alt {
            if matches!(key.code, KeyCode::Esc) {
                self.clear_normal_state();
                return actions;
            }
            self.clear_normal_state();
            return actions;
        }
        if key.modifiers.alt {
            self.clear_normal_state();
            return actions;
        }
        match key.code {
            KeyCode::Esc => {
                self.clear_normal_state();
                return actions;
            }
            KeyCode::Char(c) if c.is_ascii_digit() => {
                if !(c == '0' && self.input.count.is_none()) {
                    let d = c.to_digit(10).unwrap_or(0) as usize;
                    let cur = self.input.count.unwrap_or(0);
                    self.input.count = Some(cur.saturating_mul(10).saturating_add(d).min(100_000));
                    return actions;
                }
            }
            KeyCode::Char(d @ ('d' | 'c' | 'y')) => {
                let doubled = matches!(
                    (op.op, d),
                    (Operator::Delete, 'd') | (Operator::Change, 'c') | (Operator::Yank, 'y')
                );
                self.input.operator = None;
                if doubled {
                    let motion_count = self.input.count.take().unwrap_or(1);
                    let total = op.count.saturating_mul(motion_count.max(1)).max(1);
                    let cur = self.active_cursor();
                    let last = self.active_buffer().line_count().saturating_sub(1);
                    let end = (cur.line + total.saturating_sub(1)).min(last);
                    let range = OpRange::Lines {
                        start_line: cur.line,
                        end_line: end,
                    };
                    self.run_operator(op.op, range, op.register, &mut actions);
                } else {
                    self.input.count = None;
                }
                return actions;
            }
            KeyCode::Char('i') | KeyCode::Char('a') => {
                self.input.pending = Pending::TextObject {
                    around: matches!(key.code, KeyCode::Char('a')),
                };
                return actions;
            }
            KeyCode::Char('g') => {
                self.input.pending = Pending::G;
                return actions;
            }
            KeyCode::Char('z') => {
                self.clear_normal_state();
                return actions;
            }
            KeyCode::Char('f') => {
                self.input.pending = Pending::Find {
                    forward: true,
                    till: false,
                };
                return actions;
            }
            KeyCode::Char('F') => {
                self.input.pending = Pending::Find {
                    forward: false,
                    till: false,
                };
                return actions;
            }
            KeyCode::Char('t') => {
                self.input.pending = Pending::Find {
                    forward: true,
                    till: true,
                };
                return actions;
            }
            KeyCode::Char('T') => {
                self.input.pending = Pending::Find {
                    forward: false,
                    till: true,
                };
                return actions;
            }
            _ => {}
        }

        // Motion keys with operator pending.
        let explicit_count = self.input.count;
        let motion_count = self.input.count.take().unwrap_or(1);
        let total = op.count.saturating_mul(motion_count.max(1)).max(1);
        let cursor = self.active_cursor();
        let spec = match key.code {
            KeyCode::Left | KeyCode::Char('h') => Some(MotionSpec::CharLeft),
            KeyCode::Right | KeyCode::Char('l') => Some(MotionSpec::CharRight),
            KeyCode::Down | KeyCode::Char('j') => Some(MotionSpec::LineDown),
            KeyCode::Up | KeyCode::Char('k') => Some(MotionSpec::LineUp),
            KeyCode::Home | KeyCode::Char('0') => Some(MotionSpec::LineStart),
            KeyCode::Char('^') => Some(MotionSpec::FirstNonBlank),
            KeyCode::Char('$') | KeyCode::End => Some(MotionSpec::LineEnd),
            KeyCode::Char('w') => {
                let on_word = self
                    .active_buffer()
                    .line_chars(cursor.line)
                    .get(cursor.col)
                    .is_some_and(|ch| !ch.is_whitespace());
                if op.op == Operator::Change && on_word {
                    Some(MotionSpec::WordEnd { big: false })
                } else {
                    Some(MotionSpec::WordForward { big: false })
                }
            }
            KeyCode::Char('W') => {
                let on_word = self
                    .active_buffer()
                    .line_chars(cursor.line)
                    .get(cursor.col)
                    .is_some_and(|ch| !ch.is_whitespace());
                if op.op == Operator::Change && on_word {
                    Some(MotionSpec::WordEnd { big: true })
                } else {
                    Some(MotionSpec::WordForward { big: true })
                }
            }
            KeyCode::Char('b') => Some(MotionSpec::WordBackward { big: false }),
            KeyCode::Char('B') => Some(MotionSpec::WordBackward { big: true }),
            KeyCode::Char('e') => Some(MotionSpec::WordEnd { big: false }),
            KeyCode::Char('E') => Some(MotionSpec::WordEnd { big: true }),
            KeyCode::Char('G') => Some(MotionSpec::GotoLine {
                line: if let Some(n) = explicit_count {
                    n.saturating_sub(1)
                } else {
                    self.active_buffer().line_count().saturating_sub(1)
                },
            }),
            KeyCode::Char('H') => Some(MotionSpec::ScreenTop),
            KeyCode::Char('M') => Some(MotionSpec::ScreenMiddle),
            KeyCode::Char('L') => Some(MotionSpec::ScreenBottom),
            KeyCode::Char('{') => Some(MotionSpec::ParagraphBackward),
            KeyCode::Char('}') => Some(MotionSpec::ParagraphForward),
            KeyCode::Char(';') | KeyCode::Char(',') => {
                if let Some(mut find) = self.input.last_find {
                    if matches!(key.code, KeyCode::Char(',')) {
                        find.forward = !find.forward;
                    }
                    Some(MotionSpec::FindChar {
                        forward: find.forward,
                        till: find.till,
                        ch: find.ch,
                    })
                } else {
                    None
                }
            }
            _ => None,
        };
        self.input.operator = None;
        if let Some(spec) = spec {
            self.apply_operator_motion(
                op.op,
                &spec,
                total,
                op.register,
                matches!(
                    spec,
                    MotionSpec::ParagraphBackward | MotionSpec::ParagraphForward
                ),
                &mut actions,
            );
        }
        self.ensure_cursor_visible(self.active_window);
        actions
    }

    pub(crate) fn move_motion(&mut self, spec: &MotionSpec, count: usize) {
        let (top, height) = self
            .window(self.active_window)
            .map(|w| (w.top_line, w.view_height))
            .unwrap_or((0, 22));
        let cursor = self.active_cursor();
        let Some(motion) = compute_motion(self.active_buffer(), cursor, top, height, spec, count)
        else {
            return;
        };
        let bid = self.active_buffer_id();
        let desired_window = self.window(self.active_window).and_then(|w| w.desired_col);
        let mut target = motion.target;
        let mut new_desired: Option<usize> = None;
        if matches!(spec, MotionSpec::LineUp | MotionSpec::LineDown) {
            let desired = desired_window.unwrap_or(cursor.col);
            let len = self
                .buffer(bid)
                .map(|b| b.line_len(target.line))
                .unwrap_or(0);
            let max_col = if len == 0 { 0 } else { len - 1 };
            target.col = desired.min(max_col);
            new_desired = Some(desired);
        }
        let clamped = self
            .buffer(bid)
            .map(|b| b.clamp_normal(target))
            .unwrap_or(target);
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = clamped;
            w.desired_col = new_desired;
        }
        self.ensure_cursor_visible(self.active_window);
    }

    pub(crate) fn jump_move(&mut self, direction: JumpDirection, count: usize) {
        if !self.active_buffer().is_text() {
            return;
        }
        let options = self.active_options();
        let step = options.jumpstep.max(1).saturating_mul(count.max(1));
        let cursor = self.active_cursor();
        match direction {
            JumpDirection::Left | JumpDirection::Right => {
                let max_col = {
                    let len = self.active_buffer().line_len(cursor.line);
                    if matches!(self.mode, Mode::Insert | Mode::Replace) {
                        len
                    } else if len == 0 {
                        0
                    } else {
                        len - 1
                    }
                };
                let target_col = match direction {
                    JumpDirection::Left => cursor.col.saturating_sub(step),
                    JumpDirection::Right => cursor.col.saturating_add(step).min(max_col),
                    _ => unreachable!(),
                };
                if let Some(window) = self.window_mut(self.active_window) {
                    window.cursor.col = target_col;
                    window.desired_col = None;
                }
            }
            JumpDirection::Up | JumpDirection::Down => {
                let folds = options.foldenable;
                let desired = self
                    .window(self.active_window)
                    .and_then(|window| window.desired_col)
                    .unwrap_or(cursor.col);
                let mut line = self
                    .active_buffer()
                    .snap_to_visible_line(cursor.line, folds);
                let mut moved = 0usize;
                let guard = self.active_buffer().line_count().saturating_add(2);
                while moved < step {
                    let next = if direction == JumpDirection::Down {
                        self.active_buffer().next_visible_line(line, folds)
                    } else {
                        self.active_buffer().previous_visible_line(line, folds)
                    };
                    let Some(next_line) = next else {
                        break;
                    };
                    if next_line == line {
                        break;
                    }
                    line = next_line;
                    moved += 1;
                    if moved > guard {
                        break;
                    }
                }
                let len = self.active_buffer().line_len(line);
                let max_col = if matches!(self.mode, Mode::Insert | Mode::Replace) {
                    len
                } else if len == 0 {
                    0
                } else {
                    len - 1
                };
                if let Some(window) = self.window_mut(self.active_window) {
                    window.cursor = Cursor {
                        line,
                        col: desired.min(max_col),
                    };
                    window.desired_col = Some(desired);
                }
            }
        }
        self.ensure_cursor_visible(self.active_window);
    }

    pub(crate) fn visual_content_width(&self, window_id: WindowId) -> usize {
        let Some(w) = self.window(window_id) else {
            return 80;
        };
        let opts = self.effective_options(window_id);
        let line_count = self
            .buffer(w.buffer_id())
            .map(|b| b.line_count())
            .unwrap_or(1);
        let gutter = if opts.number || opts.relativenumber {
            crate::editor::digits_for_count(line_count) + 1
        } else {
            0
        };
        w.view_width.saturating_sub(gutter).max(1)
    }

    pub(crate) fn move_visual_vertical(&mut self, delta_rows: isize) -> bool {
        if !self.active_buffer().is_text() {
            return false;
        }
        let opts = self.active_options();
        let width = if opts.wrap {
            self.visual_content_width(self.active_window)
        } else {
            // Disable wrapping by using an effectively unlimited width.
            usize::MAX / 4
        };
        let lines: Vec<String> = (0..self.active_buffer().line_count())
            .map(|line| self.active_buffer().line(line).unwrap_or_default())
            .collect();
        let cursor = self.active_cursor();
        let desired_x = self.window(self.active_window).and_then(|w| w.desired_col);
        let insert = matches!(self.mode, Mode::Insert | Mode::Replace);
        let (mut line, mut col, x) = crate::wrap_nav::move_vertical(
            &lines,
            cursor.line,
            cursor.col,
            delta_rows,
            desired_x,
            width,
            opts.tabstop,
            insert,
        );
        if opts.foldenable {
            if let Some(fold) = self.active_buffer().hidden_fold_covering(line) {
                if delta_rows >= 0 {
                    line = fold.end_line.saturating_add(1);
                    col = 0;
                } else {
                    line = fold.start_line;
                    col = 0;
                }
            }
        }
        let bid = self.active_buffer_id();
        let target = self
            .buffer(bid)
            .map(|b| {
                let c = Cursor { line, col };
                if insert {
                    b.clamp_insert(c)
                } else {
                    b.clamp_normal(c)
                }
            })
            .unwrap_or(Cursor { line, col });
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = target;
            w.desired_col = Some(x);
        }
        self.ensure_cursor_visible(self.active_window);
        true
    }

    fn move_vertical(&mut self, direction: isize, count: isize) {
        let opts = self.active_options();
        if opts.wrap && self.active_buffer().is_text() {
            let rows = count
                .max(1)
                .saturating_mul(if direction >= 0 { 1 } else { -1 });
            self.move_visual_vertical(rows);
            return;
        }
        let bid = self.active_buffer_id();
        let cursor = self.active_cursor();
        let desired = self
            .window(self.active_window)
            .and_then(|w| w.desired_col)
            .unwrap_or(cursor.col);
        let last = self
            .buffer(bid)
            .map(|b| b.line_count().saturating_sub(1))
            .unwrap_or(0);
        let target_line = if direction >= 0 {
            (cursor.line + (count.max(1) as usize)).min(last)
        } else {
            cursor.line.saturating_sub(count.max(1) as usize)
        };
        let target_line = if self.active_options().foldenable {
            let buf = self.active_buffer();
            if let Some(fold) = buf.hidden_fold_covering(target_line) {
                if direction >= 0 {
                    fold.end_line.saturating_add(1).min(last)
                } else {
                    fold.start_line
                }
            } else {
                target_line
            }
        } else {
            target_line
        };
        let max_col = self
            .buffer(bid)
            .map(|b| {
                let len = b.line_len(target_line);
                if len == 0 {
                    0
                } else {
                    len - 1
                }
            })
            .unwrap_or(0);
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = Cursor {
                line: target_line,
                col: desired.min(max_col),
            };
            w.desired_col = Some(desired);
        }
        self.ensure_cursor_visible(self.active_window);
    }

    pub(crate) fn handle_motion_with_state(
        &mut self,
        spec: &MotionSpec,
        count: usize,
        paragraph: bool,
        actions: &mut Vec<EditorAction>,
    ) {
        if let Some(op) = self.input.operator.take() {
            let motion_count = count.max(1);
            let total = op.count.saturating_mul(motion_count).max(1);
            self.apply_operator_motion(op.op, spec, total, op.register, paragraph, actions);
        } else {
            self.move_motion(spec, count.max(1));
        }
        self.input.register = None;
        self.ensure_cursor_visible(self.active_window);
    }

    pub(crate) fn apply_operator_motion(
        &mut self,
        op: Operator,
        spec: &MotionSpec,
        total_count: usize,
        register: Option<char>,
        paragraph: bool,
        actions: &mut Vec<EditorAction>,
    ) {
        if matches!(
            spec,
            MotionSpec::ScreenTop | MotionSpec::ScreenMiddle | MotionSpec::ScreenBottom
        ) {
            let bid = self.active_buffer_id();
            let cursor = self.active_cursor();
            let count = match spec {
                MotionSpec::ScreenTop => total_count,
                MotionSpec::ScreenBottom => total_count,
                _ => 1,
            };
            let (top, height) = self
                .window(self.active_window)
                .map(|w| (w.top_line, w.view_height))
                .unwrap_or((0, 22));
            let Some(motion) =
                compute_motion(self.active_buffer(), cursor, top, height, spec, count)
            else {
                return;
            };
            let _ = bid;
            if let Some(range) =
                op_range_from_motion(self.active_buffer(), cursor, &motion, paragraph)
            {
                self.run_operator(op, range, register, actions);
            }
            return;
        }
        if let MotionSpec::GotoLine { line } = spec {
            let cursor = self.active_cursor();
            let line = *line;
            let target = Cursor { line, col: 0 };
            let motion = crate::motions::MotionResult {
                target,
                kind: MotionKind::Linewise,
            };
            if let Some(range) =
                op_range_from_motion(self.active_buffer(), cursor, &motion, paragraph)
            {
                self.run_operator(op, range, register, actions);
            }
            return;
        }
        let (top, height) = self
            .window(self.active_window)
            .map(|w| (w.top_line, w.view_height))
            .unwrap_or((0, 22));
        let cursor = self.active_cursor();
        let Some(motion) =
            compute_motion(self.active_buffer(), cursor, top, height, spec, total_count)
        else {
            return;
        };
        if let Some(range) = op_range_from_motion(self.active_buffer(), cursor, &motion, paragraph)
        {
            self.run_operator(op, range, register, actions);
        }
    }

    pub(crate) fn yank_to_end_of_line(
        &mut self,
        register: Option<char>,
        actions: &mut Vec<EditorAction>,
    ) {
        let cursor = self.active_cursor();
        let motion = crate::motions::MotionResult {
            target: Cursor {
                line: cursor.line,
                col: self.active_buffer().line_len(cursor.line),
            },
            kind: MotionKind::Inclusive,
        };
        if let Some(range) = op_range_from_motion(self.active_buffer(), cursor, &motion, false) {
            self.run_operator(Operator::Yank, range, register, actions);
        }
    }

    fn half_page(&mut self, direction: isize) {
        let height = self
            .window(self.active_window)
            .map(|w| w.view_height)
            .unwrap_or(22);
        let half = (height / 2).max(1);
        if self.active_options().wrap && self.active_buffer().is_text() {
            self.move_visual_vertical(direction.saturating_mul(half as isize));
            return;
        }
        let bid = self.active_buffer_id();
        let last = self
            .buffer(bid)
            .map(|b| b.line_count().saturating_sub(1))
            .unwrap_or(0);
        let cursor = self.active_cursor();
        let mut target_line = if direction > 0 {
            (cursor.line + half).min(last)
        } else {
            cursor.line.saturating_sub(half)
        };
        if self.active_options().foldenable {
            if let Some(fold) = self.active_buffer().hidden_fold_covering(target_line) {
                target_line = if direction >= 0 {
                    fold.end_line.saturating_add(1).min(last)
                } else {
                    fold.start_line
                };
            }
        }
        let max_col = self
            .buffer(bid)
            .map(|b| {
                let len = b.line_len(target_line);
                if len == 0 {
                    0
                } else {
                    len - 1
                }
            })
            .unwrap_or(0);
        let desired = self
            .window(self.active_window)
            .and_then(|w| w.desired_col)
            .unwrap_or(cursor.col);
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = Cursor {
                line: target_line,
                col: desired.min(max_col),
            };
            w.desired_col = Some(desired);
        }
        self.ensure_cursor_visible(self.active_window);
    }

    fn page_move(&mut self, direction: isize) {
        let height = self
            .window(self.active_window)
            .map(|w| w.view_height)
            .unwrap_or(22)
            .max(1);
        let step = height.saturating_sub(1).max(1);
        if self.active_options().wrap && self.active_buffer().is_text() {
            self.move_visual_vertical(direction.saturating_mul(step as isize));
            return;
        }
        let bid = self.active_buffer_id();
        let last = self
            .buffer(bid)
            .map(|b| b.line_count().saturating_sub(1))
            .unwrap_or(0);
        let cursor = self.active_cursor();
        let mut target_line = if direction > 0 {
            (cursor.line + step).min(last)
        } else {
            cursor.line.saturating_sub(step)
        };
        if self.active_options().foldenable {
            if let Some(fold) = self.active_buffer().hidden_fold_covering(target_line) {
                target_line = if direction >= 0 {
                    fold.end_line.saturating_add(1).min(last)
                } else {
                    fold.start_line
                };
            }
        }
        let len = self
            .buffer(bid)
            .map(|b| b.line_len(target_line))
            .unwrap_or(0);
        let max_col = if len == 0 { 0 } else { len - 1 };
        let desired = self
            .window(self.active_window)
            .and_then(|w| w.desired_col)
            .unwrap_or(cursor.col);
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = Cursor {
                line: target_line,
                col: desired.min(max_col),
            };
            w.desired_col = Some(desired);
        }
        self.ensure_cursor_visible(self.active_window);
    }

    pub(crate) fn enter_visual(&mut self, kind: VisualKind) {
        self.input.operator = None;
        self.input.count = None;
        self.input.register = None;
        self.input.pending = Pending::None;
        let cursor = self.active_cursor();
        self.input.visual_anchor = Some(cursor);
        self.set_mode(Mode::Visual(kind));
        if let Some(w) = self.window_mut(self.active_window) {
            w.desired_col = None;
        }
    }

    pub(crate) fn enter_cmdline(&mut self, kind: CmdlineKind, prefill: &str) {
        self.input.operator = None;
        self.input.count = None;
        self.input.register = None;
        self.input.pending = Pending::None;
        let text = prefill.to_string();
        let cursor = text.chars().count();
        self.cmdline = Some(CommandLine { kind, text, cursor });
        self.cmd_history_index = None;
        self.cmd_draft = String::new();
        if matches!(
            kind,
            CmdlineKind::SearchForward | CmdlineKind::SearchBackward
        ) {
            self.cmdline_search_origin = Some(self.active_cursor());
            self.cmdline_search_original_pattern = self.search.pattern.clone();
            self.cmdline_search_original_suppressed = self.search.suppressed;
        } else {
            self.cmdline_search_origin = None;
            self.cmdline_search_original_pattern = None;
            self.cmdline_search_original_suppressed = false;
        }
        self.set_mode(Mode::CommandLine);
    }

    pub(crate) fn repeat_last_change(
        &mut self,
        count: Option<usize>,
        actions: &mut Vec<EditorAction>,
    ) {
        let Some(keys) = self.last_change_keys.clone() else {
            return;
        };
        let mut seq = keys;
        if let Some(n) = count {
            let mut idx = 0;
            while idx < seq.len() {
                match seq[idx].code {
                    KeyCode::Char(c) if c.is_ascii_digit() && !(idx == 0 && c == '0') => idx += 1,
                    _ => break,
                }
            }
            let digits: Vec<char> = n.to_string().chars().collect();
            let mut new_seq: Vec<KeyEvent> = digits.into_iter().map(KeyEvent::char).collect();
            new_seq.extend(seq.drain(idx..));
            seq = new_seq;
        }
        let prev = self.replaying;
        self.replaying = true;
        for key in seq {
            actions.extend(self.handle_key_internal(key, true));
        }
        self.replaying = prev;
        self.ensure_cursor_visible(self.active_window);
    }

    pub(crate) fn replace_chars(&mut self, ch: char, count: usize) {
        let cursor = self.active_cursor();
        let bid = self.active_buffer_id();
        let line_len = self.active_buffer().line_len(cursor.line);
        let replaceable = line_len.saturating_sub(cursor.col);
        let n = count.min(replaceable);
        if n == 0 {
            return;
        }
        let new_text: String = std::iter::repeat_n(ch, n).collect();
        if let Some(buf) = self.buffer_mut(bid) {
            buf.begin_group();
            let start = buf.char_offset(cursor.line, cursor.col);
            let end = buf.char_offset(cursor.line, cursor.col + n);
            buf.edit_range(start, end, &new_text);
            buf.end_group();
        }
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = Cursor {
                line: cursor.line,
                col: cursor.col + n - 1,
            };
            w.desired_col = None;
        }
        self.ensure_cursor_visible(self.active_window);
    }

    fn handle_window_command(&mut self, key: KeyEvent, actions: &mut Vec<EditorAction>) {
        match key.code {
            KeyCode::Char('w') | KeyCode::Char('p') => {
                if matches!(key.code, KeyCode::Char('p')) {
                    let mut order = Vec::new();
                    self.layout.leaves(&mut order);
                    if order.len() > 1 {
                        if let Some(pos) = order.iter().position(|w| *w == self.active_window) {
                            let prev = order[(pos + order.len() - 1) % order.len()];
                            self.focus_window(prev);
                        }
                    }
                } else {
                    self.focus_next_window();
                }
            }
            KeyCode::Char('h') | KeyCode::Left => self.focus_direction(SplitDir::Vertical, false),
            KeyCode::Char('l') | KeyCode::Right => self.focus_direction(SplitDir::Vertical, true),
            KeyCode::Char('j') | KeyCode::Down => self.focus_direction(SplitDir::Horizontal, true),
            KeyCode::Char('k') | KeyCode::Up => self.focus_direction(SplitDir::Horizontal, false),
            KeyCode::Char('x') => self.swap_active_with_next_window(),
            KeyCode::Char('c') | KeyCode::Char('q') => {
                let wid = self.active_window;
                if self.windows.len() <= 1 {
                    self.notify(MessageLevel::Error, "E444: Cannot close last window");
                } else {
                    match self.close_window_actions(wid, false) {
                        Ok(a) => actions.extend(a),
                        Err(e) => self.notify(MessageLevel::Error, e),
                    }
                }
            }
            KeyCode::Char('o') => {
                let keep = self.active_window;
                for wid in self.windows.iter().map(|w| w.id).collect::<Vec<_>>() {
                    if wid != keep {
                        match self.close_window_actions(wid, false) {
                            Ok(a) => {
                                actions.extend(a);
                            }
                            Err(e) => {
                                self.notify(MessageLevel::Error, e);
                                break;
                            }
                        }
                    }
                }
                self.focus_window(keep);
            }
            KeyCode::Char('s') => {
                self.split_current_window(SplitDir::Horizontal, None);
            }
            KeyCode::Char('v') => {
                self.split_current_window(SplitDir::Vertical, None);
            }
            KeyCode::Char('+') => self.resize_active(SplitDir::Horizontal, 2, false),
            KeyCode::Char('-') => self.resize_active(SplitDir::Horizontal, -2, false),
            KeyCode::Char('>') => self.resize_active(SplitDir::Vertical, 2, false),
            KeyCode::Char('<') => self.resize_active(SplitDir::Vertical, -2, false),
            KeyCode::Char('=') => self.layout.equalize(),
            _ => {}
        }
    }

    pub(crate) fn resize_active(&mut self, dir: SplitDir, amount: isize, absolute: bool) {
        let (w, h) = self.last_area;
        let axis = match dir {
            SplitDir::Horizontal => h.saturating_sub(1).max(1),
            SplitDir::Vertical => w.max(1),
        };
        let wid = self.active_window;
        self.layout.resize(wid, dir, amount, absolute, axis);
        let ids: Vec<WindowId> = self.windows.iter().map(|w| w.id).collect();
        for id in ids {
            self.ensure_cursor_visible(id);
        }
    }

    pub(crate) fn star_search(&mut self, forward: bool) {
        let cursor = self.active_cursor();
        let Some(word) = word_under_cursor(self.active_buffer(), cursor) else {
            self.notify(MessageLevel::Error, "E348: No string under cursor");
            return;
        };
        let pattern = lugide_search::word_pattern(&word);
        self.search_history_push(pattern.clone());
        self.search.set_pattern(pattern, forward);
        self.perform_search_once(forward, 1, true);
    }

    pub(crate) fn search_history_push(&mut self, entry: String) {
        self.search.push_history(entry);
    }

    pub(crate) fn search_repeat(&mut self, forward: bool, count: usize) {
        if self.search.pattern.is_none() {
            self.notify(MessageLevel::Error, "E35: No previous regular expression");
            return;
        }
        self.perform_search_once(forward, count, false);
    }
}
