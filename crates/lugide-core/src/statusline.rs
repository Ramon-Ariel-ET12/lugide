//! Statusline data model computed from real editor/buffer state.
//!
//! Rendering and configuration live in `lugide-tui` and `lugide-config`; this
//! module only reports information Lugide actually knows about.

use crate::directory::entry_metadata_summary;
use crate::{Buffer, Cursor, Editor, Mode, VisualKind, WindowId};
use lugide_config::StatuslineConfig;
use lugide_search::{SearchOptions, SearchPattern};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatuslineBufferKind {
    File,
    Unnamed,
    Directory,
    Terminal,
}

impl StatuslineBufferKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Unnamed => "unnamed",
            Self::Directory => "directory",
            Self::Terminal => "terminal",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatuslineModel {
    pub mode: Mode,
    pub mode_slug: &'static str,
    pub mode_label: String,
    pub buffer_kind: StatuslineBufferKind,
    pub filename: String,
    pub path: String,
    pub filetype: String,
    pub modified: bool,
    pub readonly: bool,
    pub line: usize,
    pub col: usize,
    pub line_count: usize,
    pub progress: usize,
    pub search_pattern: Option<String>,
    pub search_count: usize,
    pub selection: Option<String>,
    pub encoding: String,
    pub line_ending: String,
    pub context: Option<String>,
}

impl StatuslineModel {
    pub fn search_active(&self) -> bool {
        self.search_pattern.is_some()
    }

    pub fn selection_active(&self) -> bool {
        self.selection.is_some()
    }
}

impl Editor {
    pub fn set_statusline_config(&mut self, config: StatuslineConfig) {
        self.statusline_config = config;
    }

    pub fn statusline_config(&self) -> &StatuslineConfig {
        &self.statusline_config
    }

    pub fn statusline_model(&self, window_id: WindowId) -> Option<StatuslineModel> {
        let window = self.window(window_id)?;
        let buffer = self.buffer(window.buffer_id())?;
        Some(self.build_statusline_model(buffer, window.cursor()))
    }

    /// Model for the active buffer using the active window cursor. Useful for
    /// overlays such as the floating terminal panel.
    pub fn active_statusline_model(&self) -> Option<StatuslineModel> {
        let window = self.window(self.active_window)?;
        let buffer = self.buffer(window.buffer_id())?;
        Some(self.build_statusline_model(buffer, window.cursor()))
    }

    pub(crate) fn build_statusline_model(
        &self,
        buffer: &Buffer,
        cursor: Cursor,
    ) -> StatuslineModel {
        use StatuslineBufferKind::{Directory, File, Terminal, Unnamed};
        let (buffer_kind, filename, path, filetype, context) = if buffer.terminal_id().is_some() {
            let id = buffer.terminal_id().unwrap_or(0);
            (
                Terminal,
                format!("Terminal {id}"),
                String::new(),
                "terminal".to_string(),
                Some("[Terminal]".to_string()),
            )
        } else if let Some(model) = buffer.directory_model() {
            let dir_path = model.path.clone();
            let name = dir_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| dir_path.display().to_string());
            let parent = dir_path
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let meta = model
                .entries
                .get(cursor.line)
                .map(entry_metadata_summary)
                .unwrap_or_else(|| "no entry selected".to_string());
            (
                Directory,
                name,
                parent,
                "directory".to_string(),
                Some(format!("[dir] {meta}")),
            )
        } else if let Some(file_path) = buffer.path() {
            let name = file_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| file_path.display().to_string());
            let path = display_parent_path(file_path, &self.cwd);
            (File, name, path, buffer.language().name().to_string(), None)
        } else {
            (
                Unnamed,
                "[No Name]".to_string(),
                String::new(),
                buffer.language().name().to_string(),
                None,
            )
        };
        let line_count = buffer.line_count().max(1);
        let line_idx = cursor.line.min(line_count.saturating_sub(1));
        let line = line_idx.saturating_add(1);
        let col = cursor.col.saturating_add(1);
        let progress = if line_count <= 1 {
            100
        } else {
            (line_idx.saturating_mul(100) / (line_count - 1)).min(100)
        };
        let search_pattern = if buffer.terminal_id().is_some() {
            None
        } else {
            self.search
                .pattern
                .clone()
                .filter(|pattern| !pattern.is_empty() && !self.search.suppressed)
        };
        let search_count = search_pattern
            .as_deref()
            .map(|pattern| search_match_count(buffer, pattern, &self.global_options))
            .unwrap_or(0);
        let selection = match self.mode {
            Mode::Visual(kind) => {
                let label = match kind {
                    VisualKind::Char => "VISUAL",
                    VisualKind::Line => "V-LINE",
                    VisualKind::Block => "V-BLOCK",
                };
                let lines = self
                    .visual_selection()
                    .map(|sel| sel.anchor.line.abs_diff(sel.cursor.line) + 1)
                    .unwrap_or(1);
                Some(format!("{label} {lines}L"))
            }
            _ if self.multicursor.active() => {
                let count = self.multicursor.entries.len();
                Some(format!(
                    "{count} cursor{}",
                    if count == 1 { "" } else { "s" }
                ))
            }
            _ => None,
        };
        StatuslineModel {
            mode: self.mode,
            mode_slug: crate::mode_slug(self.mode),
            mode_label: self.mode.display_name().to_string(),
            buffer_kind,
            filename,
            path,
            filetype,
            modified: buffer.is_modified(),
            readonly: buffer.is_readonly(),
            line,
            col,
            line_count,
            progress,
            search_pattern,
            search_count,
            selection,
            encoding: "UTF-8".to_string(),
            line_ending: buffer.file_format().as_str().to_string(),
            context,
        }
    }
}

fn display_parent_path(path: &std::path::Path, cwd: &std::path::Path) -> String {
    let Some(parent) = path.parent() else {
        return String::new();
    };
    if parent.as_os_str().is_empty() {
        return String::new();
    }
    if let Ok(relative) = parent.strip_prefix(cwd) {
        if relative.as_os_str().is_empty() {
            return ".".to_string();
        }
        return relative.display().to_string();
    }
    parent.display().to_string()
}

fn search_match_count(buffer: &Buffer, raw: &str, options: &lugide_config::Options) -> usize {
    let search_options = SearchOptions {
        ignorecase: options.ignorecase,
        smartcase: options.smartcase,
        wrapscan: options.wrapscan,
    };
    let Ok(pattern) = SearchPattern::compile(raw, &search_options) else {
        return 0;
    };
    let mut count = 0usize;
    for line in 0..buffer.line_count() {
        if let Some(text) = buffer.line(line) {
            count = count.saturating_add(pattern.find_all_in_line(&text).len());
        }
    }
    count
}
