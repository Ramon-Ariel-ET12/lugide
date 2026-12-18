use crate::{BufferId, Cursor, FileFormat, TerminalId};
use lugide_fs::{DirectoryModel, FsError};
use lugide_syntax::{DocumentSyntax, FoldRange, HighlightGroup, LanguageId, SyntaxEdit};
use ropey::Rope;
use std::borrow::Cow;
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{Metadata, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Syntax parsing/highlighting is skipped above this source size so very
/// large files remain responsive without unbounded memory duplication.
const MAX_SYNTAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug)]
struct Delta {
    start: usize,
    removed: String,
    inserted: String,
    flag_before: bool,
    flag_after: bool,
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
        if self.active.as_ref().is_some_and(|g| !g.is_empty()) {
            // Seal the pre-save part of an open group so later edits in the same
            // insert session cannot hide behind the saved marker. Start a fresh
            // active group to preserve session-level undo grouping until end_group.
            self.end();
            self.begin();
        }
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

    fn apply_undo(
        &mut self,
        rope: &mut Rope,
        empty_flag: &mut bool,
        count: usize,
        folded: &mut HashSet<usize>,
    ) -> Option<usize> {
        self.end();
        let mut done = 0;
        for _ in 0..count {
            let Some(group) = self.undo.pop() else { break };
            for delta in group.deltas.iter().rev() {
                let inserted_len = delta.inserted.chars().count();
                let end = (delta.start + inserted_len).min(rope.len_chars());
                let start = delta.start.min(end);
                let start_line = rope_line_for_char(rope, start);
                let removed_newlines = delta
                    .inserted
                    .as_bytes()
                    .iter()
                    .filter(|b| **b == b'\n')
                    .count();
                let inserted_newlines = delta
                    .removed
                    .as_bytes()
                    .iter()
                    .filter(|b| **b == b'\n')
                    .count();
                *folded =
                    remap_folded_lines(folded, start_line, removed_newlines, inserted_newlines);
                if start < end {
                    rope.remove(start..end);
                }
                if !delta.removed.is_empty() {
                    rope.insert(start, &delta.removed);
                }
                *empty_flag = delta.flag_before;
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

    fn apply_redo(
        &mut self,
        rope: &mut Rope,
        empty_flag: &mut bool,
        count: usize,
        folded: &mut HashSet<usize>,
    ) -> Option<usize> {
        self.end();
        let mut done = 0;
        for _ in 0..count {
            let Some(group) = self.redo.pop() else { break };
            for delta in &group.deltas {
                let removed_len = delta.removed.chars().count();
                let end = (delta.start + removed_len).min(rope.len_chars());
                let start = delta.start.min(end);
                let start_line = rope_line_for_char(rope, start);
                let removed_newlines = delta
                    .removed
                    .as_bytes()
                    .iter()
                    .filter(|b| **b == b'\n')
                    .count();
                let inserted_newlines = delta
                    .inserted
                    .as_bytes()
                    .iter()
                    .filter(|b| **b == b'\n')
                    .count();
                *folded =
                    remap_folded_lines(folded, start_line, removed_newlines, inserted_newlines);
                if start < end {
                    rope.remove(start..end);
                }
                if !delta.inserted.is_empty() {
                    rope.insert(start, &delta.inserted);
                }
                *empty_flag = delta.flag_after;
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

/// Snapshot used to detect external file changes between load/save and before rename.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileStamp {
    len: u64,
    modified: SystemTime,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
}

impl FileStamp {
    fn from_metadata(meta: &Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;

        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        Self {
            len: meta.len(),
            modified,
            #[cfg(unix)]
            dev: meta.dev(),
            #[cfg(unix)]
            ino: meta.ino(),
        }
    }
}

fn stamp_for_path(path: &Path) -> Option<FileStamp> {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => Some(FileStamp::from_metadata(&meta)),
        _ => None,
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

pub struct Buffer {
    pub(crate) id: BufferId,
    pub(crate) kind: BufferKind,
    pub(crate) text: Rope,
    pub(crate) undo: UndoStack,
    pub(crate) edit_serial: u64,
    pub(crate) file_stamp: Option<FileStamp>,
    pub(crate) transaction_depth: usize,
    pub(crate) language: LanguageId,
    pub(crate) syntax: Option<DocumentSyntax>,
    pub(crate) syntax_source: String,
    pub(crate) folded: HashSet<usize>,
    pub(crate) directory: Option<DirectoryModel>,
}

impl std::fmt::Debug for Buffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Buffer")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("language", &self.language)
            .field("edit_serial", &self.edit_serial)
            .field("folded", &self.folded)
            .field("directory", &self.directory.as_ref().map(|d| &d.path))
            .finish_non_exhaustive()
    }
}

impl Clone for Buffer {
    fn clone(&self) -> Self {
        let mut cloned = Self {
            id: self.id,
            kind: self.kind.clone(),
            text: self.text.clone(),
            undo: self.undo.clone(),
            edit_serial: self.edit_serial,
            file_stamp: self.file_stamp.clone(),
            transaction_depth: self.transaction_depth,
            language: self.language,
            syntax: None,
            syntax_source: String::new(),
            folded: self.folded.clone(),
            directory: self.directory.clone(),
        };
        if self.syntax.is_some() {
            cloned.rebuild_syntax();
        }
        cloned
    }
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
        let file_stamp = path.as_deref().and_then(stamp_for_path);
        let language = LanguageId::detect(path.as_deref(), &text);
        let mut buffer = Self {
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
            file_stamp,
            transaction_depth: 0,
            language,
            syntax: None,
            syntax_source: String::new(),
            folded: HashSet::new(),
            directory: None,
        };
        buffer.rebuild_syntax();
        buffer
    }

    pub(crate) fn new_directory(
        id: BufferId,
        path: PathBuf,
        show_hidden: bool,
    ) -> Result<Self, FsError> {
        let model = DirectoryModel::load(&path, show_hidden)?;
        let rendered = model.render_text();
        let text = rendered.strip_suffix('\n').unwrap_or(&rendered).to_string();
        let mut buffer = Self::new_text(
            id,
            Some(path),
            text,
            FileFormat::Lf,
            !rendered.is_empty(),
            false,
        );
        buffer.language = LanguageId::Plain;
        buffer.syntax = None;
        buffer.syntax_source.clear();
        buffer.directory = Some(model);
        Ok(buffer)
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
            file_stamp: None,
            transaction_depth: 0,
            language: LanguageId::Plain,
            syntax: None,
            syntax_source: String::new(),
            folded: HashSet::new(),
            directory: None,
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
            BufferKind::Text { path: Some(p), .. } => {
                if self.directory.is_some() {
                    format!("{} [dir]", p.display())
                } else {
                    p.display().to_string()
                }
            }
            BufferKind::Text { path: None, .. } => "[No Name]".to_string(),
            BufferKind::Terminal { name, .. } => name.clone(),
        }
    }

    pub fn is_directory(&self) -> bool {
        self.directory.is_some()
    }

    pub fn directory_model(&self) -> Option<&DirectoryModel> {
        self.directory.as_ref()
    }

    pub fn is_modified(&self) -> bool {
        match &self.kind {
            BufferKind::Text { .. } => self.undo.modified(),
            BufferKind::Terminal { .. } => false,
        }
    }

    /// True when the backing file is not writable. Directory and terminal
    /// buffers have their own operation semantics and are not reported as
    /// read-only files here.
    pub fn is_readonly(&self) -> bool {
        if self.is_directory() || self.terminal_id().is_some() {
            return false;
        }
        self.path()
            .and_then(|path| std::fs::metadata(path).ok())
            .map(|metadata| metadata.permissions().readonly())
            .unwrap_or(false)
    }

    /// Replace directory buffer text after a reload/apply without losing its
    /// directory mode.
    pub(crate) fn reload_directory(&mut self, model: DirectoryModel) -> Result<(), FsError> {
        let rendered = model.render_text();
        let text = rendered.strip_suffix('\n').unwrap_or(&rendered).to_string();
        self.text = Rope::from_str(&text);
        self.undo = UndoStack::default();
        self.transaction_depth = 0;
        self.folded.clear();
        self.language = LanguageId::Plain;
        self.syntax = None;
        self.syntax_source.clear();
        self.set_eol(!rendered.is_empty());
        self.directory = Some(model);
        self.edit_serial = self.edit_serial.wrapping_add(1);
        Ok(())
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
        let stamp = if self.is_text() {
            path.as_deref().and_then(stamp_for_path)
        } else {
            None
        };
        let language = if self.is_text() {
            let text = self.text.to_string();
            LanguageId::detect(path.as_deref(), &text)
        } else {
            self.language
        };
        if let BufferKind::Text { path: p, .. } = &mut self.kind {
            *p = path;
        }
        if self.is_text() {
            self.file_stamp = stamp;
            if language != self.language || self.syntax.is_none() {
                self.language = language;
                self.rebuild_syntax();
            }
        }
    }

    pub(crate) fn set_file_format(&mut self, format: FileFormat) {
        if let BufferKind::Text { file_format, .. } = &mut self.kind {
            *file_format = format;
        }
    }

    pub(crate) fn file_stamp(&self) -> Option<FileStamp> {
        if self.is_text() {
            self.file_stamp.clone()
        } else {
            None
        }
    }

    pub(crate) fn set_file_stamp(&mut self, stamp: Option<FileStamp>) {
        if self.is_text() {
            self.file_stamp = stamp;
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

    fn empty_terminated_flag(&self) -> bool {
        match &self.kind {
            BufferKind::Text {
                empty_terminated_line,
                ..
            } => *empty_terminated_line,
            BufferKind::Terminal { .. } => false,
        }
    }

    fn set_empty_terminated_flag(&mut self, value: bool) {
        if let BufferKind::Text {
            empty_terminated_line,
            ..
        } = &mut self.kind
        {
            *empty_terminated_line = value;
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
        if self.transaction_depth == 0 {
            self.undo.begin();
        }
    }

    pub(crate) fn end_group(&mut self) {
        if self.transaction_depth == 0 {
            self.undo.end();
        }
    }

    /// Begin a composite transaction that suppresses inner `end_group` calls
    /// (used for one undo group per macro playback).
    pub(crate) fn begin_transaction(&mut self) {
        if self.transaction_depth == 0 {
            self.undo.begin();
        }
        self.transaction_depth = self.transaction_depth.saturating_add(1);
    }

    pub(crate) fn end_transaction(&mut self) {
        if self.transaction_depth > 0 {
            self.transaction_depth -= 1;
            if self.transaction_depth == 0 {
                self.undo.end();
            }
        }
    }

    /// Rebuild syntax state from the current rope text, resetting fold state.
    /// Used for load/reload/language changes; undo/redo and ordinary edits keep
    /// remapped fold state through `rebuild_syntax_keep_folds`.
    pub(crate) fn rebuild_syntax(&mut self) {
        self.folded.clear();
        self.rebuild_syntax_inner();
    }

    fn rebuild_syntax_keep_folds(&mut self) {
        let saved = std::mem::take(&mut self.folded);
        self.rebuild_syntax_inner();
        self.folded = saved;
        self.validate_folds();
    }

    fn rebuild_syntax_inner(&mut self) {
        if !self.is_text() {
            self.syntax = None;
            self.syntax_source.clear();
            return;
        }
        let source = self.text.to_string();
        if self.language == LanguageId::Plain || source.len() > MAX_SYNTAX_BYTES {
            self.syntax = None;
            self.syntax_source.clear();
            return;
        }
        let mut syntax = DocumentSyntax::new(self.language);
        syntax.parse(&source);
        self.syntax = Some(syntax);
        self.syntax_source = source;
    }

    fn validate_folds(&mut self) {
        let Some(syntax) = self.syntax.as_ref() else {
            self.folded.clear();
            return;
        };
        let valid: HashSet<usize> = syntax.folds().iter().map(|fold| fold.start_line).collect();
        self.folded.retain(|line| valid.contains(line));
    }

    /// Replace the char range [start, end) with `new_text`.
    pub(crate) fn edit_range(&mut self, start: usize, end: usize, new_text: &str) {
        let len = self.text.len_chars();
        let start = start.min(len);
        let end = end.clamp(start, len);
        let inserted = normalize_newlines(new_text);
        let removed = self.text.slice(start..end).to_string();
        if removed.is_empty() && inserted.is_empty() {
            return;
        }
        let start_line = rope_line_for_char(&self.text, start);
        let removed_newlines = removed.as_bytes().iter().filter(|b| **b == b'\n').count();
        let inserted_newlines = inserted.as_bytes().iter().filter(|b| **b == b'\n').count();
        let syntax_update = self.syntax.as_ref().map(|_| {
            let start_byte = self.text.char_to_byte(start);
            let old_end_byte = self.text.char_to_byte(end);
            let edit = SyntaxEdit::from_text_change(
                &self.syntax_source,
                start_byte,
                old_end_byte,
                inserted.as_ref(),
            );
            (edit, start_byte, old_end_byte)
        });
        let flag_before = self.empty_terminated_flag();
        if start < end {
            self.text.remove(start..end);
        }
        if !inserted.is_empty() {
            self.text.insert(start, inserted.as_ref());
        }
        let new_empty = self.text.len_chars() == 0;
        let flag_after = if !new_empty {
            false
        } else if !removed.is_empty() {
            removed.contains('\n')
        } else {
            flag_before
        };
        self.set_empty_terminated_flag(flag_after);
        self.edit_serial = self.edit_serial.wrapping_add(1);
        let inserted_owned = inserted.into_owned();
        let remapped = remap_folded_lines(
            &self.folded,
            start_line,
            removed_newlines,
            inserted_newlines,
        );
        self.folded = remapped;
        if let Some((edit, start_byte, old_end_byte)) = syntax_update {
            if start_byte <= self.syntax_source.len()
                && old_end_byte <= self.syntax_source.len()
                && self.syntax_source.is_char_boundary(start_byte)
                && self.syntax_source.is_char_boundary(old_end_byte)
            {
                self.syntax_source
                    .replace_range(start_byte..old_end_byte, &inserted_owned);
                if self.syntax_source.len() <= MAX_SYNTAX_BYTES {
                    if let Some(syntax) = self.syntax.as_mut() {
                        syntax.apply_edit(edit, &self.syntax_source);
                    }
                    self.validate_folds();
                } else {
                    self.syntax = None;
                    self.syntax_source.clear();
                    self.folded.clear();
                }
            } else {
                self.rebuild_syntax_keep_folds();
            }
        }
        self.undo.record(Delta {
            start,
            removed,
            inserted: inserted_owned,
            flag_before,
            flag_after,
        });
    }

    pub(crate) fn undo(&mut self, count: usize) -> Option<usize> {
        let mut flag = self.empty_terminated_flag();
        let mut folded = std::mem::take(&mut self.folded);
        let done = self
            .undo
            .apply_undo(&mut self.text, &mut flag, count.max(1), &mut folded);
        if done.is_some() {
            self.folded = folded;
            self.set_empty_terminated_flag(flag);
            self.edit_serial = self.edit_serial.wrapping_add(1);
            self.rebuild_syntax_keep_folds();
        } else {
            self.folded = folded;
        }
        done
    }

    pub(crate) fn redo(&mut self, count: usize) -> Option<usize> {
        let mut flag = self.empty_terminated_flag();
        let mut folded = std::mem::take(&mut self.folded);
        let done = self
            .undo
            .apply_redo(&mut self.text, &mut flag, count.max(1), &mut folded);
        if done.is_some() {
            self.folded = folded;
            self.set_empty_terminated_flag(flag);
            self.edit_serial = self.edit_serial.wrapping_add(1);
            self.rebuild_syntax_keep_folds();
        } else {
            self.folded = folded;
        }
        done
    }

    pub(crate) fn mark_saved(&mut self) {
        self.undo.mark_saved();
    }

    pub(crate) fn replace_all_for_reload(&mut self, text: String, format: FileFormat, eol: bool) {
        let empty_terminated_line = text.is_empty() && eol;
        let path = self.path().map(Path::to_path_buf);
        self.text = Rope::from_str(&text);
        self.undo = UndoStack::default();
        self.transaction_depth = 0;
        self.set_file_format(format);
        self.set_eol(eol);
        if let BufferKind::Text {
            empty_terminated_line: flag,
            ..
        } = &mut self.kind
        {
            *flag = empty_terminated_line;
        }
        self.file_stamp = path.as_deref().and_then(stamp_for_path);
        let text_for_detect = self.text.to_string();
        self.language = LanguageId::detect(path.as_deref(), &text_for_detect);
        self.rebuild_syntax();
    }

    pub(crate) fn is_text(&self) -> bool {
        matches!(self.kind, BufferKind::Text { .. })
    }

    pub fn language(&self) -> LanguageId {
        self.language
    }

    /// Cached syntax highlight spans for one display line as
    /// `(start_char, end_char, group)` relative to the line content.
    pub fn syntax_line_spans(&self, line: usize) -> Vec<(usize, usize, HighlightGroup)> {
        let Some(syntax) = self.syntax.as_ref() else {
            return Vec::new();
        };
        if line >= self.line_count() {
            return Vec::new();
        }
        let Some(range) = syntax.line_byte_range(line) else {
            return Vec::new();
        };
        let line_text = self.line(line).unwrap_or_default();
        let text_len = line_text.chars().count();
        let source = &self.syntax_source;
        if range.start > source.len() || range.end > source.len() {
            return Vec::new();
        }
        let line_start = range.start;
        let mut out = Vec::new();
        for span in syntax.highlights_for_line(line) {
            let start = span.start_byte.max(range.start);
            let end = span.end_byte.min(range.end);
            if start >= end {
                continue;
            }
            if !source.is_char_boundary(start) || !source.is_char_boundary(end) {
                continue;
            }
            let rel_start = start - line_start;
            let rel_end = end - line_start;
            let chars_before_start = source[line_start..start].chars().count();
            let chars_before_end = source[line_start..end].chars().count();
            let c_start = chars_before_start.min(text_len);
            let c_end = chars_before_end.min(text_len);
            if c_start < c_end {
                let _ = (rel_start, rel_end);
                out.push((c_start, c_end, span.group));
            }
        }
        out
    }

    pub fn syntax_folds(&self) -> Vec<FoldRange> {
        self.syntax
            .as_ref()
            .map(|syntax| syntax.folds().to_vec())
            .unwrap_or_default()
    }

    /// Innermost syntax fold containing `line`.
    pub fn fold_at(&self, line: usize) -> Option<FoldRange> {
        self.syntax_folds()
            .into_iter()
            .filter(|fold| fold.start_line <= line && line <= fold.end_line)
            .min_by_key(|fold| fold.end_line.saturating_sub(fold.start_line))
    }

    pub(crate) fn is_folded_start(&self, line: usize) -> bool {
        self.folded.contains(&line)
    }

    /// Range of a closed fold starting at `line`, if any.
    pub fn closed_fold_at(&self, line: usize) -> Option<FoldRange> {
        if !self.folded.contains(&line) {
            return None;
        }
        self.syntax_folds()
            .into_iter()
            .find(|fold| fold.start_line == line)
    }

    /// If `line` is hidden inside a closed fold, return the enclosing fold.
    pub(crate) fn hidden_fold_covering(&self, line: usize) -> Option<FoldRange> {
        self.syntax_folds().into_iter().find(|fold| {
            self.folded.contains(&fold.start_line)
                && fold.start_line < line
                && line <= fold.end_line
        })
    }

    /// Closed fold containing `line`, including its header line.
    pub fn closed_fold_covering(&self, line: usize) -> Option<FoldRange> {
        self.syntax_folds().into_iter().find(|fold| {
            self.folded.contains(&fold.start_line)
                && fold.start_line <= line
                && line <= fold.end_line
        })
    }

    /// Snap a line inside a closed fold to its visible header line.
    pub fn snap_to_visible_line(&self, line: usize, folds_enabled: bool) -> usize {
        if !folds_enabled {
            return line;
        }
        self.hidden_fold_covering(line)
            .map(|fold| fold.start_line)
            .unwrap_or(line)
    }

    /// Next visible logical line after `line`, jumping past closed fold bodies.
    pub fn next_visible_line(&self, line: usize, folds_enabled: bool) -> Option<usize> {
        let count = self.line_count();
        if count == 0 {
            return None;
        }
        let next = if folds_enabled {
            if let Some(fold) = self.closed_fold_at(line) {
                fold.end_line.saturating_add(1)
            } else {
                line.saturating_add(1)
            }
        } else {
            line.saturating_add(1)
        };
        if next >= count {
            None
        } else {
            Some(next)
        }
    }

    /// Previous visible logical line before `line`, landing on a fold header
    /// rather than its hidden body.
    pub fn previous_visible_line(&self, line: usize, folds_enabled: bool) -> Option<usize> {
        if line == 0 {
            return None;
        }
        let mut prev = line.saturating_sub(1);
        if folds_enabled {
            if let Some(fold) = self.hidden_fold_covering(prev) {
                prev = fold.start_line;
            }
        }
        Some(prev)
    }

    /// Summary of a folded range's header for the folded-line placeholder.
    pub fn fold_summary(&self, fold: FoldRange) -> String {
        let header = self
            .line(fold.start_line)
            .unwrap_or_default()
            .trim()
            .to_string();
        let max_chars = 48usize;
        let mut summary: String = header.chars().take(max_chars).collect();
        if header.chars().count() > max_chars {
            summary.push('…');
        }
        summary
    }

    pub(crate) fn toggle_fold_at(&mut self, line: usize) -> Option<bool> {
        if self.folded.contains(&line) {
            self.folded.remove(&line);
            return Some(false);
        }
        if let Some(fold) = self.fold_at(line) {
            self.folded.insert(fold.start_line);
            return Some(true);
        }
        None
    }

    pub(crate) fn close_fold_at(&mut self, line: usize) -> bool {
        let Some(fold) = self.fold_at(line) else {
            return false;
        };
        self.folded.insert(fold.start_line);
        true
    }

    pub(crate) fn open_fold_at(&mut self, line: usize) -> bool {
        let mut changed = false;
        if self.folded.remove(&line) {
            changed = true;
        }
        if let Some(fold) = self.fold_at(line) {
            if self.folded.remove(&fold.start_line) {
                changed = true;
            }
        }
        changed
    }

    pub(crate) fn open_all_folds(&mut self) {
        self.folded.clear();
    }

    pub(crate) fn close_all_folds(&mut self) {
        self.folded = self
            .syntax_folds()
            .into_iter()
            .map(|f| f.start_line)
            .collect();
    }
}

fn rope_line_for_char(rope: &Rope, char_idx: usize) -> usize {
    if rope.len_chars() == 0 {
        return 0;
    }
    // Clamp to the last character so an insertion at EOF maps to the final line.
    rope.char_to_line(char_idx.min(rope.len_chars().saturating_sub(1)))
}

fn remap_folded_lines(
    folded: &HashSet<usize>,
    start_line: usize,
    removed_newlines: usize,
    inserted_newlines: usize,
) -> HashSet<usize> {
    let delta = inserted_newlines as isize - removed_newlines as isize;
    let removed_end = start_line.saturating_add(removed_newlines);
    let mut remapped = HashSet::new();
    for &line in folded {
        let mapped = if line <= start_line {
            Some(line)
        } else if line > removed_end {
            let shifted = line as isize + delta;
            (shifted >= 0).then_some(shifted as usize)
        } else {
            None
        };
        if let Some(mapped) = mapped {
            remapped.insert(mapped);
        }
    }
    remapped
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

fn write_error(path: &Path, stage: &str, reason: impl std::fmt::Display) -> String {
    format!(
        "E212: Can't open file for writing: {}: {}: {}",
        path.display(),
        stage,
        reason
    )
}

fn normalize_newlines(input: &str) -> Cow<'_, str> {
    if !input.contains('\r') {
        return Cow::Borrowed(input);
    }
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(ch);
        }
    }
    Cow::Owned(out)
}

fn has_trailing_separator(path: &Path) -> bool {
    let text = path.as_os_str().to_string_lossy();
    text.ends_with('/') || (cfg!(windows) && text.ends_with('\\'))
}

fn parent_dir(path: &Path) -> PathBuf {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

fn retry_interrupted<T, F>(mut action: F) -> std::io::Result<T>
where
    F: FnMut() -> std::io::Result<T>,
{
    loop {
        match action() {
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            result => return result,
        }
    }
}

fn encode_for_write(text: &str, format: FileFormat) -> Vec<u8> {
    match format {
        FileFormat::Lf => text.as_bytes().to_vec(),
        FileFormat::CrLf => {
            let extra = text.bytes().filter(|b| *b == b'\n').count();
            let mut out = String::with_capacity(text.len().saturating_add(extra));
            let mut prev = '\0';
            for ch in text.chars() {
                if ch == '\n' && prev != '\r' {
                    out.push('\r');
                }
                out.push(ch);
                prev = ch;
            }
            out.into_bytes()
        }
    }
}

fn resolve_write_target(path: &Path) -> Result<(PathBuf, Option<Metadata>), String> {
    const MAX_SYMLINK_DEPTH: usize = 40;
    let mut current = path.to_path_buf();
    let mut depth = 0usize;
    loop {
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                if depth >= MAX_SYMLINK_DEPTH {
                    return Err(write_error(
                        path,
                        "symlink",
                        "too many levels of symbolic links (possible symlink loop)",
                    ));
                }
                let link =
                    std::fs::read_link(&current).map_err(|e| write_error(path, "symlink", e))?;
                let base = parent_dir(&current);
                current = if link.is_absolute() {
                    link
                } else {
                    base.join(link)
                };
                depth += 1;
            }
            Ok(meta) if meta.is_dir() => {
                return Err(write_error(path, "validate", "target is a directory"));
            }
            Ok(meta) if meta.is_file() => {
                let canonical = std::fs::canonicalize(&current).unwrap_or_else(|_| current.clone());
                let meta =
                    std::fs::metadata(&canonical).map_err(|e| write_error(path, "open", e))?;
                if meta.is_dir() {
                    return Err(write_error(path, "validate", "target is a directory"));
                }
                if !meta.is_file() {
                    return Err(write_error(
                        path,
                        "validate",
                        "target is not a regular file",
                    ));
                }
                return Ok((canonical, Some(meta)));
            }
            Ok(_) => {
                return Err(write_error(
                    path,
                    "validate",
                    "target is not a regular file",
                ));
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                let dir = parent_dir(&current);
                match std::fs::metadata(&dir) {
                    Ok(meta) if meta.is_dir() => {}
                    Ok(_) => {
                        return Err(write_error(
                            path,
                            "validate",
                            format!("parent is not a directory: {}", dir.display()),
                        ));
                    }
                    Err(e) if e.kind() == ErrorKind::NotFound => {
                        return Err(write_error(
                            path,
                            "validate",
                            format!("parent directory does not exist: {}", dir.display()),
                        ));
                    }
                    Err(e) => {
                        return Err(write_error(
                            path,
                            "validate",
                            format!("cannot access parent directory {}: {}", dir.display(), e),
                        ));
                    }
                }
                return Ok((current, None));
            }
            Err(e) => {
                return Err(write_error(
                    path,
                    "validate",
                    format!("cannot resolve target {}: {}", current.display(), e),
                ));
            }
        }
    }
}

enum ExistingState {
    Missing,
    Regular(FileStamp),
    Other,
}

fn probe_target_state(target: &Path) -> std::io::Result<ExistingState> {
    match std::fs::symlink_metadata(target) {
        Ok(meta) => {
            if meta.file_type().is_file() {
                Ok(ExistingState::Regular(FileStamp::from_metadata(&meta)))
            } else {
                Ok(ExistingState::Other)
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(ExistingState::Missing),
        Err(e) => Err(e),
    }
}

struct TempFileGuard {
    path: PathBuf,
    active: bool,
}

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, active: true }
    }

    fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Atomically write `text` to `path` (per-file atomicity only; not a multi-file transaction).
///
/// Writes through final-component symlinks to the resolved target instead of replacing the
/// symlink. Creates a unique temporary file in the destination directory, writes/flushes/
/// fsyncs it, preserves the existing file's Unix permission bits, then renames it over the
/// target and best-effort fsyncs the parent directory. Requires write permission on the
/// destination directory. Because replacement is by rename, ownership is preserved only
/// when the current user owns the new inode (the normal same-user case); cross-owner
/// ownership, xattrs, and ACLs are not preserved.
///
/// With `expected` set, an external modification or removal (before or during the write)
/// aborts the save and removes the temporary file unless `force` is true. Read-only
/// existing files are rejected unless `force` is true (and the OS permits the rename).
/// Returns the new stamp of the saved target.
pub(crate) fn write_file_checked(
    path: &Path,
    text: &str,
    format: FileFormat,
    expected: Option<&FileStamp>,
    expect_absent: bool,
    force: bool,
) -> Result<FileStamp, String> {
    if path.as_os_str().is_empty() {
        return Err(
            "E212: Can't open file for writing: <empty path>: validate: file path is empty"
                .to_string(),
        );
    }
    if has_trailing_separator(path) {
        return Err(write_error(path, "validate", "target is a directory path"));
    }

    let (target, existing_meta) = resolve_write_target(path)?;
    let existing_stamp = existing_meta.as_ref().map(FileStamp::from_metadata);

    if existing_meta.is_some() && !force {
        match OpenOptions::new().write(true).open(&target) {
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::PermissionDenied => {
                return Err(write_error(
                    path,
                    "open",
                    format!("{e} (file is read-only or not writable; use ! to force)"),
                ));
            }
            Err(e) => return Err(write_error(path, "open", e)),
        }
    }

    let baseline_state = if force {
        None
    } else if let Some(expected_stamp) = expected {
        match existing_stamp.as_ref() {
            Some(current) if current == expected_stamp => {
                Some(ExistingState::Regular((*expected_stamp).clone()))
            }
            Some(_) => {
                return Err(write_error(
                    path,
                    "changed on disk",
                    "file was modified since it was last read (use ! to overwrite)",
                ));
            }
            None => {
                return Err(write_error(
                    path,
                    "changed on disk",
                    "file was removed since it was last read (use ! to overwrite)",
                ));
            }
        }
    } else if expect_absent {
        if existing_stamp.is_some() {
            return Err(write_error(
                path,
                "changed on disk",
                "file was created on disk since the buffer was opened (use ! to overwrite)",
            ));
        }
        Some(ExistingState::Missing)
    } else {
        Some(match &existing_stamp {
            Some(stamp) => ExistingState::Regular((*stamp).clone()),
            None => ExistingState::Missing,
        })
    };

    let data = encode_for_write(text, format);
    let dir = parent_dir(&target);
    let file_name = target
        .file_name()
        .ok_or_else(|| write_error(path, "validate", "target path has no file name"))?;
    let mut prefix = OsString::from(".");
    prefix.push(file_name);
    prefix.push(".lugide-tmp-");
    let pid = std::process::id();

    let mut maybe_file = None;
    let mut temp_path = PathBuf::new();
    for _ in 0..256 {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut name = prefix.clone();
        name.push(format!("{pid}-{seq}"));
        let candidate = dir.join(&name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                temp_path = candidate;
                maybe_file = Some(file);
                break;
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(write_error(path, "temp open", e)),
        }
    }
    let Some(mut file) = maybe_file else {
        return Err(write_error(
            path,
            "temp open",
            "could not create a unique temporary file",
        ));
    };
    let mut guard = TempFileGuard::new(temp_path.clone());

    file.write_all(&data)
        .map_err(|e| write_error(path, "write", e))?;
    retry_interrupted(|| file.flush()).map_err(|e| write_error(path, "flush", e))?;

    #[cfg(unix)]
    {
        if let Some(meta) = &existing_meta {
            use std::os::unix::fs::PermissionsExt;
            let mode = meta.permissions().mode() & 0o7777;
            let perms = std::fs::Permissions::from_mode(mode);
            file.set_permissions(perms)
                .map_err(|e| write_error(path, "permissions", e))?;
        }
    }
    #[cfg(not(unix))]
    {
        if let Some(meta) = &existing_meta {
            file.set_permissions(meta.permissions())
                .map_err(|e| write_error(path, "permissions", e))?;
        }
    }

    retry_interrupted(|| file.sync_all()).map_err(|e| write_error(path, "fsync", e))?;

    let temp_stamp = std::fs::metadata(&temp_path)
        .map(|meta| FileStamp::from_metadata(&meta))
        .map_err(|e| write_error(path, "stat", e))?;
    drop(file);

    if let Some(baseline) = &baseline_state {
        let current_state =
            probe_target_state(&target).map_err(|e| write_error(path, "stat", e))?;
        let unchanged = match (baseline, &current_state) {
            (ExistingState::Missing, ExistingState::Missing) => true,
            (ExistingState::Regular(a), ExistingState::Regular(b)) => a == b,
            _ => false,
        };
        if !unchanged {
            return Err(write_error(
                path,
                "changed during write",
                "file changed on disk during save (use ! to overwrite)",
            ));
        }
    }

    std::fs::rename(&temp_path, &target).map_err(|e| write_error(path, "rename", e))?;
    guard.disarm();

    #[cfg(unix)]
    {
        if let Ok(dir_file) = std::fs::File::open(&dir) {
            let _ = dir_file.sync_all();
        }
    }

    let stamp = std::fs::metadata(&target)
        .map(|meta| FileStamp::from_metadata(&meta))
        .unwrap_or(temp_stamp);
    Ok(stamp)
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
