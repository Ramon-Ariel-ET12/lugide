use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::FsError;
use crate::model::DirectoryModel;
use crate::ops::{copy_path_no_follow, remove_path_no_follow};
use crate::plan::{FsApplyReport, FsOp, FsPlan};

static STAGING_COUNTER: AtomicU64 = AtomicU64::new(0);

enum Undo {
    Rename { from: PathBuf, to: PathBuf },
    RemoveFile(PathBuf),
    RemoveDir(PathBuf),
    RemoveTree(PathBuf),
}

impl FsPlan {
    /// Apply the plan, rolling back completed work if an operation fails.
    pub fn apply(&self) -> Result<(), FsError> {
        self.apply_report().map(|_| ())
    }

    /// Apply the plan and return a report. Validation runs immediately before
    /// the first mutation. Backups of deleted entries live in a unique staging
    /// directory inside the base directory; after success the staging directory
    /// is removed, and after an ordinary mid-plan failure completed operations
    /// are undone in reverse order.
    pub fn apply_report(&self) -> Result<FsApplyReport, FsError> {
        self.validate()?;
        execute_transaction(self)?;

        let mut report = FsApplyReport::default();
        for op in &self.ops {
            match op {
                FsOp::CreateFile { .. } => report.created_files += 1,
                FsOp::CreateDir { .. } => report.created_dirs += 1,
                FsOp::Rename { .. } => report.renamed += 1,
                FsOp::Move { .. } => report.moved += 1,
                FsOp::Delete { .. } => report.deleted += 1,
                FsOp::Copy { .. } => report.copied += 1,
            }
        }
        report.created = report.created_files + report.created_dirs;
        let model = DirectoryModel::load(&self.base, self.show_hidden)?;
        report.new_entries = model.entries;
        Ok(report)
    }
}

fn create_staging_dir(base: &Path) -> Result<PathBuf, FsError> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    for _ in 0..1024 {
        let sequence = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = format!(
            ".lugide-fs-txn-{}-{}-{}",
            std::process::id(),
            nanos,
            sequence
        );
        let candidate = base.join(name);
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(FsError::io("create staging directory", candidate, err)),
        }
    }
    Err(FsError::Io {
        path: base.to_path_buf(),
        operation: "create unique staging directory",
        source: io::Error::new(
            io::ErrorKind::AlreadyExists,
            "exhausted staging directory name attempts",
        ),
    })
}

fn ordered_ops(ops: &[FsOp]) -> Vec<&FsOp> {
    let mut dirs: Vec<&FsOp> = Vec::new();
    let mut files: Vec<&FsOp> = Vec::new();
    let mut moves: Vec<&FsOp> = Vec::new();
    let mut copies: Vec<&FsOp> = Vec::new();
    let mut deletes: Vec<&FsOp> = Vec::new();

    for op in ops {
        match op {
            FsOp::CreateDir { .. } => dirs.push(op),
            FsOp::CreateFile { .. } => files.push(op),
            FsOp::Rename { .. } | FsOp::Move { .. } => moves.push(op),
            FsOp::Copy { .. } => copies.push(op),
            FsOp::Delete { .. } => deletes.push(op),
        }
    }
    dirs.sort_by_key(|op| {
        if let FsOp::CreateDir { path } = op {
            path.components().count()
        } else {
            0
        }
    });

    let mut ordered = Vec::with_capacity(ops.len());
    ordered.extend(dirs);
    ordered.extend(files);
    ordered.extend(moves);
    ordered.extend(copies);
    ordered.extend(deletes);
    ordered
}

fn execute_transaction(plan: &FsPlan) -> Result<(), FsError> {
    let staging = create_staging_dir(&plan.base)?;
    let mut undo: Vec<Undo> = Vec::new();
    let mut backup_counter = 0usize;

    let result = (|| -> Result<(), FsError> {
        for op in ordered_ops(&plan.ops) {
            match op {
                FsOp::CreateDir { path } => {
                    let absolute = plan.base.join(path);
                    fs::create_dir(&absolute).map_err(|err| {
                        if err.kind() == io::ErrorKind::AlreadyExists {
                            FsError::Collision(absolute.clone())
                        } else {
                            FsError::io("create directory", &absolute, err)
                        }
                    })?;
                    undo.push(Undo::RemoveDir(absolute));
                }
                FsOp::CreateFile { path } => {
                    let absolute = plan.base.join(path);
                    OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&absolute)
                        .map_err(|err| {
                            if err.kind() == io::ErrorKind::AlreadyExists {
                                FsError::Collision(absolute.clone())
                            } else {
                                FsError::io("create file", &absolute, err)
                            }
                        })?;
                    undo.push(Undo::RemoveFile(absolute));
                }
                FsOp::Rename { from, to } | FsOp::Move { from, to } => {
                    let source = plan.base.join(from);
                    let destination = plan.base.join(to);
                    fs::rename(&source, &destination)
                        .map_err(|err| FsError::io("rename or move entry", &destination, err))?;
                    undo.push(Undo::Rename {
                        from: source,
                        to: destination,
                    });
                }
                FsOp::Copy { from, to } => {
                    let source = plan.base.join(from);
                    let destination = plan.base.join(to);
                    copy_path_no_follow(&source, &destination)?;
                    undo.push(Undo::RemoveTree(destination));
                }
                FsOp::Delete { path, .. } => {
                    let absolute = plan.base.join(path);
                    let backup = staging.join(format!("backup-{backup_counter}"));
                    backup_counter += 1;
                    fs::rename(&absolute, &backup)
                        .map_err(|err| FsError::io("stage deleted entry", &absolute, err))?;
                    undo.push(Undo::Rename {
                        from: absolute,
                        to: backup,
                    });
                }
            }
        }
        Ok(())
    })();

    match result {
        Ok(()) => {
            remove_path_no_follow(&staging)
                .map_err(|err| FsError::io("clean up staging directory", &staging, err))?;
            Ok(())
        }
        Err(cause) => {
            let mut rollback_errors = Vec::new();
            for action in undo.into_iter().rev() {
                if let Err(message) = run_undo(action) {
                    rollback_errors.push(message);
                }
            }
            if rollback_errors.is_empty() {
                let _ = remove_path_no_follow(&staging);
                Err(cause)
            } else {
                Err(FsError::RollbackFailed {
                    cause: Box::new(cause),
                    rollback: rollback_errors,
                    staging_dir: staging,
                })
            }
        }
    }
}

fn run_undo(action: Undo) -> Result<(), String> {
    match action {
        Undo::Rename { from, to } => fs::rename(&to, &from)
            .map_err(|err| format!("restore {} to {}: {}", to.display(), from.display(), err)),
        Undo::RemoveFile(path) => match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(format!("remove created file {}: {}", path.display(), err)),
        },
        Undo::RemoveDir(path) => match fs::remove_dir(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(format!(
                "remove created directory {}: {}",
                path.display(),
                err
            )),
        },
        Undo::RemoveTree(path) => remove_path_no_follow(&path)
            .map_err(|err| format!("remove copied path {}: {}", path.display(), err)),
    }
}

#[allow(dead_code)]
fn _assert_ordered_ops_unique() -> HashSet<PathBuf> {
    HashSet::new()
}
