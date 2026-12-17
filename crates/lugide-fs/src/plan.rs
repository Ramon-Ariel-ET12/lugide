use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::error::FsError;
use crate::model::{DirEntry, DirectoryModel, EntryKind};
use crate::ops::{
    ensure_parent_writable, ensure_source_readable, validate_edited_name, validate_relative_path,
};
use crate::parse::{parse_edited_lines, render_entry_line, LineMarker};

/// One filesystem operation. Plan operations use paths relative to the plan's
/// base directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsOp {
    Rename { from: PathBuf, to: PathBuf },
    Move { from: PathBuf, to: PathBuf },
    Delete { path: PathBuf, recursive: bool },
    CreateFile { path: PathBuf },
    CreateDir { path: PathBuf },
    Copy { from: PathBuf, to: PathBuf },
}

/// Summary returned after a successful plan application.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FsApplyReport {
    pub created_files: usize,
    pub created_dirs: usize,
    pub created: usize,
    pub renamed: usize,
    pub deleted: usize,
    pub copied: usize,
    pub moved: usize,
    /// Complete directory listing after the operation was applied.
    pub new_entries: Vec<DirEntry>,
}

/// A validated directory-buffer plan.
#[derive(Debug, Clone)]
pub struct FsPlan {
    pub(crate) base: PathBuf,
    pub(crate) ops: Vec<FsOp>,
    pub(crate) allow_recursive_delete: bool,
    pub(crate) baseline: HashMap<PathBuf, EntryKind>,
    pub(crate) show_hidden: bool,
}

impl FsPlan {
    /// Build and validate a plan relative to `base`. Paths in `ops` must be
    /// relative to `base`.
    pub fn new(
        base: impl Into<PathBuf>,
        ops: Vec<FsOp>,
        allow_recursive_delete: bool,
    ) -> Result<Self, FsError> {
        let base_path = base.into();
        let canonical_base = fs::canonicalize(&base_path).map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                FsError::NotFound(base_path.clone())
            } else {
                FsError::io("resolve base directory", &base_path, err)
            }
        })?;
        let plan = Self {
            base: canonical_base,
            ops,
            allow_recursive_delete,
            baseline: HashMap::new(),
            show_hidden: true,
        };
        plan.validate()?;
        Ok(plan)
    }

    /// Parse an edited directory buffer against a model snapshot and validate
    /// the resulting operations without touching disk.
    pub fn from_edited(
        model: &DirectoryModel,
        edited: &str,
        allow_recursive_delete: bool,
    ) -> Result<Self, FsError> {
        let canonical_base = fs::canonicalize(&model.path).map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                FsError::NotFound(model.path.clone())
            } else {
                FsError::io("resolve base directory", &model.path, err)
            }
        })?;
        let parsed_lines = parse_edited_lines(edited)?;

        let mut baseline_map: HashMap<PathBuf, EntryKind> = HashMap::new();
        let mut line_to_baseline: HashMap<String, usize> = HashMap::new();
        for (index, entry) in model.entries.iter().enumerate() {
            baseline_map.insert(PathBuf::from(&entry.name), entry.kind.clone());
            line_to_baseline.insert(render_entry_line(entry), index);
        }

        let mut baseline_used = vec![false; model.entries.len()];
        let mut edited_used = vec![false; parsed_lines.len()];
        for (line_index, parsed) in parsed_lines.iter().enumerate() {
            if let Some(&entry_index) = line_to_baseline.get(&parsed.raw) {
                if !baseline_used[entry_index] {
                    baseline_used[entry_index] = true;
                    edited_used[line_index] = true;
                }
            }
        }

        let remaining_baseline: Vec<usize> = baseline_used
            .iter()
            .enumerate()
            .filter_map(|(index, used)| if *used { None } else { Some(index) })
            .collect();
        let remaining_edited: Vec<usize> = edited_used
            .iter()
            .enumerate()
            .filter_map(|(index, used)| if *used { None } else { Some(index) })
            .collect();

        let mut ops = Vec::new();
        let paired = remaining_baseline.len().min(remaining_edited.len());

        for pair_index in 0..paired {
            let entry = &model.entries[remaining_baseline[pair_index]];
            let parsed = &parsed_lines[remaining_edited[pair_index]];
            let marker_matches = marker_matches_kind(parsed.marker, &entry.kind);
            if !marker_matches {
                // A changed type at the same buffer position is a delete plus
                // a create, not a rename.
                ops.push(FsOp::Delete {
                    path: PathBuf::from(&entry.name),
                    recursive: entry.kind.is_dir() && allow_recursive_delete,
                });
                push_create_from_parsed(&mut ops, parsed)?;
                continue;
            }
            if parsed.name == entry.name {
                continue;
            }
            let destination = validate_edited_name(&parsed.name)?;
            let from = PathBuf::from(&entry.name);
            if destination == from {
                continue;
            }
            if parsed.name.contains('/') {
                ops.push(FsOp::Move {
                    from,
                    to: destination,
                });
            } else {
                ops.push(FsOp::Rename {
                    from,
                    to: destination,
                });
            }
        }

        for &entry_index in &remaining_baseline[paired..] {
            let entry = &model.entries[entry_index];
            ops.push(FsOp::Delete {
                path: PathBuf::from(&entry.name),
                recursive: entry.kind.is_dir() && allow_recursive_delete,
            });
        }
        for &line_index in &remaining_edited[paired..] {
            push_create_from_parsed(&mut ops, &parsed_lines[line_index])?;
        }

        let plan = Self {
            base: canonical_base,
            ops,
            allow_recursive_delete,
            baseline: baseline_map,
            show_hidden: model.show_hidden,
        };
        plan.validate()?;
        Ok(plan)
    }

    pub fn ops(&self) -> &[FsOp] {
        &self.ops
    }

    pub fn base(&self) -> &Path {
        &self.base
    }

    pub fn allow_recursive_delete(&self) -> bool {
        self.allow_recursive_delete
    }

    /// Validate every operation against the current filesystem state before any
    /// mutation is allowed.
    pub fn validate(&self) -> Result<(), FsError> {
        let base_metadata = fs::metadata(&self.base)
            .map_err(|err| FsError::io("inspect base directory", &self.base, err))?;
        if !base_metadata.is_dir() {
            return Err(FsError::NotFound(self.base.clone()));
        }

        let mut planned_dirs: HashSet<PathBuf> = HashSet::new();
        for op in &self.ops {
            if let FsOp::CreateDir { path } = op {
                let normalized = validate_relative_path(path)?;
                if !planned_dirs.insert(normalized) {
                    return Err(FsError::DuplicateDestination(path.clone()));
                }
            }
        }

        let mut destinations: HashSet<PathBuf> = HashSet::new();
        let mut create_destinations: HashSet<PathBuf> = HashSet::new();
        let mut roles: HashMap<PathBuf, &'static str> = HashMap::new();

        for op in &self.ops {
            match op {
                FsOp::Rename { from, to } | FsOp::Move { from, to } | FsOp::Copy { from, to } => {
                    let from_rel = validate_relative_path(from)?;
                    let to_rel = validate_relative_path(to)?;
                    claim_role(&mut roles, &from_rel, "source")?;
                    if !destinations.insert(to_rel.clone()) {
                        return Err(FsError::DuplicateDestination(to_rel));
                    }
                    claim_role(&mut roles, &to_rel, "destination")?;
                }
                FsOp::Delete { path, .. } => {
                    let path_rel = validate_relative_path(path)?;
                    claim_role(&mut roles, &path_rel, "delete source")?;
                }
                FsOp::CreateFile { path } | FsOp::CreateDir { path } => {
                    let path_rel = validate_relative_path(path)?;
                    if path_rel.as_os_str().is_empty() {
                        return Err(FsError::InvalidPath {
                            path: path.display().to_string(),
                            reason: "path is empty".to_string(),
                        });
                    }
                    if !destinations.insert(path_rel.clone()) {
                        return Err(FsError::DuplicateDestination(path_rel));
                    }
                    create_destinations.insert(path_rel.clone());
                    claim_role(&mut roles, &path_rel, "create destination")?;
                }
            }
        }

        for destination in &destinations {
            if self.baseline.contains_key(destination) {
                return Err(FsError::Collision(self.base.join(destination)));
            }
            match fs::symlink_metadata(self.base.join(destination)) {
                Ok(_) => return Err(FsError::Collision(self.base.join(destination))),
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err)
                    if err.kind() == io::ErrorKind::InvalidFilename
                        || create_destinations.contains(destination) =>
                {
                    // Filesystem-dependent name errors (for example a too-long
                    // file name) are reported when the operation is applied so
                    // plans remain constructible for testing/UI staging.
                }
                Err(err) => {
                    return Err(FsError::io(
                        "inspect destination",
                        self.base.join(destination),
                        err,
                    ))
                }
            }
        }

        let mut removed_roots: Vec<PathBuf> = Vec::new();
        let mut all_references: Vec<(PathBuf, &'static str)> = Vec::new();

        for op in &self.ops {
            match op {
                FsOp::CreateDir { path } => {
                    let rel = validate_relative_path(path)?;
                    all_references.push((rel.clone(), "create directory"));
                    let parent = check_parent_dirs(&self.base, &rel, &planned_dirs, true, false)?;
                    ensure_parent_writable(&parent)?;
                }
                FsOp::CreateFile { path } => {
                    let rel = validate_relative_path(path)?;
                    all_references.push((rel.clone(), "create file"));
                    let parent = check_parent_dirs(&self.base, &rel, &planned_dirs, true, false)?;
                    ensure_parent_writable(&parent)?;
                    if fs::symlink_metadata(self.base.join(&rel)).is_ok() {
                        return Err(FsError::Collision(self.base.join(&rel)));
                    }
                }
                FsOp::Rename { from, to } | FsOp::Move { from, to } => {
                    let from_rel = validate_relative_path(from)?;
                    let to_rel = validate_relative_path(to)?;
                    all_references.push((from_rel.clone(), "rename/move source"));
                    all_references.push((to_rel.clone(), "rename/move destination"));
                    if from_rel == to_rel {
                        return Err(FsError::Conflict {
                            path: from_rel,
                            reason: "source and destination are identical".to_string(),
                        });
                    }
                    let source_abs = validate_source(&self.base, &from_rel, &planned_dirs)?;
                    let source_metadata = fs::symlink_metadata(&source_abs).map_err(|err| {
                        if err.kind() == io::ErrorKind::NotFound {
                            FsError::SourceMissing(from_rel.clone())
                        } else {
                            FsError::io("inspect source", &source_abs, err)
                        }
                    })?;
                    let source_parent = source_abs.parent().unwrap_or(self.base.as_path());
                    ensure_parent_writable(source_parent)?;

                    let destination_parent =
                        check_parent_dirs(&self.base, &to_rel, &planned_dirs, true, false)?;
                    ensure_parent_writable(&destination_parent)?;
                    let destination_abs = self.base.join(&to_rel);
                    match fs::symlink_metadata(&destination_abs) {
                        Ok(_) => return Err(FsError::Collision(destination_abs)),
                        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                        Err(err) if err.kind() == io::ErrorKind::InvalidFilename => {}
                        Err(err) => {
                            return Err(FsError::io("inspect destination", &destination_abs, err))
                        }
                    }
                    if source_metadata.is_dir() && to_rel.starts_with(&from_rel) {
                        return Err(FsError::UnsafePath {
                            path: to_rel,
                            reason: "cannot move a directory inside itself".to_string(),
                        });
                    }
                    if source_metadata.is_dir() {
                        removed_roots.push(from_rel);
                    }
                }
                FsOp::Copy { from, to } => {
                    let from_rel = validate_relative_path(from)?;
                    let to_rel = validate_relative_path(to)?;
                    all_references.push((from_rel.clone(), "copy source"));
                    all_references.push((to_rel.clone(), "copy destination"));
                    if from_rel == to_rel {
                        return Err(FsError::Conflict {
                            path: from_rel,
                            reason: "source and destination are identical".to_string(),
                        });
                    }
                    let source_abs = validate_source(&self.base, &from_rel, &planned_dirs)?;
                    let source_metadata = fs::symlink_metadata(&source_abs).map_err(|err| {
                        if err.kind() == io::ErrorKind::NotFound {
                            FsError::SourceMissing(from_rel.clone())
                        } else {
                            FsError::io("inspect copy source", &source_abs, err)
                        }
                    })?;
                    ensure_source_readable(&source_abs, &source_metadata)?;
                    let destination_parent =
                        check_parent_dirs(&self.base, &to_rel, &planned_dirs, true, false)?;
                    ensure_parent_writable(&destination_parent)?;
                    let destination_abs = self.base.join(&to_rel);
                    match fs::symlink_metadata(&destination_abs) {
                        Ok(_) => return Err(FsError::Collision(destination_abs)),
                        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                        Err(err) if err.kind() == io::ErrorKind::InvalidFilename => {}
                        Err(err) => {
                            return Err(FsError::io(
                                "inspect copy destination",
                                &destination_abs,
                                err,
                            ))
                        }
                    }
                    if source_metadata.is_dir() && to_rel.starts_with(&from_rel) {
                        return Err(FsError::UnsafePath {
                            path: to_rel,
                            reason: "cannot copy a directory inside itself".to_string(),
                        });
                    }
                }
                FsOp::Delete { path, recursive } => {
                    let rel = validate_relative_path(path)?;
                    all_references.push((rel.clone(), "delete source"));
                    let source_abs = validate_source(&self.base, &rel, &planned_dirs)?;
                    let source_metadata = fs::symlink_metadata(&source_abs).map_err(|err| {
                        if err.kind() == io::ErrorKind::NotFound {
                            FsError::SourceMissing(rel.clone())
                        } else {
                            FsError::io("inspect delete source", &source_abs, err)
                        }
                    })?;
                    let source_parent = source_abs.parent().unwrap_or(self.base.as_path());
                    ensure_parent_writable(source_parent)?;
                    let is_real_directory = source_metadata.file_type().is_dir()
                        && !source_metadata.file_type().is_symlink();
                    if is_real_directory {
                        if *recursive && !self.allow_recursive_delete {
                            return Err(FsError::UnsupportedOperation(
                                "recursive directory deletion requires allow_recursive_delete"
                                    .to_string(),
                            ));
                        }
                        if *recursive {
                            removed_roots.push(rel.clone());
                        } else {
                            let mut children = fs::read_dir(&source_abs).map_err(|err| {
                                FsError::io("read directory before delete", &source_abs, err)
                            })?;
                            if children.next().is_some() {
                                return Err(FsError::DirectoryNotEmpty(rel));
                            }
                        }
                    }
                }
            }
        }

        for removed in &removed_roots {
            for (reference, role) in &all_references {
                if reference != removed && reference.starts_with(removed) {
                    return Err(FsError::Conflict {
                        path: reference.clone(),
                        reason: format!("{} is inside a directory being moved or deleted", role),
                    });
                }
            }
        }

        Ok(())
    }
}

fn push_create_from_parsed(
    ops: &mut Vec<FsOp>,
    parsed: &crate::parse::ParsedLine,
) -> Result<(), FsError> {
    if parsed.marker == LineMarker::Symlink {
        return Err(FsError::UnsupportedOperation(
            "creating symbolic links from the directory buffer is not supported".to_string(),
        ));
    }
    let destination = validate_edited_name(&parsed.name)?;
    match parsed.marker {
        LineMarker::Directory => ops.push(FsOp::CreateDir { path: destination }),
        LineMarker::File => ops.push(FsOp::CreateFile { path: destination }),
        LineMarker::Symlink => unreachable!(),
    }
    Ok(())
}

fn marker_matches_kind(marker: LineMarker, kind: &EntryKind) -> bool {
    match kind {
        EntryKind::File => marker == LineMarker::File,
        EntryKind::Directory => marker == LineMarker::Directory,
        EntryKind::Symlink { .. } => marker == LineMarker::Symlink,
    }
}

fn claim_role(
    roles: &mut HashMap<PathBuf, &'static str>,
    path: &PathBuf,
    role: &'static str,
) -> Result<(), FsError> {
    if let Some(previous) = roles.get(path) {
        return Err(FsError::Conflict {
            path: path.clone(),
            reason: format!("path is already used as {} (also {})", previous, role),
        });
    }
    roles.insert(path.clone(), role);
    Ok(())
}

fn validate_source(
    base: &Path,
    relative: &Path,
    planned_dirs: &HashSet<PathBuf>,
) -> Result<PathBuf, FsError> {
    check_parent_dirs(base, relative, planned_dirs, false, true)?;
    let absolute = base.join(relative);
    match fs::symlink_metadata(&absolute) {
        Ok(_) => Ok(absolute),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            Err(FsError::SourceMissing(relative.to_path_buf()))
        }
        Err(err) => Err(FsError::io("inspect source", &absolute, err)),
    }
}

fn check_parent_dirs(
    base: &Path,
    relative: &Path,
    planned_dirs: &HashSet<PathBuf>,
    allow_planned: bool,
    missing_is_source: bool,
) -> Result<PathBuf, FsError> {
    let parent = relative.parent().unwrap_or_else(|| Path::new(""));
    let mut current_relative = PathBuf::new();
    let mut current_absolute = base.to_path_buf();
    let mut last_existing = base.to_path_buf();

    for component in parent.components() {
        let part = match component {
            std::path::Component::Normal(part) => part,
            _ => {
                return Err(FsError::InvalidPath {
                    path: relative.display().to_string(),
                    reason: "invalid parent component".to_string(),
                });
            }
        };
        current_relative.push(part);
        current_absolute.push(part);
        match fs::symlink_metadata(&current_absolute) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    return Err(FsError::UnsafeSymlink {
                        path: current_absolute,
                        reason: "path traverses a symbolic link".to_string(),
                    });
                }
                if !metadata.is_dir() {
                    return Err(FsError::InvalidPath {
                        path: relative.display().to_string(),
                        reason: format!(
                            "parent component {} is not a directory",
                            current_relative.display()
                        ),
                    });
                }
                last_existing = current_absolute.clone();
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                if allow_planned && planned_dirs.contains(&current_relative) {
                    continue;
                }
                if missing_is_source {
                    return Err(FsError::SourceMissing(relative.to_path_buf()));
                }
                return Err(FsError::InvalidPath {
                    path: relative.display().to_string(),
                    reason: format!(
                        "parent directory {} does not exist",
                        current_relative.display()
                    ),
                });
            }
            Err(err) => {
                return Err(FsError::io(
                    "inspect parent directory",
                    &current_absolute,
                    err,
                ))
            }
        }
    }
    Ok(last_existing)
}
