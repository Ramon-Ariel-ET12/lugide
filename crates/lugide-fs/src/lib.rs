//! Editable directory buffers and safe filesystem operations.
//!
//! The crate is modelled after an Oil-style directory buffer: a directory is
//! rendered as one line per entry, the user edits the text, and the difference
//! against the baseline listing is converted into validated filesystem
//! operations.
//!
//! Rendering and parsing rules:
//! * A line is `name`, with a trailing `/` for directories and a trailing `@`
//!   for symbolic links. The markers are never part of the filename.
//! * Backslash escapes `\\`, `\n`, `\r`, `\t` and a literal trailing `\@` are
//!   decoded. A trailing `@` is a symlink marker only when it is not preceded by
//!   an odd number of backslashes.
//! * Spaces and Unicode are preserved verbatim. Leading or trailing whitespace
//!   in a newly written name is rejected as invalid.
//! * Blank lines are ignored. Non-UTF-8 directory entries are skipped because
//!   they cannot round-trip through the UTF-8 text buffer.
//!
//! Operations are parsed without touching the disk. Validation happens before
//! any filesystem mutation, and `FsPlan::apply` uses a staging directory inside
//! the base directory to roll back ordinary mid-plan failures.

mod apply;
mod error;
mod model;
mod ops;
mod parse;
mod plan;

pub use error::FsError;
pub use model::{DirEntry, DirectoryModel, EntryKind};
pub use ops::{copy_entry, create_dir, create_entry, create_file, delete_entry, move_entry};
pub use plan::{FsApplyReport, FsOp, FsPlan};

/// Alias matching the directory-buffer terminology.
pub type DirectoryPlan = FsPlan;
