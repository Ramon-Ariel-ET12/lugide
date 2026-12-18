use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use lugide_fs::{
    copy_entry, create_dir, create_entry, create_file, delete_entry, move_entry, DirEntry,
    DirectoryModel, EntryKind, FsError, FsOp, FsPlan,
};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let sequence = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "lugide-fs-test-{}-{}-{}-{}",
            label,
            std::process::id(),
            nanos,
            sequence
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn write(&self, relative: &str, contents: &str) -> PathBuf {
        let path = self.path.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(&path, contents).expect("write fixture");
        path
    }

    fn mkdir(&self, relative: &str) -> PathBuf {
        let path = self.path.join(relative);
        fs::create_dir_all(&path).expect("create fixture dir");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[cfg(unix)]
fn symlink(target: &str, link: &Path) {
    std::os::unix::fs::symlink(target, link).expect("create symlink");
}

fn wait_no_staging(leftovers: &[String]) -> bool {
    leftovers.is_empty()
}

fn staging_names(root: &Path) -> Vec<String> {
    fs::read_dir(root)
        .expect("read root")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".lugide-fs-txn-"))
        .collect()
}

#[test]
fn load_render_roundtrip_with_spaces_unicode_symlinks_and_hidden() {
    let dir = TempDir::new("roundtrip");
    dir.write("b.txt", "b");
    dir.write("A.txt", "a");
    dir.write("notes file.md", "notes");
    dir.write("café.txt", "cafe");
    dir.write("Zed.txt", "z");
    dir.mkdir("dirb");
    dir.mkdir("Adir");
    dir.write(".secret", "hidden");
    #[cfg(unix)]
    symlink("b.txt", &dir.path().join("link"));
    #[cfg(unix)]
    symlink("missing-target", &dir.path().join("broken"));

    let model = DirectoryModel::load(dir.path(), false).expect("load model");
    let names: Vec<&str> = model.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "Adir",
            "dirb",
            "A.txt",
            "b.txt",
            "café.txt",
            "notes file.md",
            "Zed.txt",
            #[cfg(unix)]
            "broken",
            #[cfg(unix)]
            "link",
        ]
    );
    assert!(!names.contains(&".secret"));
    let rendered = model.render_text();
    assert!(rendered.contains("Adir/\n"));
    assert!(rendered.contains("notes file.md\n"));
    assert!(rendered.contains("café.txt\n"));
    #[cfg(unix)]
    assert!(rendered.contains("link@\n"));
    assert_eq!(model.entry("Adir").unwrap().kind, EntryKind::Directory);
    #[cfg(unix)]
    {
        let link = model.entry("link").unwrap();
        match &link.kind {
            EntryKind::Symlink { target, broken } => {
                assert_eq!(target.as_deref(), Some(Path::new("b.txt")));
                assert!(!*broken);
            }
            other => panic!("expected symlink, got {other:?}"),
        }
        let broken = model.entry("broken").unwrap();
        match &broken.kind {
            EntryKind::Symlink { broken, .. } => assert!(*broken),
            other => panic!("expected symlink, got {other:?}"),
        }
    }

    let report = model
        .apply_edited(&rendered, false)
        .expect("unchanged apply");
    assert_eq!(report.created, 0);
    assert_eq!(report.renamed, 0);
    assert_eq!(report.deleted, 0);
    assert_eq!(report.copied, 0);
    assert_eq!(report.moved, 0);
    assert!(dir.path().join("café.txt").exists());

    let mut toggled = model.clone();
    toggled.toggle_hidden().expect("toggle hidden");
    assert!(toggled.entry(".secret").is_some());
    assert!(toggled.render_text().contains(".secret\n"));
    toggled.toggle_hidden().expect("toggle hidden back");
    assert!(toggled.entry(".secret").is_none());
}

#[test]
fn plan_rename_move_and_reorder() {
    let dir = TempDir::new("rename-move");
    dir.write("a.txt", "a");
    dir.write("b.txt", "b");
    dir.mkdir("sub");

    let model = DirectoryModel::load(dir.path(), false).expect("load");
    let lines: Vec<String> = model
        .render_text()
        .lines()
        .map(|line| match line {
            "b.txt" => "renamed.txt".to_string(),
            "a.txt" => "sub/moved.txt".to_string(),
            other => other.to_string(),
        })
        .collect();
    let edited = format!("{}\n", lines.join("\n"));
    let plan = model.plan_edited(&edited, false).expect("plan");
    assert!(plan
        .ops()
        .iter()
        .any(|op| matches!(op, FsOp::Rename { .. })));
    assert!(plan.ops().iter().any(|op| matches!(op, FsOp::Move { .. })));

    let report = model.apply_edited(&edited, false).expect("apply");
    assert_eq!(report.renamed, 1);
    assert_eq!(report.moved, 1);
    assert_eq!(report.deleted, 0);
    assert!(!dir.path().join("a.txt").exists());
    assert!(!dir.path().join("b.txt").exists());
    assert_eq!(
        fs::read_to_string(dir.path().join("renamed.txt")).unwrap(),
        "b"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("sub/moved.txt")).unwrap(),
        "a"
    );
    assert!(report.new_entries.iter().any(|e| e.name == "renamed.txt"));
    assert!(report.new_entries.iter().any(|e| e.name == "sub"));
}

#[test]
fn plan_create_file_and_directories_including_nested_paths() {
    let dir = TempDir::new("create");
    let model = DirectoryModel::load(dir.path(), false).expect("load");
    let edited = "newfile.txt\nnewdir/\nnewdir/nested file.txt\nnewdir/sub/\n";
    let report = model.apply_edited(edited, false).expect("apply creates");
    assert_eq!(report.created_files, 2);
    assert_eq!(report.created_dirs, 2);
    assert_eq!(report.created, 4);
    assert!(dir.path().join("newfile.txt").is_file());
    assert!(dir.path().join("newdir/nested file.txt").is_file());
    assert!(dir.path().join("newdir/sub").is_dir());

    let again = DirectoryModel::load(dir.path(), false).expect("reload");
    let existing = again.render_text();
    let edited = format!("{existing}extra/\nextra/inside.txt\n");
    let report = again.apply_edited(&edited, false).expect("apply deeper");
    assert!(report.created_dirs >= 1);
    assert!(dir.path().join("extra/inside.txt").is_file());
}

#[test]
fn delete_empty_dir_policy_and_recursive_symlink_safety() {
    let dir = TempDir::new("delete");
    dir.write("file.txt", "x");
    dir.mkdir("empty");
    dir.mkdir("full");
    dir.write("full/child.txt", "child");
    dir.write("full/nested/deeper.txt", "deeper");
    let outside = TempDir::new("outside");
    outside.write("keep.txt", "keep");
    #[cfg(unix)]
    symlink(
        outside.path().to_str().unwrap(),
        &dir.path().join("full/link-to-outside"),
    );

    let model = DirectoryModel::load(dir.path(), false).expect("load");
    let without_file_empty = model
        .render_text()
        .lines()
        .filter(|line| *line != "file.txt" && *line != "empty/")
        .map(|line| format!("{line}\n"))
        .collect::<String>();
    let report = model
        .apply_edited(&without_file_empty, false)
        .expect("delete file and empty dir");
    assert_eq!(report.deleted, 2);
    assert!(!dir.path().join("file.txt").exists());
    assert!(!dir.path().join("empty").exists());

    let model = DirectoryModel::load(dir.path(), false).expect("reload");
    let only_full = model
        .render_text()
        .lines()
        .filter(|line| *line != "full/")
        .map(|line| format!("{line}\n"))
        .collect::<String>();
    let error = model
        .apply_edited(&only_full, false)
        .expect_err("non-empty dir requires recursive delete");
    assert!(
        matches!(error, FsError::DirectoryNotEmpty(_)),
        "got {error:?}"
    );
    assert!(dir.path().join("full/child.txt").exists());

    let report = model
        .apply_edited(&only_full, true)
        .expect("recursive delete allowed");
    assert_eq!(report.deleted, 1);
    assert!(!dir.path().join("full").exists());
    assert_eq!(
        fs::read_to_string(outside.path().join("keep.txt")).unwrap(),
        "keep"
    );
}

#[test]
fn direct_copy_move_create_delete_apis() {
    let dir = TempDir::new("direct");
    let source = dir.write("source.txt", "content");
    let copied = dir.path().join("copied.txt");
    copy_entry(&source, &copied).expect("copy file");
    assert_eq!(fs::read_to_string(&copied).unwrap(), "content");
    assert!(matches!(
        copy_entry(&source, &copied),
        Err(FsError::Collision(_))
    ));

    let tree = dir.mkdir("tree");
    dir.write("tree/a.txt", "a");
    dir.write("tree/sub/b.txt", "b");
    let outside = TempDir::new("copy-out");
    outside.write("external.txt", "external");
    #[cfg(unix)]
    symlink(outside.path().to_str().unwrap(), &tree.join("outside-link"));
    let copied_tree = dir.path().join("tree-copy");
    copy_entry(&tree, &copied_tree).expect("copy tree");
    assert_eq!(
        fs::read_to_string(copied_tree.join("sub/b.txt")).unwrap(),
        "b"
    );
    #[cfg(unix)]
    {
        let metadata = fs::symlink_metadata(copied_tree.join("outside-link")).unwrap();
        assert!(metadata.file_type().is_symlink());
        // The symlink itself is preserved without copying the target directory.
        assert_eq!(
            fs::read_link(copied_tree.join("outside-link")).unwrap(),
            outside.path()
        );
    }

    let moved = dir.path().join("moved.txt");
    move_entry(&copied, &moved).expect("move");
    assert!(!copied.exists());
    assert_eq!(fs::read_to_string(&moved).unwrap(), "content");

    let created_file = dir.path().join("created.txt");
    create_entry(&created_file, EntryKind::File).expect("create file entry");
    assert!(created_file.is_file());
    let created_dir = dir.path().join("created-dir");
    create_entry(&created_dir, EntryKind::Directory).expect("create dir entry");
    assert!(created_dir.is_dir());
    create_file(dir.path().join("plain.txt")).expect("create_file");
    create_dir(dir.path().join("plain-dir")).expect("create_dir");
    assert!(dir.path().join("plain.txt").is_file());

    delete_entry(&created_file, false).expect("delete file");
    assert!(!created_file.exists());
    delete_entry(dir.path().join("plain.txt"), false).expect("delete file 2");
    assert!(!dir.path().join("plain.txt").exists());
    assert!(matches!(
        delete_entry(&tree, false),
        Err(FsError::DirectoryNotEmpty(_))
    ));

    #[cfg(unix)]
    {
        let target_dir = dir.mkdir("symlink-target");
        dir.write("symlink-target/keep.txt", "kept");
        let link = dir.path().join("dir-link");
        symlink("symlink-target", &link);
        delete_entry(&link, false).expect("delete symlink without following");
        assert!(!link.exists());
        assert!(target_dir.join("keep.txt").exists());
    }

    delete_entry(&tree, true).expect("recursive delete");
    assert!(!tree.exists());
}

#[test]
fn validation_rejects_invalid_names_escapes_collisions_duplicates_and_conflicts() {
    let dir = TempDir::new("validation");
    dir.write("existing.txt", "x");
    dir.mkdir("sub");
    let model = DirectoryModel::load(dir.path(), false).expect("load");

    for bad in [
        "../escape.txt",
        "/absolute.txt",
        "sub/../escape.txt",
        "sub//double.txt",
        "./dot.txt",
        ".",
        "..",
        " leading.txt",
        "trailing.txt ",
    ] {
        let edited = format!("existing.txt\nsub/\n{bad}\n");
        let error = model
            .apply_edited(&edited, false)
            .expect_err("invalid name must fail");
        assert!(
            matches!(
                error,
                FsError::InvalidName { .. } | FsError::InvalidPath { .. }
            ),
            "bad {bad:?} gave {error:?}"
        );
    }

    let duplicate = model
        .apply_edited("existing.txt\nsub/\nsame.txt\nsame.txt\n", false)
        .expect_err("duplicate destination");
    assert!(
        matches!(
            duplicate,
            FsError::DuplicateDestination(_) | FsError::Collision(_)
        ),
        "got {duplicate:?}"
    );

    let collision = model
        .apply_edited("existing.txt\nsub/\nnew.txt\nexisting.txt\n", true)
        .expect_err("duplicate existing line");
    assert!(matches!(
        collision,
        FsError::DuplicateDestination(_) | FsError::Collision(_) | FsError::Conflict { .. }
    ));

    let collision_dir = model
        .apply_edited("existing.txt\nsub/\nnew.txt\n", false)
        .expect("valid noop");
    drop(collision_dir);

    let plan = FsPlan::new(
        dir.path(),
        vec![
            FsOp::CreateFile {
                path: PathBuf::from("fresh.txt"),
            },
            FsOp::Delete {
                path: PathBuf::from("fresh.txt"),
                recursive: false,
            },
        ],
        false,
    )
    .expect_err("conflicting roles");
    assert!(matches!(
        plan,
        FsError::Conflict { .. } | FsError::SourceMissing(_)
    ));

    let missing = FsPlan::new(
        dir.path(),
        vec![FsOp::Delete {
            path: PathBuf::from("does-not-exist.txt"),
            recursive: false,
        }],
        false,
    )
    .expect_err("missing source");
    assert!(matches!(missing, FsError::SourceMissing(_)));
}

#[test]
fn validation_rejects_symlink_parent_escape_and_detects_readonly() {
    let dir = TempDir::new("safety");
    dir.write("b.txt", "b");
    let outside = TempDir::new("safety-outside");
    outside.write("secret.txt", "secret");

    #[cfg(unix)]
    {
        symlink(outside.path().to_str().unwrap(), &dir.path().join("escape"));
        let model = DirectoryModel::load(dir.path(), false).expect("load");
        let edited = "b.txt\nescape/secret.txt\n";
        let error = model
            .apply_edited(edited, false)
            .expect_err("symlink parent must be rejected");
        assert!(
            matches!(error, FsError::UnsafeSymlink { .. } | FsError::Collision(_)),
            "got {error:?}"
        );
        assert!(outside.path().join("secret.txt").exists());

        let edited = "escape/b.txt\n";
        let error = model
            .apply_edited(edited, false)
            .expect_err("move through symlink rejected");
        assert!(matches!(error, FsError::UnsafeSymlink { .. }));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let locked = dir.mkdir("locked");
        let metadata = fs::metadata(&locked).unwrap();
        let mut permissions = metadata.permissions();
        let original = permissions.mode();
        permissions.set_mode(0o555);
        fs::set_permissions(&locked, permissions).unwrap();

        let model = DirectoryModel::load(dir.path(), false).expect("load");
        let edited = "b.txt\nlocked/\nlocked/new.txt\n";
        let error = model
            .apply_edited(edited, false)
            .expect_err("readonly parent must fail validation");
        assert!(
            matches!(error, FsError::PermissionDenied(_)),
            "got {error:?}"
        );
        let mut restore = fs::metadata(&locked).unwrap().permissions();
        restore.set_mode(original);
        fs::set_permissions(&locked, restore).unwrap();
    }
}

#[test]
fn transaction_rolls_back_on_mid_plan_failure() {
    let dir = TempDir::new("rollback");
    let long_name = "x".repeat(300);
    let plan = FsPlan::new(
        dir.path(),
        vec![
            FsOp::CreateFile {
                path: PathBuf::from("first.txt"),
            },
            FsOp::CreateFile {
                path: PathBuf::from(&long_name),
            },
        ],
        false,
    )
    .expect("validating long name is filesystem-dependent, not syntactic");
    let error = plan.apply().expect_err("second create must fail");
    assert!(matches!(error, FsError::Io { .. }), "got {error:?}");
    assert!(!dir.path().join("first.txt").exists());
    assert!(wait_no_staging(&staging_names(dir.path())));

    dir.write("a.txt", "a");
    dir.write("c.txt", "c");
    let plan = FsPlan::new(
        dir.path(),
        vec![
            FsOp::Rename {
                from: PathBuf::from("a.txt"),
                to: PathBuf::from("b.txt"),
            },
            FsOp::Rename {
                from: PathBuf::from("c.txt"),
                to: PathBuf::from(&long_name),
            },
        ],
        false,
    )
    .expect("rename plan");
    let error = plan.apply().expect_err("second rename must fail");
    assert!(matches!(error, FsError::Io { .. }), "got {error:?}");
    assert!(dir.path().join("a.txt").exists());
    assert!(!dir.path().join("b.txt").exists());
    assert!(dir.path().join("c.txt").exists());
    assert!(wait_no_staging(&staging_names(dir.path())));
}

#[test]
fn backslash_and_newline_names_roundtrip_when_unchanged() {
    let dir = TempDir::new("escapes");
    let model = DirectoryModel::load(dir.path(), false).expect("load");
    let report = model
        .apply_edited("tab\\tname.txt\nnew@file.txt\n", false)
        .expect("escaped names");
    assert_eq!(report.created_files, 2);
    assert!(dir.path().join("tab\tname.txt").exists());
    assert!(dir.path().join("new@file.txt").exists());

    let model = DirectoryModel::load(dir.path(), false).expect("reload");
    let rendered = model.render_text();
    assert!(rendered.contains("tab\\tname.txt\n"));
    assert!(rendered.contains("new\\@file.txt\n"));
    let report = model.apply_edited(&rendered, false).expect("unchanged");
    assert_eq!(report.created, 0);
    assert_eq!(report.deleted, 0);

    let error = model
        .apply_edited("new@file.txt@\n", false)
        .expect_err("new symlink creation unsupported");
    assert!(matches!(error, FsError::UnsupportedOperation(_)));
    let model = DirectoryModel::load(dir.path(), false).expect("reload metadata");
    let entry = model.entry("tab\tname.txt").expect("tab entry");
    assert_eq!(entry.icon(), "·");
    assert!(entry.size_display().ends_with(" B"));
    assert_eq!(entry.permissions_display().len(), 9);
    assert_eq!(entry.modified_display().len(), 16);
    assert!(model.entry_for_line("tab\\tname.txt").is_some());
    let _ = DirEntry {
        name: String::new(),
        path: PathBuf::new(),
        kind: EntryKind::File,
        size: 0,
        readonly: false,
        hidden: false,
        permissions: String::new(),
        modified: None,
    };
}
