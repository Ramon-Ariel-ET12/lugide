use crate::editor::{char_to_byte, insert_text_at_cursor, ConfirmState, Editor};
use crate::{BufferId, CmdlineKind, Cursor, EditorAction, EditorEvent, MessageLevel, Mode};
use lugide_input::{KeyCode, KeyEvent};
use lugide_search::{SearchOptions, SearchPattern};

pub(crate) struct SubstituteRequest {
    pub pattern: String,
    pub replacement: String,
    pub global: bool,
    pub ignore_case: bool,
    pub confirm: bool,
    pub start_line: usize,
    pub end_line: usize,
}

impl Editor {
    pub(crate) fn handle_cmdline_key(&mut self, key: KeyEvent) -> Vec<EditorAction> {
        if key.modifiers.ctrl && !key.modifiers.alt {
            match key.code {
                KeyCode::Char(c) => match c.to_ascii_lowercase() {
                    'c' | '[' => {
                        self.cancel_cmdline();
                    }
                    'u' => {
                        if let Some(cl) = &mut self.cmdline {
                            cl.text.clear();
                            cl.cursor = 0;
                        }
                        self.cmd_history_index = None;
                    }
                    'w' => {
                        if let Some(cl) = &mut self.cmdline {
                            let chars: Vec<char> = cl.text.chars().collect();
                            let mut pos = cl.cursor.min(chars.len());
                            while pos > 0 && chars[pos - 1].is_whitespace() {
                                pos -= 1;
                            }
                            while pos > 0 && !chars[pos - 1].is_whitespace() {
                                pos -= 1;
                            }
                            let start_b = char_to_byte(&cl.text, pos);
                            let end_b = char_to_byte(&cl.text, cl.cursor.min(chars.len()));
                            cl.text.replace_range(start_b..end_b, "");
                            cl.cursor = pos;
                        }
                        self.cmd_history_index = None;
                    }
                    'h' => self.cmdline_move_left(),
                    'a' => self.cmdline_move_home(),
                    'e' => self.cmdline_move_end(),
                    _ => {}
                },
                KeyCode::Esc => self.cancel_cmdline(),
                _ => {}
            }
            self.refresh_search_preview();
            return Vec::new();
        }
        if key.modifiers.alt {
            return Vec::new();
        }
        match key.code {
            KeyCode::Esc => self.cancel_cmdline(),
            KeyCode::Enter => {
                return self.submit_cmdline();
            }
            KeyCode::Backspace => {
                let empty = self
                    .cmdline
                    .as_ref()
                    .map(|c| c.text.is_empty() && c.cursor == 0)
                    .unwrap_or(true);
                if empty {
                    self.cancel_cmdline();
                    return Vec::new();
                }
                if let Some(cl) = &mut self.cmdline {
                    if cl.cursor > 0 {
                        let start = char_to_byte(&cl.text, cl.cursor - 1);
                        let end = char_to_byte(&cl.text, cl.cursor);
                        cl.text.replace_range(start..end, "");
                        cl.cursor -= 1;
                    }
                }
                self.cmd_history_index = None;
            }
            KeyCode::Delete => {
                if let Some(cl) = &mut self.cmdline {
                    let len = cl.text.chars().count();
                    if cl.cursor < len {
                        let start = char_to_byte(&cl.text, cl.cursor);
                        let end = char_to_byte(&cl.text, cl.cursor + 1);
                        cl.text.replace_range(start..end, "");
                    }
                }
            }
            KeyCode::Left => self.cmdline_move_left(),
            KeyCode::Right => self.cmdline_move_right(),
            KeyCode::Home => self.cmdline_move_home(),
            KeyCode::End => self.cmdline_move_end(),
            KeyCode::Up => self.cmdline_history(-1),
            KeyCode::Down => self.cmdline_history(1),
            KeyCode::Tab => self.apply_cmdline_completion(true),
            KeyCode::BackTab => self.apply_cmdline_completion(false),
            KeyCode::Char(c) => {
                if let Some(cl) = &mut self.cmdline {
                    insert_text_at_cursor(cl, c.to_string());
                }
                self.cmd_history_index = None;
            }
            _ => {}
        }
        self.refresh_search_preview();
        Vec::new()
    }

    /// Command-name completions for the current Ex command-line input.
    pub fn cmdline_completions(&self) -> Vec<String> {
        let Some(cl) = self.cmdline.as_ref() else {
            return Vec::new();
        };
        if cl.kind != CmdlineKind::Ex {
            return Vec::new();
        }
        let text = cl.text.trim();
        if text.is_empty() || text.chars().any(char::is_whitespace) || text.starts_with('\'') {
            return Vec::new();
        }
        lugide_ex::complete_command_names(text)
    }

    /// Cycle the current Ex token through matching completion suggestions.
    pub fn apply_cmdline_completion(&mut self, forward: bool) {
        let Some(cl) = self.cmdline.as_ref() else {
            return;
        };
        if cl.kind != CmdlineKind::Ex || cl.text.chars().any(char::is_whitespace) {
            return;
        }
        let current = cl.text.clone();
        let suggestions = lugide_ex::complete_command_names(&current);
        if suggestions.is_empty() {
            return;
        }
        let existing = suggestions
            .iter()
            .position(|suggestion| suggestion.eq_ignore_ascii_case(&current));
        let index = match (existing, forward) {
            (Some(index), true) => (index + 1) % suggestions.len(),
            (Some(index), false) => (index + suggestions.len() - 1) % suggestions.len(),
            (None, true) => 0,
            (None, false) => suggestions.len() - 1,
        };
        if let Some(cl) = &mut self.cmdline {
            cl.text = suggestions[index].clone();
            cl.cursor = cl.text.chars().count();
        }
        self.cmd_history_index = None;
    }

    /// Live search result summary for the search prompt.
    pub fn cmdline_search_feedback(&self) -> Option<crate::SearchFeedback> {
        let cl = self.cmdline.as_ref()?;
        if !matches!(
            cl.kind,
            CmdlineKind::SearchForward | CmdlineKind::SearchBackward
        ) {
            return None;
        }
        let forward = matches!(cl.kind, CmdlineKind::SearchForward);
        let query = cl.text.clone();
        if query.is_empty() {
            return Some(crate::SearchFeedback {
                query,
                forward,
                matches: None,
                error: None,
            });
        }
        let opts = self.global_options.clone();
        let search_opts = SearchOptions {
            ignorecase: opts.ignorecase,
            smartcase: opts.smartcase,
            wrapscan: opts.wrapscan,
        };
        match SearchPattern::compile(&query, &search_opts) {
            Ok(pattern) => {
                let mut count = 0usize;
                for line in 0..self.active_buffer().line_count() {
                    if let Some(text) = self.active_buffer().line(line) {
                        count = count.saturating_add(pattern.find_all_in_line(&text).len());
                    }
                }
                Some(crate::SearchFeedback {
                    query,
                    forward,
                    matches: Some(count),
                    error: None,
                })
            }
            Err(error) => Some(crate::SearchFeedback {
                query,
                forward,
                matches: None,
                error: Some(error.to_string()),
            }),
        }
    }

    fn refresh_search_preview(&mut self) {
        let Some(cl) = self.cmdline.as_ref() else {
            return;
        };
        if !matches!(
            cl.kind,
            CmdlineKind::SearchForward | CmdlineKind::SearchBackward
        ) {
            return;
        }
        let forward = matches!(cl.kind, CmdlineKind::SearchForward);
        let raw = cl.text.clone();
        let origin = self
            .cmdline_search_origin
            .unwrap_or_else(|| self.active_cursor());
        if raw.is_empty() {
            self.search.pattern = self.cmdline_search_original_pattern.clone();
            self.search.suppressed = self.cmdline_search_original_suppressed;
            self.search.invalidate_cache();
            if let Some(w) = self.window_mut(self.active_window) {
                w.cursor = origin;
                w.desired_col = None;
            }
            self.ensure_cursor_visible(self.active_window);
            return;
        }
        if !self.ui_config.search.incremental {
            return;
        }
        let opts = self.global_options.clone();
        let search_opts = SearchOptions {
            ignorecase: opts.ignorecase,
            smartcase: opts.smartcase,
            wrapscan: opts.wrapscan,
        };
        let pattern = match SearchPattern::compile(&raw, &search_opts) {
            Ok(pattern) => pattern,
            Err(_) => {
                if let Some(w) = self.window_mut(self.active_window) {
                    w.cursor = origin;
                    w.desired_col = None;
                }
                return;
            }
        };
        self.search.pattern = Some(raw);
        self.search.last_forward = forward;
        self.search.suppressed = false;
        self.search.invalidate_cache();
        let found = {
            let buf = self.active_buffer();
            find_next_match(buf, &pattern, origin, forward, opts.wrapscan)
        };
        if let Some(cursor) = found {
            if let Some(w) = self.window_mut(self.active_window) {
                w.cursor = cursor;
                w.desired_col = None;
            }
            self.ensure_cursor_visible(self.active_window);
        } else if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = origin;
            w.desired_col = None;
        }
    }

    fn restore_search_preview(&mut self) {
        self.search.pattern = self.cmdline_search_original_pattern.clone();
        self.search.suppressed = self.cmdline_search_original_suppressed;
        self.search.invalidate_cache();
        if let Some(origin) = self.cmdline_search_origin {
            if let Some(w) = self.window_mut(self.active_window) {
                w.cursor = origin;
                w.desired_col = None;
            }
            self.ensure_cursor_visible(self.active_window);
        }
        self.cmdline_search_origin = None;
        self.cmdline_search_original_pattern = None;
        self.cmdline_search_original_suppressed = false;
    }

    fn cmdline_move_left(&mut self) {
        if let Some(cl) = &mut self.cmdline {
            if cl.cursor > 0 {
                cl.cursor -= 1;
            }
        }
    }

    fn cmdline_move_right(&mut self) {
        if let Some(cl) = &mut self.cmdline {
            let len = cl.text.chars().count();
            if cl.cursor < len {
                cl.cursor += 1;
            }
        }
    }

    fn cmdline_move_home(&mut self) {
        if let Some(cl) = &mut self.cmdline {
            cl.cursor = 0;
        }
    }

    fn cmdline_move_end(&mut self) {
        if let Some(cl) = &mut self.cmdline {
            cl.cursor = cl.text.chars().count();
        }
    }

    fn cmdline_history(&mut self, direction: isize) {
        let Some(cl) = self.cmdline.as_ref() else {
            return;
        };
        let kind = cl.kind;
        let history = match kind {
            CmdlineKind::Ex => &self.cmd_history,
            CmdlineKind::SearchForward | CmdlineKind::SearchBackward => &self.search.history,
        };
        if history.is_empty() {
            return;
        }
        let len = history.len();
        let idx = match (self.cmd_history_index, direction < 0) {
            (None, true) => {
                self.cmd_draft = cl.text.clone();
                Some(len - 1)
            }
            (None, false) => None,
            (Some(i), true) => Some(i.saturating_sub(1)),
            (Some(i), false) => {
                if i + 1 >= len {
                    None
                } else {
                    Some(i + 1)
                }
            }
        };
        let new_text = match idx {
            Some(i) => history.get(i).cloned().unwrap_or_default(),
            None => self.cmd_draft.clone(),
        };
        self.cmd_history_index = idx;
        let cursor = new_text.chars().count();
        if let Some(cl) = &mut self.cmdline {
            cl.text = new_text;
            cl.cursor = cursor;
        }
    }

    pub(crate) fn cancel_cmdline(&mut self) {
        let is_search = self.cmdline.as_ref().is_some_and(|cl| {
            matches!(
                cl.kind,
                CmdlineKind::SearchForward | CmdlineKind::SearchBackward
            )
        });
        if is_search {
            self.restore_search_preview();
        }
        self.cmdline = None;
        self.cmd_history_index = None;
        self.cmd_draft.clear();
        self.set_mode(Mode::Normal);
        self.input.pending = crate::editor::Pending::None;
        self.input.count = None;
        self.input.register = None;
        self.input.operator = None;
    }

    fn submit_cmdline(&mut self) -> Vec<EditorAction> {
        let Some(cl) = self.cmdline.take() else {
            self.set_mode(Mode::Normal);
            return Vec::new();
        };
        self.cmd_history_index = None;
        self.cmd_draft.clear();
        let kind = cl.kind;
        let text = cl.text;
        self.set_mode(Mode::Normal);
        match kind {
            CmdlineKind::Ex => {
                if !text.trim().is_empty()
                    && self.cmd_history.last().map(|s| s.as_str()) != Some(text.as_str())
                {
                    self.cmd_history.push(text.clone());
                }
                match lugide_ex::parse(&text) {
                    Ok(inv) => self.dispatch_ex(inv),
                    Err(e) => {
                        self.notify(MessageLevel::Error, e.to_string());
                        Vec::new()
                    }
                }
            }
            CmdlineKind::SearchForward | CmdlineKind::SearchBackward => {
                let forward = matches!(kind, CmdlineKind::SearchForward);
                let origin = self
                    .cmdline_search_origin
                    .take()
                    .unwrap_or_else(|| self.active_cursor());
                let previous_pattern = self.cmdline_search_original_pattern.take();
                let previous_suppressed = self.cmdline_search_original_suppressed;
                self.cmdline_search_original_suppressed = false;
                let raw = if text.is_empty() {
                    match previous_pattern.or_else(|| self.search.pattern.clone()) {
                        Some(p) => p,
                        None => {
                            self.notify(MessageLevel::Error, "E35: No previous regular expression");
                            self.search.suppressed = previous_suppressed;
                            self.search.invalidate_cache();
                            return Vec::new();
                        }
                    }
                } else {
                    self.search_history_push(text.clone());
                    text
                };
                self.search.pattern = Some(raw);
                self.search.last_forward = forward;
                self.search.suppressed = false;
                self.search.invalidate_cache();
                self.perform_search_from(origin, forward, 1, false);
                Vec::new()
            }
        }
    }

    pub(crate) fn perform_search_once(
        &mut self,
        forward: bool,
        count: usize,
        star: bool,
    ) -> Option<Cursor> {
        let start = self.active_cursor();
        self.perform_search_from(start, forward, count, star)
    }

    pub(crate) fn perform_search_from(
        &mut self,
        start: Cursor,
        forward: bool,
        count: usize,
        star: bool,
    ) -> Option<Cursor> {
        let opts = self.global_options.clone();
        let search_opts = SearchOptions {
            ignorecase: opts.ignorecase,
            smartcase: if star { false } else { opts.smartcase },
            wrapscan: opts.wrapscan,
        };
        let pattern = match self.search.compiled(search_opts) {
            Ok(Some(p)) => p,
            Ok(None) => {
                self.notify(MessageLevel::Error, "E35: No previous regular expression");
                return None;
            }
            Err(e) => {
                self.notify(MessageLevel::Error, e.to_string());
                return None;
            }
        };
        let mut current = start;
        let count = count.max(1);
        for _ in 0..count {
            let next = {
                let buf = self.active_buffer();
                find_next_match(buf, &pattern, current, forward, opts.wrapscan)
            };
            match next {
                Some(c) => current = c,
                None => {
                    let raw = self.search.pattern.clone().unwrap_or_default();
                    self.notify(
                        MessageLevel::Error,
                        format!("E486: Pattern not found: {raw}"),
                    );
                    return None;
                }
            }
        }
        let cursor = {
            let buf = self.active_buffer();
            buf.clamp_normal(current)
        };
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = cursor;
            w.desired_col = None;
        }
        self.ensure_cursor_visible(self.active_window);
        Some(cursor)
    }

    pub fn search_highlight(&self, buffer: BufferId, line: usize) -> Vec<(usize, usize)> {
        if !self.global_options.hlsearch || self.search.suppressed {
            return Vec::new();
        }
        let Some(buf) = self.buffer(buffer) else {
            return Vec::new();
        };
        let Some(text) = buf.line(line) else {
            return Vec::new();
        };
        let opts = SearchOptions {
            ignorecase: self.global_options.ignorecase,
            smartcase: self.global_options.smartcase,
            wrapscan: self.global_options.wrapscan,
        };
        match self.search.compiled(opts) {
            Ok(Some(pattern)) => pattern.find_all_in_line(&text),
            _ => Vec::new(),
        }
    }

    pub(crate) fn start_substitute(&mut self, request: SubstituteRequest) {
        let SubstituteRequest {
            pattern: raw_pattern,
            replacement,
            global,
            ignore_case: flag_ignorecase,
            confirm,
            start_line,
            end_line,
        } = request;
        let raw_pattern = raw_pattern.as_str();
        let replacement = replacement.as_str();
        if !self.active_buffer().is_text() {
            self.notify(
                MessageLevel::Error,
                "E382: Cannot substitute in a terminal buffer",
            );
            return;
        }
        let pattern_raw = if raw_pattern.is_empty() {
            match self.search.pattern.clone() {
                Some(p) => p,
                None => {
                    self.notify(MessageLevel::Error, "E35: No previous regular expression");
                    return;
                }
            }
        } else {
            raw_pattern.to_string()
        };
        let opts = self.global_options.clone();
        let search_opts = SearchOptions {
            ignorecase: flag_ignorecase || opts.ignorecase,
            smartcase: if flag_ignorecase {
                false
            } else {
                opts.smartcase
            },
            wrapscan: false,
        };
        let pattern = match SearchPattern::compile(&pattern_raw, &search_opts) {
            Ok(p) => p,
            Err(e) => {
                self.notify(MessageLevel::Error, e.to_string());
                return;
            }
        };
        self.search.pattern = Some(pattern_raw.clone());
        self.search.suppressed = false;
        self.search.invalidate_cache();

        let bid = self.active_buffer_id();
        let line_count = self.active_buffer().line_count();
        let start_line = start_line.min(line_count.saturating_sub(1));
        let end_line = end_line.min(line_count.saturating_sub(1)).max(start_line);

        self.active_buffer_mut().begin_group();
        if confirm {
            self.confirm = Some(ConfirmState {
                pattern,
                pattern_raw,
                replacement: replacement.to_string(),
                global,
                line: start_line,
                last_line: end_line,
                search_from: 0,
                current: None,
                current_repl: String::new(),
                prompt: String::new(),
                total: 0,
            });
            self.confirm_advance();
            return;
        }

        let mut shift = 0usize;
        let mut total = 0usize;
        let mut lines_changed = 0usize;
        let mut error: Option<String> = None;
        for orig_line in start_line..=end_line {
            let line_idx = orig_line + shift;
            if line_idx >= self.active_buffer().line_count() {
                break;
            }
            let line_text = self.active_buffer().line(line_idx).unwrap_or_default();
            let matches = match pattern.matches_with_replacement(&line_text, replacement) {
                Ok(m) => m,
                Err(e) => {
                    error = Some(e.to_string());
                    break;
                }
            };
            if matches.is_empty() {
                continue;
            }
            let selected: Vec<usize> = if global {
                (0..matches.len()).collect()
            } else {
                vec![0]
            };
            let sub = lugide_search::substitute_matches(&line_text, &matches, &selected);
            if sub.new_line != line_text {
                let added = sub.new_line.matches('\n').count();
                let (start_off, end_off) = {
                    let buf = self.active_buffer();
                    (
                        buf.line_start_offset(line_idx),
                        buf.line_end_offset(line_idx),
                    )
                };
                if let Some(buf) = self.buffer_mut(bid) {
                    buf.edit_range(start_off, end_off, &sub.new_line);
                }
                shift += added;
                total += sub.ranges.len();
                lines_changed += 1;
            }
        }
        if let Some(buf) = self.buffer_mut(bid) {
            buf.end_group();
        }
        if let Some(err) = error {
            self.notify(MessageLevel::Error, err);
        } else if total == 0 {
            self.notify(
                MessageLevel::Error,
                format!("E486: Pattern not found: {pattern_raw}"),
            );
        } else {
            self.notify(
                MessageLevel::Info,
                format!("{} substitution(s) on {} line(s)", total, lines_changed),
            );
            self.clamp_all_cursors();
            self.emit(EditorEvent::BufferChanged { buffer: bid });
        }
    }

    fn confirm_advance(&mut self) {
        loop {
            let Some(state) = self.confirm.as_ref() else {
                return;
            };
            if state.line > state.last_line {
                self.finish_confirm();
                return;
            }
            let line_idx = state.line;
            let line_text = self.active_buffer().line(line_idx).unwrap_or_default();
            let matches = match state
                .pattern
                .matches_with_replacement(&line_text, &state.replacement)
            {
                Ok(m) => m,
                Err(e) => {
                    let msg = e.to_string();
                    self.finish_confirm();
                    self.notify(MessageLevel::Error, msg);
                    return;
                }
            };
            let candidate = if state.global {
                if state.search_from == 0 {
                    matches.first().cloned()
                } else {
                    matches
                        .iter()
                        .find(|m| m.start >= state.search_from)
                        .cloned()
                }
            } else {
                matches.first().cloned()
            };
            if let Some(m) = candidate {
                let preview = m.replacement.replace('\n', "\\n");
                let prompt = format!("replace with '{preview}' (y/n/a/q/l)? ");
                let state = match self.confirm.as_mut() {
                    Some(s) => s,
                    None => return,
                };
                state.current = Some((m.start, m.end));
                state.current_repl = m.replacement;
                state.prompt = prompt;
                return;
            }
            let state = match self.confirm.as_mut() {
                Some(s) => s,
                None => return,
            };
            state.current = None;
            state.line += 1;
            state.search_from = 0;
        }
    }

    pub(crate) fn handle_confirm_key(&mut self, key: KeyEvent) -> Vec<EditorAction> {
        let action = match key.code {
            KeyCode::Esc => 'q',
            KeyCode::Char(c) if !key.modifiers.ctrl && !key.modifiers.alt => c.to_ascii_lowercase(),
            _ => return Vec::new(),
        };
        match action {
            'y' | 'l' => {
                let added = self.confirm_apply_current();
                if let Some(state) = self.confirm.as_mut() {
                    let repl_last_len = state
                        .current_repl
                        .rsplit('\n')
                        .next()
                        .map(|s| s.chars().count())
                        .unwrap_or(0);
                    if action == 'l' {
                        state.line += 1 + added;
                        state.search_from = 0;
                    } else if state.global {
                        if added > 0 {
                            state.line += added;
                            state.search_from = repl_last_len;
                        } else if let Some((start, end)) = state.current {
                            let repl_len = state.current_repl.chars().count();
                            state.search_from = start + repl_len;
                            if state.search_from <= start {
                                state.search_from = end.max(start + 1);
                            }
                        }
                    } else {
                        state.line += 1 + added;
                        state.search_from = 0;
                    }
                    state.current = None;
                }
                self.confirm_advance();
            }
            'n' => {
                if let Some(state) = self.confirm.as_mut() {
                    if state.global {
                        if let Some((start, end)) = state.current {
                            state.search_from = end.max(start + 1);
                        }
                    } else {
                        state.line += 1;
                        state.search_from = 0;
                    }
                    state.current = None;
                }
                self.confirm_advance();
            }
            'a' => {
                self.confirm_apply_all();
            }
            'q' => {
                self.abort_confirm();
            }
            _ => {}
        }
        Vec::new()
    }

    fn confirm_apply_current(&mut self) -> usize {
        let Some(state) = self.confirm.as_ref() else {
            return 0;
        };
        let Some((start, end)) = state.current else {
            return 0;
        };
        let line = state.line;
        let repl = state.current_repl.clone();
        let bid = self.active_buffer_id();
        let changed = {
            let Some(buf) = self.buffer_mut(bid) else {
                return 0;
            };
            let line_len = buf.line_len(line);
            let s = start.min(line_len);
            let e = end.min(line_len).max(s);
            let line_start = buf.line_start_offset(line);
            buf.begin_group();
            buf.edit_range(line_start + s, line_start + e, &repl);
            true
        };
        if changed {
            if let Some(state) = self.confirm.as_mut() {
                state.total += 1;
                let added = repl.matches('\n').count();
                state.last_line += added;
            }
        }
        repl.matches('\n').count()
    }

    fn confirm_apply_all(&mut self) {
        let Some(mut state) = self.confirm.take() else {
            return;
        };
        let bid = self.active_buffer_id();
        while state.line <= state.last_line {
            let line_idx = state.line;
            if line_idx >= self.active_buffer().line_count() {
                break;
            }
            let line_text = self.active_buffer().line(line_idx).unwrap_or_default();
            let matches = match state
                .pattern
                .matches_with_replacement(&line_text, &state.replacement)
            {
                Ok(m) => m,
                Err(e) => {
                    self.notify(MessageLevel::Error, e.to_string());
                    break;
                }
            };
            let threshold = if state.current.is_some() {
                state.current.map(|(s, _)| s).unwrap_or(0)
            } else if line_idx == state.line {
                state.search_from
            } else {
                0
            };
            let selected: Vec<usize> = matches
                .iter()
                .enumerate()
                .filter(|(_, m)| m.start >= threshold)
                .map(|(i, _)| i)
                .collect();
            let mut added_lines = 0usize;
            if !selected.is_empty() {
                let sub = lugide_search::substitute_matches(&line_text, &matches, &selected);
                if sub.new_line != line_text {
                    let added = sub.new_line.matches('\n').count();
                    let (start_off, end_off) = {
                        let buf = self.active_buffer();
                        (
                            buf.line_start_offset(line_idx),
                            buf.line_end_offset(line_idx),
                        )
                    };
                    if let Some(buf) = self.buffer_mut(bid) {
                        buf.begin_group();
                        buf.edit_range(start_off, end_off, &sub.new_line);
                    }
                    state.total += selected.len();
                    state.last_line += added;
                    added_lines = added;
                }
            }
            state.current = None;
            state.line += 1 + added_lines;
            state.search_from = 0;
            if line_idx > state.last_line {
                break;
            }
        }
        if let Some(buf) = self.buffer_mut(bid) {
            buf.end_group();
        }
        let total = state.total;
        if total > 0 {
            self.clamp_all_cursors();
            self.emit(EditorEvent::BufferChanged { buffer: bid });
            self.notify(MessageLevel::Info, format!("{total} substitution(s)"));
        } else {
            self.notify(
                MessageLevel::Error,
                format!("E486: Pattern not found: {}", state.pattern_raw),
            );
        }
        self.ensure_cursor_visible(self.active_window);
    }

    fn abort_confirm(&mut self) {
        let Some(state) = self.confirm.take() else {
            return;
        };
        let bid = self.active_buffer_id();
        if let Some(buf) = self.buffer_mut(bid) {
            buf.end_group();
        }
        if state.total > 0 {
            self.clamp_all_cursors();
            self.emit(EditorEvent::BufferChanged { buffer: bid });
            self.notify(
                MessageLevel::Info,
                format!("{} substitution(s); aborted", state.total),
            );
        } else {
            self.notify(MessageLevel::Info, "Substitution aborted");
        }
        self.ensure_cursor_visible(self.active_window);
    }

    pub(crate) fn finish_confirm(&mut self) {
        let Some(state) = self.confirm.take() else {
            return;
        };
        let bid = self.active_buffer_id();
        if let Some(buf) = self.buffer_mut(bid) {
            buf.end_group();
        }
        if state.total > 0 {
            self.clamp_all_cursors();
            self.emit(EditorEvent::BufferChanged { buffer: bid });
            self.notify(
                MessageLevel::Info,
                format!("{} substitution(s)", state.total),
            );
        } else {
            self.notify(
                MessageLevel::Error,
                format!("E486: Pattern not found: {}", state.pattern_raw),
            );
        }
        self.ensure_cursor_visible(self.active_window);
    }

    pub fn confirm_prompt(&self) -> Option<String> {
        if let Some(prompt) = self.dir_confirm_prompt() {
            return Some(prompt);
        }
        self.confirm.as_ref().map(|c| c.prompt.clone())
    }
}

fn find_next_match(
    buf: &crate::Buffer,
    pattern: &SearchPattern,
    from: Cursor,
    forward: bool,
    wrapscan: bool,
) -> Option<Cursor> {
    let line_count = buf.line_count();
    if line_count == 0 {
        return None;
    }
    let from = buf.clamp_normal(from);
    if forward {
        for line in from.line..line_count {
            let start_col = if line == from.line { from.col + 1 } else { 0 };
            let text = buf.line(line).unwrap_or_default();
            if let Some((s, _)) = pattern.find_forward(&text, start_col) {
                return Some(Cursor { line, col: s });
            }
        }
        if wrapscan {
            for line in 0..=from.line {
                let text = buf.line(line).unwrap_or_default();
                let start_col = 0;
                if let Some((s, _)) = pattern.find_forward(&text, start_col) {
                    return Some(Cursor { line, col: s });
                }
            }
        }
    } else {
        for line in (0..=from.line).rev() {
            let before = if line == from.line {
                from.col
            } else {
                usize::MAX
            };
            if before == 0 && line == from.line {
                continue;
            }
            let text = buf.line(line).unwrap_or_default();
            if let Some((s, _)) = pattern.find_backward(&text, before) {
                return Some(Cursor { line, col: s });
            }
        }
        if wrapscan {
            for line in (from.line..line_count).rev() {
                let text = buf.line(line).unwrap_or_default();
                if let Some((s, _)) = pattern.find_backward(&text, usize::MAX) {
                    return Some(Cursor { line, col: s });
                }
            }
        }
    }
    None
}
