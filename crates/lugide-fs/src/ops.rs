use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use crate::error::FsError;
use crate::model::EntryKind;
use crate::parse::escape_name;

/// Safely delete `path` without ever following symbolic links.
///
/// Directories are traversed with `symlink_metadata`, so symlinks inside a
/// directory are unlinked instead of descending into their targets.
pub(crate) fn remove_path_no_follow(path: &Path) -> io::Result<()> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    let file_type = metadata.file_type();
    if file_type.is_dir() && !file_type.is_symlink() {
        for child in fs::read_dir(path)? {
            let child = child?;
            remove_path_no_follow(&child.path())?;
        }
        fs::remove_dir(path)
    } else {
        fs::remove_file(path)
    }
}

/// Copy a file, directory or symbolic link without following links.
pub(crate) fn copy_path_no_follow(source: &Path, destination: &Path) -> Result<(), FsError> {
    let metadata = fs::symlink_metadata(source)
        .map_err(|err| FsError::io("inspect copy source", source, err))?;
    let file_type = metadata.file_type();

    if file_type.is_symlink() {
        let target =
            fs::read_link(source).map_err(|err| FsError::io("read symbolic link", source, err))?;
        create_symlink(&target, destination)
            .map_err(|err| FsError::io("create symbolic link", destination, err))?;
        return Ok(());
    }

    if file_type.is_dir() {
        fs::create_dir(destination).map_err(|err| {
            if err.kind() == io::ErrorKind::AlreadyExists {
                FsError::Collision(destination.to_path_buf())
            } else {
                FsError::io("create destination directory", destination, err)
            }
        })?;
        let result = (|| -> Result<(), FsError> {
            for child in fs::read_dir(source)
                .map_err(|err| FsError::io("read source directory", source, err))?
            {
                let child =
                    child.map_err(|err| FsError::io("read source directory entry", source, err))?;
                let name = child.file_name();
                copy_path_no_follow(&source.join(&name), &destination.join(&name))?;
            }
            fs::set_permissions(destination, metadata.permissions())
                .map_err(|err| FsError::io("set directory permissions", destination, err))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = remove_path_no_follow(destination);
        }
        return result;
    }

    if file_type.is_file() {
        let mut source_file =
            fs::File::open(source).map_err(|err| FsError::io("open source file", source, err))?;
        let mut destination_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(destination)
            .map_err(|err| {
                if err.kind() == io::ErrorKind::AlreadyExists {
                    FsError::Collision(destination.to_path_buf())
                } else {
                    FsError::io("create destination file", destination, err)
                }
            })?;
        let copy_result = io::copy(&mut source_file, &mut destination_file)
            .and_then(|_| destination_file.flush())
            .map_err(|err| FsError::io("copy file contents", destination, err));
        let result = copy_result.and_then(|_| {
            fs::set_permissions(destination, metadata.permissions())
                .map_err(|err| FsError::io("set file permissions", destination, err))
        });
        if result.is_err() {
            let _ = fs::remove_file(destination);
        }
        return result;
    }

    Err(FsError::UnsupportedOperation(format!(
        "cannot copy special file {}",
        source.display()
    )))
}

#[cfg(unix)]
fn create_symlink(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(not(unix))]
fn create_symlink(_target: &Path, _link: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "copying symbolic links is not supported on this platform",
    ))
}

pub(crate) fn ensure_parent_writable(parent: &Path) -> Result<(), FsError> {
    let metadata =
        fs::metadata(parent).map_err(|err| FsError::io("inspect parent directory", parent, err))?;
    if metadata.permissions().readonly() {
        return Err(FsError::PermissionDenied(parent.to_path_buf()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o222 == 0 {
            return Err(FsError::PermissionDenied(parent.to_path_buf()));
        }
    }
    Ok(())
}

pub(crate) fn ensure_source_readable(path: &Path, metadata: &fs::Metadata) -> Result<(), FsError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.file_type().is_file() && metadata.permissions().mode() & 0o444 == 0 {
            return Err(FsError::PermissionDenied(path.to_path_buf()));
        }
    }
    #[cfg(not(unix))]
    let _ = (path, metadata);
    Ok(())
}

/// Validate that a direct API destination is safe and does not exist yet.
fn validate_direct_destination(
    destination: &Path,
    source_metadata: Option<&fs::Metadata>,
) -> Result<PathBuf, FsError> {
    let display = destination.display().to_string();
    if destination.as_os_str().is_empty() {
        return Err(FsError::InvalidPath {
            path: display,
            reason: "destination is empty".to_string(),
        });
    }
    if destination.file_name().is_none() {
        return Err(FsError::InvalidPath {
            path: display,
            reason: "destination has no file name".to_string(),
        });
    }
    let parent = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let parent_metadata = fs::symlink_metadata(parent)
        .map_err(|err| FsError::io("inspect destination parent", parent, err))?;
    if parent_metadata.file_type().is_symlink() {
        return Err(FsError::UnsafeSymlink {
            path: parent.to_path_buf(),
            reason: "destination parent is a symbolic link".to_string(),
        });
    }
    if !parent_metadata.is_dir() {
        return Err(FsError::InvalidPath {
            path: display,
            reason: "destination parent is not a directory".to_string(),
        });
    }
    ensure_parent_writable(parent)?;

    match fs::symlink_metadata(destination) {
        Ok(_) => return Err(FsError::Collision(destination.to_path_buf())),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(FsError::io("inspect destination", destination, err)),
    }

    if let Some(source_metadata) = source_metadata {
        if source_metadata.is_dir() && destination.starts_with(destination) {
            // Kept below with the real source path check.
        }
    }
    Ok(parent.to_path_buf())
}

fn validate_destination_not_inside_source(
    source: &Path,
    destination: &Path,
    source_metadata: &fs::Metadata,
) -> Result<(), FsError> {
    if source_metadata.file_type().is_dir()
        && !source_metadata.file_type().is_symlink()
        && destination.starts_with(source)
    {
        return Err(FsError::UnsafePath {
            path: destination.to_path_buf(),
            reason: "cannot place a directory inside itself".to_string(),
        });
    }
    Ok(())
}

/// Copy a file, directory or symlink from `source` to `destination`.
///
/// Symlinks are copied as symlinks (never followed), including inside copied
/// directory trees. The destination must not exist and its immediate parent
/// must be a real directory.
pub fn copy_entry(source: impl AsRef<Path>, destination: impl AsRef<Path>) -> Result<(), FsError> {
    let source = source.as_ref();
    let destination = destination.as_ref();
    if source == destination {
        return Err(FsError::Conflict {
            path: destination.to_path_buf(),
            reason: "source and destination are identical".to_string(),
        });
    }
    let metadata = fs::symlink_metadata(source).map_err(|err| {
        if err.kind() == io::ErrorKind::NotFound {
            FsError::SourceMissing(source.to_path_buf())
        } else {
            FsError::io("inspect source", source, err)
        }
    })?;
    ensure_source_readable(source, &metadata)?;
    validate_direct_destination(destination, Some(&metadata))?;
    validate_destination_not_inside_source(source, destination, &metadata)?;
    if let Ok(existing) = fs::symlink_metadata(destination) {
        if existing.file_type().is_symlink() || existing.is_file() || existing.is_dir() {
            return Err(FsError::Collision(destination.to_path_buf()));
        }
    }
    copy_path_no_follow(source, destination)
}

/// Move a file, directory or symlink. The destination must not exist.
pub fn move_entry(source: impl AsRef<Path>, destination: impl AsRef<Path>) -> Result<(), FsError> {
    let source = source.as_ref();
    let destination = destination.as_ref();
    if source == destination {
        return Err(FsError::Conflict {
            path: destination.to_path_buf(),
            reason: "source and destination are identical".to_string(),
        });
    }
    let metadata = fs::symlink_metadata(source).map_err(|err| {
        if err.kind() == io::ErrorKind::NotFound {
            FsError::SourceMissing(source.to_path_buf())
        } else {
            FsError::io("inspect source", source, err)
        }
    })?;
    validate_direct_destination(destination, Some(&metadata))?;
    validate_destination_not_inside_source(source, destination, &metadata)?;

    let source_parent = source
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    ensure_parent_writable(source_parent)?;
    match fs::symlink_metadata(destination) {
        Ok(_) => return Err(FsError::Collision(destination.to_path_buf())),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(FsError::io("inspect destination", destination, err)),
    }
    fs::rename(source, destination).map_err(|err| FsError::io("move entry", destination, err))
}

/// Create a new file or directory. Symlink creation is not supported here.
pub fn create_entry(path: impl AsRef<Path>, kind: EntryKind) -> Result<(), FsError> {
    let path = path.as_ref();
    match kind {
        EntryKind::File => create_file(path),
        EntryKind::Directory => create_dir(path),
        EntryKind::Symlink { .. } => Err(FsError::UnsupportedOperation(
            "creating symbolic links through create_entry is not supported".to_string(),
        )),
    }
}

/// Create a new empty file, failing if anything already exists at `path`.
pub fn create_file(path: impl AsRef<Path>) -> Result<(), FsError> {
    let path = path.as_ref();
    validate_direct_destination(path, None)?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|err| {
            if err.kind() == io::ErrorKind::AlreadyExists {
                FsError::Collision(path.to_path_buf())
            } else {
                FsError::io("create file", path, err)
            }
        })?;
    Ok(())
}

/// Create a new directory, failing if anything already exists at `path`.
pub fn create_dir(path: impl AsRef<Path>) -> Result<(), FsError> {
    let path = path.as_ref();
    validate_direct_destination(path, None)?;
    fs::create_dir(path).map_err(|err| {
        if err.kind() == io::ErrorKind::AlreadyExists {
            FsError::Collision(path.to_path_buf())
        } else {
            FsError::io("create directory", path, err)
        }
    })
}

/// Delete a file, symlink or directory without following symlinks.
///
/// A non-empty directory requires `recursive == true`.
pub fn delete_entry(path: impl AsRef<Path>, recursive: bool) -> Result<(), FsError> {
    let path = path.as_ref();
    let metadata = fs::symlink_metadata(path).map_err(|err| {
        if err.kind() == io::ErrorKind::NotFound {
            FsError::SourceMissing(path.to_path_buf())
        } else {
            FsError::io("inspect delete source", path, err)
        }
    })?;
    let file_type = metadata.file_type();
    let is_real_directory = file_type.is_dir() && !file_type.is_symlink();
    if is_real_directory && !recursive {
        let mut children = fs::read_dir(path)
            .map_err(|err| FsError::io("read directory before delete", path, err))?;
        if let Some(child) = children.next() {
            let child = child.map_err(|err| FsError::io("read directory entry", path, err))?;
            let _ = child;
            return Err(FsError::DirectoryNotEmpty(path.to_path_buf()));
        }
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    ensure_parent_writable(parent)?;
    remove_path_no_follow(path).map_err(|err| FsError::io("delete entry", path, err))
}

/// Validate a relative path component list for plan operations.
pub(crate) fn validate_relative_path(path: &Path) -> Result<PathBuf, FsError> {
    let display = path.display().to_string();
    if path.as_os_str().is_empty() {
        return Err(FsError::InvalidPath {
            path: display,
            reason: "path is empty".to_string(),
        });
    }
    if path.is_absolute() {
        return Err(FsError::InvalidPath {
            path: display,
            reason: "absolute paths are not allowed".to_string(),
        });
    }
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => {
                if part.to_string_lossy().contains('\0') {
                    return Err(FsError::InvalidPath {
                        path: display,
                        reason: "path contains a NUL byte".to_string(),
                    });
                }
                normalized.push(part);
            }
            Component::CurDir => {
                return Err(FsError::InvalidPath {
                    path: display,
                    reason: "'.' path components are not allowed".to_string(),
                });
            }
            Component::ParentDir => {
                return Err(FsError::InvalidPath {
                    path: display,
                    reason: "'..' path components are not allowed".to_string(),
                });
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(FsError::InvalidPath {
                    path: display,
                    reason: "absolute paths are not allowed".to_string(),
                });
            }
        }
    }
    if normalized.as_os_str().is_empty() {
        return Err(FsError::InvalidPath {
            path: display,
            reason: "path has no file name".to_string(),
        });
    }
    Ok(normalized)
}

/// Validate a parsed edited name (which may contain relative subpath `/`
/// separators) before converting it into a relative `PathBuf`.
pub(crate) fn validate_edited_name(name: &str) -> Result<PathBuf, FsError> {
    if name.is_empty() {
        return Err(FsError::InvalidName {
            name: name.to_string(),
            reason: "name is empty".to_string(),
        });
    }
    if name.contains('\0') {
        return Err(FsError::InvalidName {
            name: name.to_string(),
            reason: "name contains a NUL byte".to_string(),
        });
    }
    if name.starts_with('/') {
        return Err(FsError::InvalidName {
            name: name.to_string(),
            reason: "absolute paths are not allowed".to_string(),
        });
    }
    if name != name.trim() {
        return Err(FsError::InvalidName {
            name: name.to_string(),
            reason: "leading or trailing whitespace is not allowed".to_string(),
        });
    }
    if name.ends_with('/') {
        return Err(FsError::InvalidName {
            name: name.to_string(),
            reason: "unexpected trailing path separator".to_string(),
        });
    }
    let mut path = PathBuf::new();
    for part in name.split('/') {
        if part.is_empty() {
            return Err(FsError::InvalidName {
                name: name.to_string(),
                reason: "empty path component".to_string(),
            });
        }
        if part == "." || part == ".." {
            return Err(FsError::InvalidName {
                name: name.to_string(),
                reason: "'.' and '..' path components are not allowed".to_string(),
            });
        }
        path.push(part);
    }
    Ok(path)
}

/// Render a filename with the same escaping rules as the directory buffer.
#[allow(dead_code)]
pub fn render_name(name: &str) -> String {
    escape_name(name)
}
