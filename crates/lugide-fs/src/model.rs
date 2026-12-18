use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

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
    /// Platform permission bits as a compact display string (`rwxr-xr-x`).
    pub permissions: String,
    /// Last modification time when the platform provides it.
    pub modified: Option<SystemTime>,
}

impl DirEntry {
    /// Compact type glyph used by the directory-buffer columns.
    pub fn icon(&self) -> &'static str {
        match self.kind {
            EntryKind::Directory => "▸",
            EntryKind::Symlink { .. } => "↪",
            EntryKind::File => "·",
        }
    }

    /// Human-readable size (`-` for directories and symlinks).
    pub fn size_display(&self) -> String {
        if !matches!(self.kind, EntryKind::File) {
            return "-".to_string();
        }
        let size = self.size;
        if size < 1024 {
            format!("{size} B")
        } else if size < 1024 * 1024 {
            format!("{:.1} KiB", size as f64 / 1024.0)
        } else if size < 1024 * 1024 * 1024 {
            format!("{:.1} MiB", size as f64 / (1024.0 * 1024.0))
        } else {
            format!("{:.1} GiB", size as f64 / (1024.0 * 1024.0 * 1024.0))
        }
    }

    pub fn permissions_display(&self) -> &str {
        &self.permissions
    }

    pub fn modified_display(&self) -> String {
        format_system_time(self.modified)
    }
}

fn format_permissions(metadata: &fs::Metadata) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = metadata.permissions().mode();
        let mut out = String::with_capacity(9);
        for bit in [
            0o400, 0o200, 0o100, 0o040, 0o020, 0o010, 0o004, 0o002, 0o001,
        ] {
            let set = mode & bit != 0;
            out.push(match bit {
                0o400 | 0o040 | 0o004 => {
                    if set {
                        'r'
                    } else {
                        '-'
                    }
                }
                0o200 | 0o020 | 0o002 => {
                    if set {
                        'w'
                    } else {
                        '-'
                    }
                }
                _ => {
                    if set {
                        'x'
                    } else {
                        '-'
                    }
                }
            });
        }
        out
    }
    #[cfg(not(unix))]
    {
        if metadata.permissions().readonly() {
            "r--r--r--".to_string()
        } else {
            "rw-rw-rw-".to_string()
        }
    }
}

fn format_system_time(time: Option<SystemTime>) -> String {
    let Some(time) = time else {
        return "-".to_string();
    };
    let Ok(duration) = time.duration_since(UNIX_EPOCH) else {
        return "-".to_string();
    };
    let secs = duration.as_secs();
    #[cfg(unix)]
    {
        let time_t = secs.min(libc::time_t::MAX as u64) as libc::time_t;
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        let ok = unsafe { libc::localtime_r(&time_t, &mut tm) };
        if !ok.is_null() {
            return format!(
                "{:04}-{:02}-{:02} {:02}:{:02}",
                tm.tm_year + 1900,
                tm.tm_mon + 1,
                tm.tm_mday,
                tm.tm_hour,
                tm.tm_min
            );
        }
    }
    format_unix_utc(secs)
}

fn format_unix_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
}

/// Convert days since 1970-01-01 to a civil (year, month, day) UTC date.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if month <= 2 { y + 1 } else { y };
    (year, month, day)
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
            let permissions = format_permissions(&metadata);
            let modified = metadata.modified().ok();
            entries.push(DirEntry {
                name,
                path,
                kind,
                size,
                readonly,
                hidden,
                permissions,
                modified,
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

    /// Find the entry whose rendered buffer line equals `line`.
    pub fn entry_for_line(&self, line: &str) -> Option<&DirEntry> {
        self.entries
            .iter()
            .find(|entry| render_entry_line(entry) == line)
    }
}
