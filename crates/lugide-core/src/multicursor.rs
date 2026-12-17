//! Native multicursor state and transactional editing helpers.
//!
//! The primary cursor is mirrored in the active window; additional cursors and
//! selections live here. All simultaneous edits are computed against a snapshot
//! and applied in descending character-offset order inside one undo group.

use crate::{Cursor, Editor, MessageLevel};
use lugide_input::{KeyCode, KeyEvent};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MultiEntry {
    pub cursor: Cursor,
    /// Inclusive normal-mode selection range (anchor..=cursor).
    pub selection: Option<(Cursor, Cursor)>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct MultiCursorState {
    pub entries: Vec<MultiEntry>,
    pub primary: usize,
    pub word: Option<String>,
    pub candidates: Vec<(Cursor, Cursor)>,
}

impl MultiCursorState {
    pub(crate) fn active(&self) -> bool {
        !self.entries.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.primary = 0;
        self.word = None;
        self.candidates.clear();
    }

    pub(crate) fn primary_cursor(&self) -> Option<Cursor> {
        self.entries
            .get(self.primary)
            .or_else(|| self.entries.first())
            .map(|entry| entry.cursor)
    }
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn find_word_occurrences(editor: &Editor, word: &str) -> Vec<(Cursor, Cursor)> {
    let word_chars: Vec<char> = word.chars().collect();
    if word_chars.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let buffer = editor.active_buffer();
    for line_idx in 0..buffer.line_count() {
        let line = buffer.line(line_idx).unwrap_or_default();
        let chars: Vec<char> = line.chars().collect();
        if chars.len() < word_chars.len() {
            continue;
        }
        let mut i = 0usize;
        while i + word_chars.len() <= chars.len() {
            let matches = chars[i..i + word_chars.len()] == word_chars[..];
            if matches {
                let before_ok = i == 0 || !is_word_char(chars[i - 1]);
                let after_idx = i + word_chars.len();
                let after_ok = after_idx >= chars.len() || !is_word_char(chars[after_idx]);
                if before_ok && after_ok {
                    out.push((
                        Cursor {
                            line: line_idx,
                            col: i,
                        },
                        Cursor {
                            line: line_idx,
                            col: after_idx - 1,
                        },
                    ));
                    i = after_idx;
                    continue;
                }
            }
            i += 1;
        }
    }
    out
}

fn cursor_offset(editor: &Editor, cursor: Cursor) -> usize {
    editor.active_buffer().char_offset(cursor.line, cursor.col)
}

fn offset_cursor(editor: &Editor, offset: usize) -> Cursor {
    let buf = editor.active_buffer();
    let len = buf.char_len();
    let clamped = offset.min(len);
    let cursor = if clamped >= len && len > 0 {
        Cursor {
            line: buf.line_count().saturating_sub(1),
            col: buf.line_len(buf.line_count().saturating_sub(1)),
        }
    } else {
        buf.cursor_at_offset(clamped)
    };
    buf.clamp_insert(cursor)
}

fn notify_multicursor(editor: &mut Editor) {
    let count = editor.multicursor.entries.len();
    editor.notify(
        MessageLevel::Info,
        format!("{count} cursor{}", if count == 1 { "" } else { "s" }),
    );
}

impl Editor {
    /// True when a multicursor session is active.
    pub fn multicursor_active(&self) -> bool {
        self.multicursor.active()
    }

    /// Current cursor positions (primary included).
    pub fn multicursor_cursors(&self) -> Vec<Cursor> {
        self.multicursor
            .entries
            .iter()
            .map(|entry| entry.cursor)
            .collect()
    }

    /// Inclusive selections for rendering. Used by the TUI.
    pub fn multicursor_selections(&self) -> Vec<(Cursor, Cursor)> {
        self.multicursor
            .entries
            .iter()
            .filter_map(|entry| entry.selection)
            .collect()
    }

    pub(crate) fn multicursor_clear(&mut self) {
        if self.multicursor.active() {
            self.multicursor.clear();
        }
    }

    /// Select the next occurrence of the word under the cursor.
    pub fn multicursor_select_next(&mut self) {
        if !self.active_buffer().is_text() {
            return;
        }
        let cursor = self.active_cursor();
        if !self.multicursor.active() {
            let Some(word) = crate::motions::word_under_cursor(self.active_buffer(), cursor) else {
                self.notify(MessageLevel::Error, "E348: No word under cursor");
                return;
            };
            let candidates = find_word_occurrences(self, &word);
            if candidates.is_empty() {
                self.notify(MessageLevel::Error, "E348: No matching occurrences");
                return;
            }
            self.multicursor.word = Some(word);
            self.multicursor.candidates = candidates;
            let pos = self
                .multicursor
                .candidates
                .iter()
                .position(|(start, end)| {
                    let off = cursor_offset(self, cursor);
                    let s = cursor_offset(self, *start);
                    let e = cursor_offset(self, *end);
                    off >= s && off <= e
                })
                .unwrap_or(0);
            let (start, end) = self.multicursor.candidates[pos];
            self.multicursor.entries.clear();
            self.multicursor.entries.push(MultiEntry {
                cursor: start,
                selection: Some((start, end)),
            });
            self.multicursor.primary = 0;
            if let Some(w) = self.window_mut(self.active_window) {
                w.cursor = start;
                w.desired_col = None;
            }
            notify_multicursor(self);
            self.ensure_cursor_visible(self.active_window);
            return;
        }

        if self.multicursor.candidates.is_empty() {
            if let Some(word) = self.multicursor.word.clone() {
                self.multicursor.candidates = find_word_occurrences(self, &word);
            }
        }
        let entries = &self.multicursor.entries;
        let primary_offset = self
            .multicursor
            .entries
            .get(self.multicursor.primary)
            .map(|entry| cursor_offset(self, entry.cursor))
            .unwrap_or(0);
        let already_selected = |s: usize, entries: &[MultiEntry]| {
            entries.iter().any(|entry| {
                entry
                    .selection
                    .is_some_and(|(a, _)| cursor_offset(self, a) == s)
            })
        };
        let chosen = self
            .multicursor
            .candidates
            .iter()
            .find(|(start, _)| {
                let s = cursor_offset(self, *start);
                s > primary_offset && !already_selected(s, entries)
            })
            .or_else(|| {
                self.multicursor.candidates.iter().find(|(start, _)| {
                    let s = cursor_offset(self, *start);
                    !already_selected(s, entries)
                })
            })
            .copied();
        let Some((start, end)) = chosen else {
            self.notify(MessageLevel::Info, "All occurrences selected");
            return;
        };
        let idx = self.multicursor.entries.len();
        self.multicursor.entries.push(MultiEntry {
            cursor: start,
            selection: Some((start, end)),
        });
        self.multicursor.primary = idx;
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = start;
            w.desired_col = None;
        }
        notify_multicursor(self);
        self.ensure_cursor_visible(self.active_window);
    }

    /// Select every remaining occurrence of the current word.
    pub fn multicursor_select_all(&mut self) {
        if !self.multicursor.active() {
            self.multicursor_select_next();
            if !self.multicursor.active() {
                return;
            }
        }
        loop {
            let before = self.multicursor.entries.len();
            // Use a temporary add of the next missing candidate.
            let entries = self.multicursor.entries.clone();
            let candidate = self
                .multicursor
                .candidates
                .iter()
                .find(|(start, _)| {
                    let s = cursor_offset(self, *start);
                    !entries.iter().any(|entry| {
                        entry
                            .selection
                            .is_some_and(|(a, _)| cursor_offset(self, a) == s)
                    })
                })
                .copied();
            let Some((start, end)) = candidate else {
                break;
            };
            self.multicursor.entries.push(MultiEntry {
                cursor: start,
                selection: Some((start, end)),
            });
            if self.multicursor.entries.len() == before {
                break;
            }
        }
        let last = self.multicursor.entries.len().saturating_sub(1);
        self.multicursor.primary = last;
        if let Some(entry) = self.multicursor.entries.get(last) {
            let cursor = entry.cursor;
            if let Some(w) = self.window_mut(self.active_window) {
                w.cursor = cursor;
                w.desired_col = None;
            }
        }
        notify_multicursor(self);
    }

    /// Remove the active cursor; clears the session when only one remains.
    pub fn multicursor_remove_last(&mut self) {
        if !self.multicursor.active() {
            return;
        }
        if self.multicursor.entries.len() <= 1 {
            self.multicursor.clear();
            self.notify(MessageLevel::Info, "Multicursor cleared");
            return;
        }
        let idx = self
            .multicursor
            .primary
            .min(self.multicursor.entries.len() - 1);
        self.multicursor.entries.remove(idx);
        self.multicursor.primary = self.multicursor.entries.len() - 1;
        if let Some(entry) = self.multicursor.entries.get(self.multicursor.primary) {
            let cursor = entry.cursor;
            if let Some(w) = self.window_mut(self.active_window) {
                w.cursor = cursor;
                w.desired_col = None;
            }
        }
        notify_multicursor(self);
    }

    pub(crate) fn handle_multicursor_normal_key(
        &mut self,
        key: KeyEvent,
    ) -> Option<Vec<crate::EditorAction>> {
        if key.modifiers.ctrl && !key.modifiers.alt {
            if let KeyCode::Char('n' | 'N') = key.code {
                self.input.pending = crate::editor::Pending::None;
                self.input.count = None;
                self.multicursor_select_next();
                return Some(Vec::new());
            }
            if let KeyCode::Char('p' | 'P') = key.code {
                self.input.pending = crate::editor::Pending::None;
                self.input.count = None;
                self.multicursor_remove_last();
                return Some(Vec::new());
            }
        }
        if matches!(key.code, KeyCode::Esc) && !key.modifiers.ctrl && !key.modifiers.alt {
            self.multicursor_clear();
            self.clear_normal_state();
            return Some(Vec::new());
        }
        // Allow entering Insert to edit all cursors/selections; any other
        // Normal command clears the multicursor session for predictable Vim
        // semantics and to avoid stale positions after arbitrary motions.
        if !key.modifiers.ctrl
            && !key.modifiers.alt
            && matches!(key.code, KeyCode::Char('i' | 'I' | 'a' | 'A' | 'o' | 'O'))
        {
            // Let normal insert entry run; multicursor insert hooks take over
            // when text is typed.
            if matches!(key.code, KeyCode::Char('o' | 'O')) {
                self.multicursor_clear();
            }
            return None;
        }
        self.multicursor_clear();
        None
    }

    pub(crate) fn multicursor_insert_text(&mut self, text: &str) -> bool {
        if !self.multicursor.active() || !self.active_buffer().is_text() {
            return false;
        }
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        if normalized.is_empty() {
            return true;
        }
        let has_selection = self
            .multicursor
            .entries
            .iter()
            .any(|entry| entry.selection.is_some());
        let bid = self.active_buffer_id();
        let inserted_chars = normalized.chars().count();
        if has_selection {
            // Replace each selected occurrence with the inserted text.
            let old_entry_starts: Vec<usize> = self
                .multicursor
                .entries
                .iter()
                .map(|entry| {
                    let cursor = entry
                        .selection
                        .map(|(start, _)| start)
                        .unwrap_or(entry.cursor);
                    cursor_offset(self, cursor)
                })
                .collect();
            let text_len = self.active_buffer().char_len();
            let mut edits: Vec<(usize, usize)> = Vec::new();
            for entry in &self.multicursor.entries {
                if let Some((start, end)) = entry.selection {
                    let s = cursor_offset(self, start);
                    let e = (cursor_offset(self, end) + 1).min(text_len);
                    if !edits.iter().any(|(a, _)| *a == s) && s <= e {
                        edits.push((s, e));
                    }
                }
            }
            for entry in &self.multicursor.entries {
                if entry.selection.is_none() {
                    let s = cursor_offset(self, entry.cursor);
                    if !edits.iter().any(|(a, _)| *a == s) {
                        edits.push((s, s));
                    }
                }
            }
            edits.sort_by_key(|(start, _)| *start);
            let orig_edits = edits.clone();
            let mut new_offsets = Vec::with_capacity(orig_edits.len());
            let mut delta: isize = 0;
            for (start, end) in &orig_edits {
                let new_start = (*start as isize + delta).max(0) as usize;
                new_offsets.push(new_start + inserted_chars);
                delta += inserted_chars as isize - (*end as isize - *start as isize);
            }
            if let Some(buf) = self.buffer_mut(bid) {
                for (start, end) in orig_edits.iter().rev() {
                    buf.edit_range(*start, *end, &normalized);
                }
            }
            let mut entries = std::mem::take(&mut self.multicursor.entries);
            for (entry, old_offset) in entries.iter_mut().zip(old_entry_starts) {
                if let Some(i) = orig_edits.iter().position(|(s, _)| *s == old_offset) {
                    entry.cursor = offset_cursor(self, new_offsets[i]);
                }
                entry.selection = None;
            }
            self.multicursor.entries = entries;
        } else {
            // Pure insert at every cursor position.
            let old_entry_offsets: Vec<usize> = self
                .multicursor
                .entries
                .iter()
                .map(|entry| cursor_offset(self, entry.cursor))
                .collect();
            let mut offsets: Vec<usize> = Vec::new();
            for entry in &self.multicursor.entries {
                let off = cursor_offset(self, entry.cursor);
                if !offsets.contains(&off) {
                    offsets.push(off);
                }
            }
            offsets.sort_unstable();
            let orig_offsets = offsets.clone();
            if let Some(buf) = self.buffer_mut(bid) {
                for off in orig_offsets.iter().rev() {
                    buf.edit_range(*off, *off, &normalized);
                }
            }
            let mut new_offsets = Vec::with_capacity(orig_offsets.len());
            for (idx, off) in orig_offsets.iter().enumerate() {
                new_offsets.push(*off + inserted_chars * (idx + 1));
            }
            let mut entries = std::mem::take(&mut self.multicursor.entries);
            for (entry, old_off) in entries.iter_mut().zip(old_entry_offsets) {
                if let Some(idx) = orig_offsets.iter().position(|o| *o == old_off) {
                    entry.cursor = offset_cursor(self, new_offsets[idx]);
                }
                entry.selection = None;
            }
            self.multicursor.entries = entries;
        }
        self.sync_multicursor_primary();
        self.append_multicursor_typed(&normalized);
        true
    }

    pub(crate) fn multicursor_delete(&mut self, forward: bool) -> bool {
        if !self.multicursor.active() || !self.active_buffer().is_text() {
            return false;
        }
        let text_len = self.active_buffer().char_len();
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        for entry in &self.multicursor.entries {
            if let Some((start, end)) = entry.selection {
                let s = cursor_offset(self, start);
                let e = (cursor_offset(self, end) + 1).min(text_len);
                if s < e {
                    ranges.push((s, e));
                }
                continue;
            }
            let o = cursor_offset(self, entry.cursor);
            if forward {
                if o < text_len {
                    ranges.push((o, o + 1));
                }
            } else if o > 0 {
                ranges.push((o - 1, o));
            }
        }
        if ranges.is_empty() {
            return true;
        }
        ranges.sort_unstable();
        let mut merged: Vec<(usize, usize)> = Vec::new();
        for (start, end) in ranges {
            if let Some(last) = merged.last_mut() {
                if start <= last.1 {
                    last.1 = last.1.max(end);
                    continue;
                }
            }
            merged.push((start, end));
        }
        let orig_offsets: Vec<usize> = self
            .multicursor
            .entries
            .iter()
            .map(|entry| cursor_offset(self, entry.cursor))
            .collect();
        let bid = self.active_buffer_id();
        if let Some(buf) = self.buffer_mut(bid) {
            for (start, end) in merged.iter().rev() {
                buf.edit_range(*start, *end, "");
            }
        }
        let mut entries = std::mem::take(&mut self.multicursor.entries);
        for (entry, old_offset) in entries.iter_mut().zip(orig_offsets) {
            let deleted_before: usize = merged
                .iter()
                .filter(|(_, end)| *end <= old_offset)
                .map(|(start, end)| end - start)
                .sum();
            let new_offset = old_offset.saturating_sub(deleted_before);
            entry.cursor = offset_cursor(self, new_offset);
            entry.selection = None;
        }
        self.multicursor.entries = entries;
        self.sync_multicursor_primary();
        true
    }

    fn append_multicursor_typed(&mut self, text: &str) {
        if let Some(session) = &mut self.input.insert {
            session.typed.push_str(text);
        }
    }

    fn sync_multicursor_primary(&mut self) {
        if let Some(cursor) = self.multicursor.primary_cursor() {
            if let Some(w) = self.window_mut(self.active_window) {
                w.cursor = cursor;
                w.desired_col = None;
            }
        }
        self.ensure_cursor_visible(self.active_window);
    }
}
