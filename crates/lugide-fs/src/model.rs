use std::fs;
use std::path::{Path, PathBuf};

use crate::error::FsError;
use crate::parse::render_entry_line;
use crate::plan::{FsApplyReport, FsPlan};

/// Kind of a directory entry, determined without following symbolic links.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Directory,
    Symlink {
        target: Option<PathBuf>,
        broken: bool,
    },
}

impl EntryKind {
    pub fn is_file(&self) -> bool {
        matches!(self, EntryKind::File)
    }

    pub fn is_dir(&self) -> bool {
        matches!(self, EntryKind::Directory)
    }

    pub fn is_symlink(&self) -> bool {
        matches!(self, EntryKind::Symlink { .. })
    }
}

/// Metadata snapshot of one direct child of the directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub path: PathBuf,
    pub kind: EntryKind,
    pub size: u64,
    pub readonly: bool,
    pub hidden: bool,
}

/// Editable snapshot of a single directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryModel {
    pub path: PathBuf,
    pub entries: Vec<DirEntry>,
    pub show_hidden: bool,
}

impl DirectoryModel {
    /// Read the direct children of `path`.
    ///
    /// Entries are sorted with directories first, then case-insensitively by
    /// name with the original name as a tie-breaker. Unreadable entries,
    /// non-UTF-8 names and entries whose metadata cannot be read are skipped so
    /// one bad entry does not make the directory unusable.
    pub fn load(path: &Path, show_hidden: bool) -> Result<Self, FsError> {
        let metadata = fs::metadata(path).map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                FsError::NotFound(path.to_path_buf())
            } else {
                FsError::io("inspect directory", path, err)
            }
        })?;
        if !metadata.is_dir() {
            return Err(FsError::InvalidPath {
                path: path.display().to_string(),
                reason: "not a directory".to_string(),
            });
        }

        let mut model = Self {
            path: path.to_path_buf(),
            entries: Vec::new(),
            show_hidden,
        };
        model.reload()?;
        Ok(model)
    }

    /// Re-read the directory using the current `show_hidden` setting.
    pub fn reload(&mut self) -> Result<(), FsError> {
        let read_dir = fs::read_dir(&self.path)
            .map_err(|err| FsError::io("read directory", &self.path, err))?;
        let mut entries = Vec::new();

        for item in read_dir {
            let Ok(item) = item else { continue };
            let name = match item.file_name().into_string() {
                Ok(name) => name,
                Err(_) => continue,
            };
            if name.is_empty() {
                continue;
            }
            let hidden = name.starts_with('.');
            if hidden && !self.show_hidden {
                continue;
            }

            let path = item.path();
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(_) => continue,
            };
            let file_type = metadata.file_type();
            let kind = if file_type.is_symlink() {
                let target = fs::read_link(&path).ok();
                let broken = fs::metadata(&path).is_err();
                EntryKind::Symlink { target, broken }
            } else if file_type.is_dir() {
                EntryKind::Directory
            } else {
                EntryKind::File
            };
            let size = if matches!(kind, EntryKind::File) {
                metadata.len()
            } else {
                0
            };
            let readonly = metadata.permissions().readonly();
            entries.push(DirEntry {
                name,
                path,
                kind,
                size,
                readonly,
                hidden,
            });
        }

        entries.sort_by(|a, b| {
            let rank = |kind: &EntryKind| match kind {
                EntryKind::Directory => 0u8,
                EntryKind::File => 1u8,
                EntryKind::Symlink { .. } => 2u8,
            };
            let a_rank = rank(&a.kind);
            let b_rank = rank(&b.kind);
            a_rank
                .cmp(&b_rank)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.name.cmp(&b.name))
        });
        self.entries = entries;
        Ok(())
    }

    /// Flip hidden-entry visibility and reload the snapshot.
    pub fn toggle_hidden(&mut self) -> Result<(), FsError> {
        self.show_hidden = !self.show_hidden;
        self.reload()
    }

    /// Set hidden-entry visibility, reloading only when it changes.
    pub fn set_show_hidden(&mut self, show_hidden: bool) -> Result<(), FsError> {
        if self.show_hidden != show_hidden {
            self.show_hidden = show_hidden;
            self.reload()?;
        }
        Ok(())
    }

    /// Render the directory buffer: one escaped line per entry, with a
    /// trailing newline when non-empty.
    pub fn render_text(&self) -> String {
        let mut rendered = String::new();
        for entry in &self.entries {
            rendered.push_str(&render_entry_line(entry));
            rendered.push('\n');
        }
        rendered
    }

    /// Parse `edited` against this snapshot and validate the resulting plan.
    /// Nothing is modified on disk.
    pub fn plan_edited(
        &self,
        edited: &str,
        allow_recursive_delete: bool,
    ) -> Result<FsPlan, FsError> {
        FsPlan::from_edited(self, edited, allow_recursive_delete)
    }

    /// Parse, validate, apply and report an edited directory buffer.
    pub fn apply_edited(
        &self,
        edited: &str,
        allow_recursive_delete: bool,
    ) -> Result<FsApplyReport, FsError> {
        let plan = FsPlan::from_edited(self, edited, allow_recursive_delete)?;
        plan.apply_report()
    }

    /// Find a direct child by exact name.
    pub fn entry(&self, name: &str) -> Option<&DirEntry> {
        self.entries.iter().find(|entry| entry.name == name)
    }
}
