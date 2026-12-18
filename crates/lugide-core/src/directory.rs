//! Oil-style editable directory buffers and filesystem transaction workflow.

use crate::buffer::{normalize_path, resolve_path};
use crate::editor::{InsertEntry, Pending};
use crate::{Buffer, BufferId, Cursor, Editor, EditorAction, EditorEvent, MessageLevel, Mode};
use lugide_fs::{DirectoryModel, FsOp, FsPlan};
use lugide_input::{KeyCode, KeyEvent};
use std::path::Path;

pub(crate) fn entry_metadata_summary(entry: &lugide_fs::DirEntry) -> String {
    let kind = if entry.kind.is_dir() {
        "dir"
    } else if entry.kind.is_symlink() {
        "link"
    } else {
        "file"
    };
    let readonly = if entry.readonly { " ro" } else { "" };
    format!(
        "{} {} {} {} {}{}",
        entry.icon(),
        entry.name,
        kind,
        entry.size_display(),
        entry.permissions_display(),
        readonly
    )
}

impl Editor {
    fn directory_has_unsaved_changes(&mut self, action: &str) -> bool {
        if self.active_buffer().is_directory() && self.active_buffer().is_modified() {
            self.notify(
                MessageLevel::Error,
                format!(
                    "E37: No write since last change before {action} (use :w to apply or :e! to discard)"
                ),
            );
            true
        } else {
            false
        }
    }

    pub(crate) fn open_directory_in_new_buffer(
        &mut self,
        path: &Path,
        show_hidden: bool,
    ) -> Result<BufferId, String> {
        let normalized = normalize_path(path);
        if let Some(existing) = self
            .buffers
            .iter()
            .find(|b| b.is_directory() && b.path().is_some_and(|p| normalize_path(p) == normalized))
            .map(Buffer::id)
        {
            return Ok(existing);
        }
        let id = self.next_buffer_id;
        self.next_buffer_id += 1;
        let buffer = Buffer::new_directory(id, normalized, show_hidden)
            .map_err(|err| format!("E484: Can't open directory {}: {err}", path.display()))?;
        self.buffers.push(buffer);
        self.emit(EditorEvent::BufferOpened {
            buffer: id,
            path: Some(path.to_path_buf()),
        });
        Ok(id)
    }

    pub(crate) fn open_directory_in_current(
        &mut self,
        path: &Path,
        show_hidden: bool,
    ) -> Result<(), String> {
        let id = self.open_directory_in_new_buffer(path, show_hidden)?;
        self.switch_to_buffer(id);
        Ok(())
    }

    pub(crate) fn cmd_directory(&mut self, path: Option<String>, bang: bool) -> Result<(), String> {
        if path.is_none() && self.active_buffer().is_directory() {
            return self.reload_directory_buffer(false, bang);
        }
        let resolved = match path {
            Some(raw) => resolve_path(&self.cwd, &raw),
            None => {
                if let Some(current) = self.active_buffer().path() {
                    if self.active_buffer().is_directory() {
                        current.to_path_buf()
                    } else {
                        current
                            .parent()
                            .map(Path::to_path_buf)
                            .unwrap_or_else(|| self.cwd.clone())
                    }
                } else {
                    self.cwd.clone()
                }
            }
        };
        if self.active_buffer().is_directory()
            && self.active_buffer().is_modified()
            && !bang
            && self
                .active_buffer()
                .path()
                .is_some_and(|current| normalize_path(current) != normalize_path(&resolved))
        {
            return Err(
                "E37: No write since last change before opening another directory (use :w to apply or :e! to discard)"
                    .to_string(),
            );
        }
        if self.active_buffer().is_directory()
            && self
                .active_buffer()
                .path()
                .is_some_and(|current| normalize_path(current) == normalize_path(&resolved))
        {
            return self.reload_directory_buffer(false, bang);
        }
        if !resolved.is_dir() {
            return Err(format!(
                "E344: Can't find directory in directory path: {}",
                resolved.display()
            ));
        }
        let show_hidden = self
            .active_buffer()
            .directory_model()
            .map(|model| model.show_hidden)
            .unwrap_or(false);
        self.open_directory_in_current(&resolved, show_hidden)?;
        let path = self
            .active_buffer()
            .directory_model()
            .map(|model| model.path.clone())
            .unwrap_or(resolved);
        let count = self
            .active_buffer()
            .directory_model()
            .map(|model| model.entries.len())
            .unwrap_or(0);
        self.notify(
            MessageLevel::Info,
            format!("\"{}\" [Directory] {count} entries", path.display()),
        );
        Ok(())
    }

    pub(crate) fn reload_directory_buffer(
        &mut self,
        toggle_hidden: bool,
        force: bool,
    ) -> Result<(), String> {
        let Some(model) = self.active_buffer().directory_model().cloned() else {
            return Err("E492: Not a directory buffer".to_string());
        };
        if self.active_buffer().is_modified() && !force {
            return Err("E37: No write since last change (add ! to override)".to_string());
        }
        let show_hidden = if toggle_hidden {
            !model.show_hidden
        } else {
            model.show_hidden
        };
        let new_model = DirectoryModel::load(&model.path, show_hidden).map_err(|err| {
            format!(
                "E484: Can't reload directory {}: {err}",
                model.path.display()
            )
        })?;
        let count = new_model.entries.len();
        let path = new_model.path.clone();
        let bid = self.active_buffer_id();
        if let Some(buf) = self.buffer_mut(bid) {
            buf.reload_directory(new_model)
                .map_err(|err| err.to_string())?;
        }
        self.reset_active_window_view();
        self.emit(EditorEvent::BufferChanged { buffer: bid });
        self.notify(
            MessageLevel::Info,
            format!(
                "\"{}\" [Directory] refreshed ({count} entries{})",
                path.display(),
                if show_hidden { ", hidden shown" } else { "" }
            ),
        );
        Ok(())
    }

    pub(crate) fn handle_directory_normal_key(
        &mut self,
        key: KeyEvent,
    ) -> Option<Vec<EditorAction>> {
        if self.mode != Mode::Normal
            || self.input.pending != Pending::None
            || self.input.operator.is_some()
            || self.input.count.is_some()
            || !self.active_buffer().is_directory()
        {
            return None;
        }
        if key.modifiers.ctrl || key.modifiers.alt {
            return None;
        }
        match key.code {
            KeyCode::Char('h') => {
                if self.directory_has_unsaved_changes("navigating to parent") {
                    return Some(Vec::new());
                }
                let (parent, show_hidden) = self
                    .active_buffer()
                    .directory_model()
                    .map(|model| {
                        (
                            model.path.parent().map(Path::to_path_buf),
                            model.show_hidden,
                        )
                    })
                    .unwrap_or((None, false));
                match parent {
                    Some(parent) => {
                        if let Err(err) = self.open_directory_in_current(&parent, show_hidden) {
                            self.notify(MessageLevel::Error, err);
                        }
                    }
                    None => self.notify(MessageLevel::Error, "Already at filesystem root"),
                }
                Some(Vec::new())
            }
            KeyCode::Char('l') | KeyCode::Enter => {
                if self.directory_has_unsaved_changes("opening an entry") {
                    return Some(Vec::new());
                }
                self.open_directory_selection();
                Some(Vec::new())
            }
            KeyCode::Char('a') => {
                let last_line = self.active_buffer().line_count().saturating_sub(1);
                if let Some(w) = self.window_mut(self.active_window) {
                    w.cursor = Cursor {
                        line: last_line,
                        col: 0,
                    };
                    w.desired_col = None;
                }
                self.enter_insert(InsertEntry::OpenBelow, 1);
                Some(Vec::new())
            }
            KeyCode::Char('d') => {
                self.stage_directory_delete();
                Some(Vec::new())
            }
            KeyCode::Char('r') => {
                let cursor = self.active_cursor();
                if self
                    .active_buffer()
                    .line(cursor.line)
                    .is_some_and(|line| line.is_empty())
                {
                    self.notify(MessageLevel::Error, "No directory entry to rename");
                    return Some(Vec::new());
                }
                // Put the cursor at the end of the filename in Insert mode so
                // Backspace edits it naturally and Ctrl-U replaces it.
                self.enter_insert(InsertEntry::UpperA, 1);
                self.notify(
                    MessageLevel::Info,
                    "Edit filename (Ctrl-U clears); press Esc then :w to apply".to_string(),
                );
                Some(Vec::new())
            }
            KeyCode::Char('C') => {
                self.enter_cmdline(crate::CmdlineKind::Ex, "DirectoryCopy ");
                Some(Vec::new())
            }
            KeyCode::Char('R') => {
                if let Err(err) = self.reload_directory_buffer(false, false) {
                    self.notify(MessageLevel::Error, err);
                }
                Some(Vec::new())
            }
            KeyCode::Char('.') => {
                if let Err(err) = self.reload_directory_buffer(true, false) {
                    self.notify(MessageLevel::Error, err);
                }
                Some(Vec::new())
            }
            KeyCode::Char('q') | KeyCode::Esc => {
                let actions = self.close_directory_buffer();
                Some(actions)
            }
            _ => None,
        }
    }

    fn open_directory_selection(&mut self) {
        let cursor = self.active_cursor();
        let line_text = self.active_buffer().line(cursor.line).unwrap_or_default();
        if line_text.is_empty() {
            self.notify(MessageLevel::Info, "Empty directory line");
            return;
        }
        let selected = {
            let Some(model) = self.active_buffer().directory_model() else {
                return;
            };
            let rendered: Vec<String> = model.render_text().lines().map(str::to_string).collect();
            if rendered.get(cursor.line).map(|s| s.as_str()) != Some(line_text.as_str()) {
                self.notify(
                    MessageLevel::Error,
                    "Directory buffer has unsaved edits; :w applies them first",
                );
                return;
            }
            model
                .entries
                .get(cursor.line)
                .map(|entry| entry.path.clone())
        };
        let Some(path) = selected else {
            self.notify(MessageLevel::Info, "No entry selected");
            return;
        };
        let Ok(metadata) = std::fs::metadata(&path) else {
            self.notify(
                MessageLevel::Error,
                format!(
                    "E484: Can't open {}: broken or missing target",
                    path.display()
                ),
            );
            return;
        };
        if metadata.is_dir() {
            let show_hidden = self
                .active_buffer()
                .directory_model()
                .map(|model| model.show_hidden)
                .unwrap_or(false);
            if let Err(err) = self.open_directory_in_current(&path, show_hidden) {
                self.notify(MessageLevel::Error, err);
            }
            return;
        }
        let normalized = normalize_path(&path);
        if let Some(existing) = self
            .buffers
            .iter()
            .find(|b| {
                !b.is_directory() && b.path().is_some_and(|p| normalize_path(p) == normalized)
            })
            .map(Buffer::id)
        {
            self.switch_to_buffer(existing);
            return;
        }
        match self.open_path_in_new_buffer(&path) {
            Ok(id) => {
                self.switch_to_buffer(id);
                self.notify(MessageLevel::Info, format!("\"{}\"", path.display()));
            }
            Err(err) => self.notify(MessageLevel::Error, err),
        }
    }

    fn stage_directory_delete(&mut self) {
        let cursor = self.active_cursor();
        let bid = self.active_buffer_id();
        let line_count = self.active_buffer().line_count();
        let line_text = self.active_buffer().line(cursor.line).unwrap_or_default();
        if line_text.is_empty() && line_count <= 1 {
            self.notify(MessageLevel::Info, "Nothing to delete");
            return;
        }
        if let Some(buf) = self.buffer_mut(bid) {
            buf.begin_group();
            if line_count <= 1 {
                buf.edit_range(0, buf.char_len(), "");
            } else if cursor.line + 1 < line_count {
                let start = buf.line_start_offset(cursor.line);
                let end = buf.line_start_offset(cursor.line + 1);
                buf.edit_range(start, end, "");
            } else {
                let start = buf.line_start_offset(cursor.line).saturating_sub(1);
                let end = buf.char_len();
                buf.edit_range(start, end, "");
            }
            buf.end_group();
        }
        let new_last = self.active_buffer().line_count().saturating_sub(1);
        let line = cursor.line.min(new_last);
        if let Some(w) = self.window_mut(self.active_window) {
            w.cursor = Cursor { line, col: 0 };
            w.desired_col = None;
        }
        self.emit(EditorEvent::BufferChanged { buffer: bid });
        self.notify(
            MessageLevel::Info,
            "Entry removal staged; run :w to apply".to_string(),
        );
    }

    pub(crate) fn cmd_directory_copy(&mut self, destination: &str) -> Result<(), String> {
        let Some(model) = self.active_buffer().directory_model().cloned() else {
            return Err("E492: Not a directory buffer".to_string());
        };
        let cursor = self.active_cursor();
        let rendered: Vec<String> = model.render_text().lines().map(str::to_string).collect();
        let Some(line_text) = self.active_buffer().line(cursor.line) else {
            return Err("E471: No entry selected".to_string());
        };
        if rendered.get(cursor.line).map(|s| s.as_str()) != Some(line_text.as_str()) {
            return Err(
                "Directory buffer has unsaved edits; :w applies them before copying".to_string(),
            );
        }
        let Some(entry) = model.entries.get(cursor.line) else {
            return Err("E471: No entry selected".to_string());
        };
        let source = entry.path.clone();
        let dest_raw = destination.trim();
        if dest_raw.is_empty() {
            return Err("E471: Argument required".to_string());
        }
        let dest_path = if Path::new(dest_raw).is_absolute() {
            Path::new(dest_raw).to_path_buf()
        } else {
            model.path.join(dest_raw)
        };
        lugide_fs::copy_entry(&source, &dest_path).map_err(|err| err.to_string())?;
        if !self.active_buffer().is_modified() {
            let _ = self.reload_directory_buffer(false, true);
        } else {
            self.notify(
                MessageLevel::Info,
                format!(
                    "Copied {} -> {} (press R to refresh)",
                    source.display(),
                    dest_path.display()
                ),
            );
        }
        Ok(())
    }

    fn close_directory_buffer(&mut self) -> Vec<EditorAction> {
        if self.active_buffer().is_modified() {
            self.notify(
                MessageLevel::Error,
                "E37: No write since last change (add ! to override)",
            );
            return Vec::new();
        }
        if self.windows.len() > 1 {
            let wid = self.active_window;
            return match self.close_window_actions(wid, false) {
                Ok(actions) => actions,
                Err(err) => {
                    self.notify(MessageLevel::Error, err);
                    Vec::new()
                }
            };
        }
        let dir_id = self.active_buffer_id();
        let fallback = self
            .buffers
            .iter()
            .find(|b| b.id() != dir_id)
            .map(Buffer::id);
        if let Some(id) = fallback {
            self.switch_to_buffer(id);
        } else {
            let id = self.next_buffer_id;
            self.next_buffer_id += 1;
            self.buffers.push(Buffer::new_text(
                id,
                None,
                String::new(),
                crate::FileFormat::Lf,
                true,
                false,
            ));
            self.switch_to_buffer(id);
        }
        if let Some(index) = self.buffer_index(dir_id) {
            self.buffers.remove(index);
            self.buffer_options.remove(&dir_id);
            self.emit(EditorEvent::BufferClosed { buffer: dir_id });
        }
        Vec::new()
    }

    pub(crate) fn write_directory_buffer(&mut self, path: Option<String>, bang: bool) -> bool {
        if path.is_some() {
            self.notify(
                MessageLevel::Error,
                "E382: Cannot write a directory buffer to a file",
            );
            return false;
        }
        let Some(model) = self.active_buffer().directory_model().cloned() else {
            return false;
        };
        let edited = self.active_buffer().text();
        let plan = match model.plan_edited(&edited, true) {
            Ok(plan) => plan,
            Err(err) => {
                self.notify(MessageLevel::Error, err.to_string());
                return false;
            }
        };
        if plan.ops().is_empty() {
            // Discard formatting-only edits (for example extra blank lines) so
            // the buffer becomes clean again when nothing changed on disk.
            if let Ok(model) = DirectoryModel::load(&model.path, model.show_hidden) {
                let bid = self.active_buffer_id();
                if let Some(buf) = self.buffer_mut(bid) {
                    let _ = buf.reload_directory(model);
                }
                self.reset_active_window_view();
                self.emit(EditorEvent::BufferChanged { buffer: bid });
            }
            self.notify(MessageLevel::Info, "No directory changes to apply");
            return true;
        }
        let destructive = plan
            .ops()
            .iter()
            .any(|op| matches!(op, FsOp::Delete { .. }));
        if destructive && !bang {
            self.dir_confirm = Some(plan);
            self.notify(
                MessageLevel::Warning,
                "Directory change deletes entries; press y to confirm or n to cancel".to_string(),
            );
            return false;
        }
        self.apply_directory_plan(plan)
    }

    fn apply_directory_plan(&mut self, plan: FsPlan) -> bool {
        let Some(model) = self.active_buffer().directory_model().cloned() else {
            return false;
        };
        let show_hidden = model.show_hidden;
        let base = model.path.clone();
        let report = match plan.apply_report() {
            Ok(report) => report,
            Err(err) => {
                self.notify(MessageLevel::Error, err.to_string());
                return false;
            }
        };
        let new_model = match DirectoryModel::load(&base, show_hidden) {
            Ok(model) => model,
            Err(err) => {
                self.notify(MessageLevel::Error, err.to_string());
                return false;
            }
        };
        let bid = self.active_buffer_id();
        if let Some(buf) = self.buffer_mut(bid) {
            if let Err(err) = buf.reload_directory(new_model) {
                self.notify(MessageLevel::Error, err.to_string());
                return false;
            }
        }
        self.reset_active_window_view();
        self.emit(EditorEvent::BufferChanged { buffer: bid });
        self.notify(
            MessageLevel::Info,
            format!(
                "Directory applied: {} created, {} renamed, {} moved, {} deleted, {} copied",
                report.created, report.renamed, report.moved, report.deleted, report.copied
            ),
        );
        true
    }

    pub(crate) fn handle_dir_confirm_key(&mut self, key: KeyEvent) -> Vec<EditorAction> {
        let action = match key.code {
            KeyCode::Char(c) if !key.modifiers.ctrl && !key.modifiers.alt => c.to_ascii_lowercase(),
            KeyCode::Esc => return self.cancel_dir_confirm(),
            _ => return Vec::new(),
        };
        match action {
            'y' => {
                let Some(plan) = self.dir_confirm.take() else {
                    return Vec::new();
                };
                self.apply_directory_plan(plan);
                Vec::new()
            }
            'n' => self.cancel_dir_confirm(),
            _ => Vec::new(),
        }
    }

    fn cancel_dir_confirm(&mut self) -> Vec<EditorAction> {
        self.dir_confirm = None;
        self.notify(MessageLevel::Info, "Directory changes cancelled");
        Vec::new()
    }

    pub(crate) fn dir_confirm_prompt(&self) -> Option<String> {
        let plan = self.dir_confirm.as_ref()?;
        let deletes = plan
            .ops()
            .iter()
            .filter(|op| matches!(op, FsOp::Delete { .. }))
            .count();
        let total = plan.ops().len();
        Some(format!(
            "Apply {total} filesystem change(s) including {deletes} deletion(s)? (y/n) "
        ))
    }
}
