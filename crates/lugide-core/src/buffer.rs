use crate::{BufferId, Cursor, FileFormat, TerminalId};
use ropey::Rope;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
struct Delta {
    start: usize,
    removed: String,
    inserted: String,
}

#[derive(Clone, Debug, Default)]
struct UndoGroup {
    deltas: Vec<Delta>,
}

impl UndoGroup {
    fn is_empty(&self) -> bool {
        self.deltas.is_empty()
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct UndoStack {
    undo: Vec<UndoGroup>,
    redo: Vec<UndoGroup>,
    active: Option<UndoGroup>,
    saved_marker: usize,
}

impl UndoStack {
    fn undo_len(&self) -> usize {
        self.undo.len() + usize::from(self.active.as_ref().is_some_and(|g| !g.is_empty()))
    }

    fn modified(&self) -> bool {
        self.undo_len() != self.saved_marker
    }

    fn mark_saved(&mut self) {
        self.saved_marker = self.undo_len();
    }

    fn begin(&mut self) {
        if self.active.is_none() {
            self.active = Some(UndoGroup::default());
        }
    }

    fn prepare_new_branch(&mut self) {
        if !self.redo.is_empty() {
            if self.saved_marker > self.undo.len() {
                self.saved_marker = usize::MAX;
            }
            self.redo.clear();
        }
    }

    fn end(&mut self) {
        if let Some(group) = self.active.take() {
            if !group.is_empty() {
                self.prepare_new_branch();
                self.undo.push(group);
            }
        }
    }

    fn record(&mut self, delta: Delta) {
        if let Some(group) = self.active.as_mut() {
            group.deltas.push(delta);
        } else {
            // Single edit outside an explicit group becomes its own group.
            self.prepare_new_branch();
            self.undo.push(UndoGroup {
                deltas: vec![delta],
            });
        }
    }

    fn apply_undo(&mut self, rope: &mut Rope, count: usize) -> Option<usize> {
        self.end();
        let mut done = 0;
        for _ in 0..count {
            let Some(group) = self.undo.pop() else { break };
            for delta in group.deltas.iter().rev() {
                let inserted_len = delta.inserted.chars().count();
                let end = (delta.start + inserted_len).min(rope.len_chars());
                let start = delta.start.min(end);
                if start < end {
                    rope.remove(start..end);
                }
                if !delta.removed.is_empty() {
                    rope.insert(start, &delta.removed);
                }
            }
            self.redo.push(group);
            done += 1;
        }
        if done > 0 {
            Some(done)
        } else {
            None
        }
    }

    fn apply_redo(&mut self, rope: &mut Rope, count: usize) -> Option<usize> {
        self.end();
        let mut done = 0;
        for _ in 0..count {
            let Some(group) = self.redo.pop() else { break };
            for delta in &group.deltas {
                let removed_len = delta.removed.chars().count();
                let end = (delta.start + removed_len).min(rope.len_chars());
                let start = delta.start.min(end);
                if start < end {
                    rope.remove(start..end);
                }
                if !delta.inserted.is_empty() {
                    rope.insert(start, &delta.inserted);
                }
            }
            self.undo.push(group);
            done += 1;
        }
        if done > 0 {
            Some(done)
        } else {
            None
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum BufferKind {
    Text {
        path: Option<PathBuf>,
        file_format: FileFormat,
        eol: bool,
        empty_terminated_line: bool,
    },
    Terminal {
        id: TerminalId,
        name: String,
    },
}

#[derive(Clone, Debug)]
pub struct Buffer {
    pub(crate) id: BufferId,
    pub(crate) kind: BufferKind,
    pub(crate) text: Rope,
    pub(crate) undo: UndoStack,
    pub(crate) edit_serial: u64,
}

impl Buffer {
    pub(crate) fn new_text(
        id: BufferId,
        path: Option<PathBuf>,
        text: String,
        file_format: FileFormat,
        eol: bool,
        empty_terminated_line: bool,
    ) -> Self {
        Self {
            id,
            kind: BufferKind::Text {
                path,
                file_format,
                eol,
                empty_terminated_line,
            },
            text: Rope::from_str(&text),
            undo: UndoStack::default(),
            edit_serial: 0,
        }
    }

    pub(crate) fn new_terminal(id: BufferId, terminal_id: TerminalId, name: String) -> Self {
        Self {
            id,
            kind: BufferKind::Terminal {
                id: terminal_id,
                name,
            },
            text: Rope::new(),
            undo: UndoStack::default(),
            edit_serial: 0,
        }
    }

    pub fn id(&self) -> BufferId {
        self.id
    }

    pub fn path(&self) -> Option<&Path> {
        match &self.kind {
            BufferKind::Text { path, .. } => path.as_deref(),
            BufferKind::Terminal { .. } => None,
        }
    }

    pub fn display_name(&self) -> String {
        match &self.kind {
            BufferKind::Text { path: Some(p), .. } => p.display().to_string(),
            BufferKind::Text { path: None, .. } => "[No Name]".to_string(),
            BufferKind::Terminal { name, .. } => name.clone(),
        }
    }

    pub fn is_modified(&self) -> bool {
        match &self.kind {
            BufferKind::Text { .. } => self.undo.modified(),
            BufferKind::Terminal { .. } => false,
        }
    }

    pub fn terminal_id(&self) -> Option<TerminalId> {
        match &self.kind {
            BufferKind::Terminal { id, .. } => Some(*id),
            BufferKind::Text { .. } => None,
        }
    }

    pub fn line_count(&self) -> usize {
        match &self.kind {
            BufferKind::Terminal { .. } => 1,
            BufferKind::Text { .. } => self.text.len_lines().max(1),
        }
    }

    pub fn line(&self, idx: usize) -> Option<String> {
        if idx >= self.line_count() {
            return None;
        }
        match &self.kind {
            BufferKind::Terminal { .. } => Some(String::new()),
            BufferKind::Text { .. } => {
                let mut s = self.text.line(idx).to_string();
                if s.ends_with('\n') {
                    s.pop();
                }
                if s.ends_with('\r') {
                    s.pop();
                }
                Some(s)
            }
        }
    }

    pub fn line_len(&self, idx: usize) -> usize {
        self.line(idx).map(|l| l.chars().count()).unwrap_or(0)
    }

    pub fn file_format(&self) -> FileFormat {
        match &self.kind {
            BufferKind::Text { file_format, .. } => *file_format,
            BufferKind::Terminal { .. } => FileFormat::Lf,
        }
    }

    pub fn text(&self) -> String {
        match &self.kind {
            BufferKind::Text { .. } => self.text.to_string(),
            BufferKind::Terminal { .. } => String::new(),
        }
    }

    pub(crate) fn set_path(&mut self, path: Option<PathBuf>) {
        if let BufferKind::Text { path: p, .. } = &mut self.kind {
            *p = path;
        }
    }

    pub(crate) fn set_file_format(&mut self, format: FileFormat) {
        if let BufferKind::Text { file_format, .. } = &mut self.kind {
            *file_format = format;
        }
    }

    pub(crate) fn eol(&self) -> bool {
        match &self.kind {
            BufferKind::Text { eol, .. } => *eol,
            BufferKind::Terminal { .. } => false,
        }
    }

    pub(crate) fn set_eol(&mut self, eol: bool) {
        if let BufferKind::Text { eol: e, .. } = &mut self.kind {
            *e = eol;
        }
    }

    pub(crate) fn serialized_text(&self) -> String {
        match &self.kind {
            BufferKind::Terminal { .. } => String::new(),
            BufferKind::Text {
                eol,
                empty_terminated_line,
                ..
            } => {
                let internal = self.text.to_string();
                if internal.is_empty() {
                    if *eol && *empty_terminated_line {
                        "\n".to_string()
                    } else {
                        String::new()
                    }
                } else if *eol {
                    format!("{internal}\n")
                } else {
                    internal
                }
            }
        }
    }

    pub(crate) fn line_chars(&self, line: usize) -> Vec<char> {
        self.line(line).unwrap_or_default().chars().collect()
    }

    pub(crate) fn slice_chars(&self, start: usize, end: usize) -> String {
        let len = self.text.len_chars();
        let start = start.min(len);
        let end = end.clamp(start, len);
        self.text.slice(start..end).to_string()
    }

    pub(crate) fn char_len(&self) -> usize {
        self.text.len_chars()
    }

    pub(crate) fn char_at(&self, offset: usize) -> Option<char> {
        if offset < self.text.len_chars() {
            Some(self.text.char(offset))
        } else {
            None
        }
    }

    pub(crate) fn line_start_offset(&self, line: usize) -> usize {
        if line >= self.line_count() {
            return self.text.len_chars();
        }
        self.text.line_to_char(line)
    }

    pub(crate) fn line_end_offset(&self, line: usize) -> usize {
        if line >= self.line_count() {
            return self.text.len_chars();
        }
        self.line_start_offset(line) + self.line_len(line)
    }

    /// Char offset of a (line, col) position. Cols are clamped to line length.
    /// A line index at or past the last line maps to end of buffer.
    pub(crate) fn char_offset(&self, line: usize, col: usize) -> usize {
        if line >= self.line_count() {
            return self.text.len_chars();
        }
        let start = self.text.line_to_char(line);
        let max_col = self.line_len(line);
        start + col.min(max_col)
    }

    pub(crate) fn cursor_at_offset(&self, offset: usize) -> Cursor {
        let len = self.text.len_chars();
        let off = offset.min(len);
        let line = self.text.char_to_line(off);
        let line_start = self.text.line_to_char(line);
        let col = off.saturating_sub(line_start);
        Cursor { line, col }
    }

    pub(crate) fn clamp_normal(&self, cursor: Cursor) -> Cursor {
        let line = cursor.line.min(self.line_count().saturating_sub(1));
        let len = self.line_len(line);
        let max_col = if len == 0 { 0 } else { len - 1 };
        Cursor {
            line,
            col: cursor.col.min(max_col),
        }
    }

    pub(crate) fn clamp_insert(&self, cursor: Cursor) -> Cursor {
        let line = cursor.line.min(self.line_count().saturating_sub(1));
        let len = self.line_len(line);
        Cursor {
            line,
            col: cursor.col.min(len),
        }
    }

    pub(crate) fn begin_group(&mut self) {
        self.undo.begin();
    }

    pub(crate) fn end_group(&mut self) {
        self.undo.end();
    }

    /// Replace the char range [start, end) with `new_text`.
    pub(crate) fn edit_range(&mut self, start: usize, end: usize, new_text: &str) {
        let len = self.text.len_chars();
        let start = start.min(len);
        let end = end.clamp(start, len);
        let removed = self.text.slice(start..end).to_string();
        if removed.is_empty() && new_text.is_empty() {
            return;
        }
        if start < end {
            self.text.remove(start..end);
        }
        if !new_text.is_empty() {
            self.text.insert(start, new_text);
        }
        self.edit_serial = self.edit_serial.wrapping_add(1);
        self.undo.record(Delta {
            start,
            removed,
            inserted: new_text.to_string(),
        });
    }

    pub(crate) fn undo(&mut self, count: usize) -> Option<usize> {
        self.undo.apply_undo(&mut self.text, count.max(1))
    }

    pub(crate) fn redo(&mut self, count: usize) -> Option<usize> {
        self.undo.apply_redo(&mut self.text, count.max(1))
    }

    pub(crate) fn mark_saved(&mut self) {
        self.undo.mark_saved();
    }

    pub(crate) fn replace_all_for_reload(&mut self, text: String, format: FileFormat, eol: bool) {
        let empty_terminated_line = text.is_empty() && eol;
        self.text = Rope::from_str(&text);
        self.undo = UndoStack::default();
        self.set_file_format(format);
        self.set_eol(eol);
        if let BufferKind::Text {
            empty_terminated_line: flag,
            ..
        } = &mut self.kind
        {
            *flag = empty_terminated_line;
        }
    }

    pub(crate) fn is_text(&self) -> bool {
        matches!(self.kind, BufferKind::Text { .. })
    }
}

/// Load a UTF-8 text file, normalizing CRLF line endings to LF while preserving the format.
/// Returns the internal line text (without a trailing newline), the format, and eol flag.
pub(crate) fn load_file(path: &Path) -> Result<(String, FileFormat, bool), String> {
    let bytes = std::fs::read(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "ENOENT".to_string()
        } else {
            format!("E484: Can't open file {}: {}", path.display(), e)
        }
    })?;
    if bytes.contains(&0) {
        return Err(format!(
            "E474: Binary file is not supported: {}",
            path.display()
        ));
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| format!("E474: Invalid UTF-8 in file: {}", path.display()))?;
    if text.contains('\r') {
        let without_crlf = text.replace("\r\n", "\n");
        if without_crlf.contains('\r') {
            return Err(format!(
                "E474: Unsupported CR-only line endings in file: {}",
                path.display()
            ));
        }
        let format = if text.contains("\r\n") {
            FileFormat::CrLf
        } else {
            FileFormat::Lf
        };
        let eol = without_crlf.ends_with('\n');
        let internal = if eol {
            without_crlf[..without_crlf.len().saturating_sub(1)].to_string()
        } else {
            without_crlf
        };
        Ok((internal, format, eol))
    } else {
        let eol = text.ends_with('\n');
        let internal = if eol {
            text[..text.len().saturating_sub(1)].to_string()
        } else {
            text
        };
        Ok((internal, FileFormat::Lf, eol))
    }
}

pub(crate) fn write_file(path: &Path, text: &str, format: FileFormat) -> Result<(), String> {
    let data = match format {
        FileFormat::Lf => text.to_string(),
        FileFormat::CrLf => text.replace('\n', "\r\n"),
    };
    std::fs::write(path, data).map_err(|e| {
        format!(
            "E212: Can't open file for writing: {}: {}",
            path.display(),
            e
        )
    })
}

/// Resolve a user-supplied path against editor cwd, expanding a leading `~`.
pub(crate) fn resolve_path(cwd: &Path, raw: &str) -> PathBuf {
    let expanded = lugide_config::expand_tilde(raw);
    if expanded.is_absolute() {
        expanded
    } else {
        cwd.join(expanded)
    }
}

/// Build normal-form path for equality checks without requiring the file to exist.
pub(crate) fn normalize_path(path: &Path) -> PathBuf {
    if let Ok(canon) = path.canonicalize() {
        return canon;
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };
    let mut out = PathBuf::new();
    for comp in abs.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}
