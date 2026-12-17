use std::io;
use std::path::PathBuf;
use thiserror::Error;

/// Errors returned by the directory model, validation and filesystem apply
/// layer.
#[derive(Debug, Error)]
pub enum FsError {
    #[error("I/O error while trying to {operation} at {}: {source}", .path.display())]
    Io {
        path: PathBuf,
        operation: &'static str,
        #[source]
        source: io::Error,
    },

    #[error("path not found: {}", .0.display())]
    NotFound(PathBuf),

    #[error("source does not exist: {}", .0.display())]
    SourceMissing(PathBuf),

    #[error("invalid name {name:?}: {reason}")]
    InvalidName { name: String, reason: String },

    #[error("invalid path {path}: {reason}")]
    InvalidPath { path: String, reason: String },

    #[error("duplicate destination: {}", .0.display())]
    DuplicateDestination(PathBuf),

    #[error("destination already exists: {}", .0.display())]
    Collision(PathBuf),

    #[error("unsafe path {}: {reason}", .path.display())]
    UnsafePath { path: PathBuf, reason: String },

    #[error("unsafe symbolic link at {}: {reason}", .path.display())]
    UnsafeSymlink { path: PathBuf, reason: String },

    #[error("directory is not empty: {}", .0.display())]
    DirectoryNotEmpty(PathBuf),

    #[error("permission denied: {}", .0.display())]
    PermissionDenied(PathBuf),

    #[error("conflicting operations on path {}: {reason}", .path.display())]
    Conflict { path: PathBuf, reason: String },

    #[error("unsupported operation: {0}")]
    UnsupportedOperation(String),

    #[error(
        "transaction failed: {cause}; rollback also failed: {rollback:?}; backups preserved at {}",
        .staging_dir.display()
    )]
    RollbackFailed {
        cause: Box<FsError>,
        rollback: Vec<String>,
        staging_dir: PathBuf,
    },
}

impl FsError {
    pub(crate) fn io(operation: &'static str, path: impl Into<PathBuf>, source: io::Error) -> Self {
        let path = path.into();
        if source.kind() == io::ErrorKind::PermissionDenied {
            FsError::PermissionDenied(path)
        } else {
            FsError::Io {
                path,
                operation,
                source,
            }
        }
    }
}
