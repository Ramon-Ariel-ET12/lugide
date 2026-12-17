use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use ignore::WalkBuilder;

use crate::types::{FinderItem, FinderKind};

/// Extensible item source. `collect` runs on a background thread and must
/// check `cancel` regularly so `FinderSession::drop` stays responsive.
pub trait SearchProvider: Send + 'static {
    fn collect(&self, cancel: &AtomicBool) -> Vec<FinderItem>;
}

/// File walker rooted at a directory.
#[derive(Debug, Clone)]
pub struct FileProvider {
    pub root: PathBuf,
    /// Include hidden files and directories when true.
    pub hidden: bool,
    /// Respect `.gitignore`, `.git/info/exclude` and global git ignore rules.
    pub respect_gitignore: bool,
    /// Upper bound on collected items.
    pub max_items: usize,
}

impl FileProvider {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            hidden: false,
            respect_gitignore: true,
            max_items: 50_000,
        }
    }

    pub fn hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }

    pub fn respect_gitignore(mut self, respect: bool) -> Self {
        self.respect_gitignore = respect;
        self
    }

    pub fn max_items(mut self, max_items: usize) -> Self {
        self.max_items = max_items;
        self
    }
}

impl SearchProvider for FileProvider {
    fn collect(&self, cancel: &AtomicBool) -> Vec<FinderItem> {
        walk_provider(
            &self.root,
            FinderKind::Files,
            self.hidden,
            self.respect_gitignore,
            self.max_items,
            cancel,
        )
    }
}

/// Directory walker rooted at a directory.
#[derive(Debug, Clone)]
pub struct DirectoryProvider {
    pub root: PathBuf,
    /// Include hidden directories when true.
    pub hidden: bool,
    /// Respect ignore files when true.
    pub respect_gitignore: bool,
    /// Upper bound on collected items.
    pub max_items: usize,
}

impl DirectoryProvider {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            hidden: false,
            respect_gitignore: true,
            max_items: 50_000,
        }
    }

    pub fn hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }

    pub fn respect_gitignore(mut self, respect: bool) -> Self {
        self.respect_gitignore = respect;
        self
    }

    pub fn max_items(mut self, max_items: usize) -> Self {
        self.max_items = max_items;
        self
    }
}

impl SearchProvider for DirectoryProvider {
    fn collect(&self, cancel: &AtomicBool) -> Vec<FinderItem> {
        walk_provider(
            &self.root,
            FinderKind::Directories,
            self.hidden,
            self.respect_gitignore,
            self.max_items,
            cancel,
        )
    }
}

/// Caller-supplied items such as open buffers or recent files. Order is
/// preserved for empty queries and used as the tie-breaker for equal scores.
#[derive(Debug, Clone)]
pub struct StaticProvider {
    pub items: Vec<FinderItem>,
}

impl StaticProvider {
    pub fn new(items: Vec<FinderItem>) -> Self {
        Self { items }
    }

    /// Keep only items of a specific kind while preserving order.
    pub fn for_kind(kind: FinderKind, items: Vec<FinderItem>) -> Self {
        Self {
            items: items.into_iter().filter(|item| item.kind == kind).collect(),
        }
    }
}

impl SearchProvider for StaticProvider {
    fn collect(&self, cancel: &AtomicBool) -> Vec<FinderItem> {
        if cancel.load(Ordering::Relaxed) {
            return Vec::new();
        }
        self.items.clone()
    }
}

fn walk_provider(
    root: &PathBuf,
    kind: FinderKind,
    include_hidden: bool,
    respect_gitignore: bool,
    max_items: usize,
    cancel: &AtomicBool,
) -> Vec<FinderItem> {
    if cancel.load(Ordering::Relaxed) || max_items == 0 {
        return Vec::new();
    }

    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(!include_hidden)
        .follow_links(false)
        .ignore(false)
        .parents(respect_gitignore)
        .git_ignore(respect_gitignore)
        .git_global(respect_gitignore)
        .git_exclude(respect_gitignore)
        .require_git(false);

    let mut items = Vec::new();
    for result in builder.build() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if items.len() >= max_items {
            break;
        }
        let Ok(entry) = result else { continue };
        if entry.depth() == 0 {
            continue;
        }
        let Some(file_type) = entry.file_type() else {
            continue;
        };
        let keep = match kind {
            FinderKind::Files => file_type.is_file(),
            FinderKind::Directories => file_type.is_dir(),
            FinderKind::Buffers | FinderKind::Recent => false,
        };
        if !keep || file_type.is_symlink() {
            continue;
        }

        let path = entry.path().to_path_buf();
        let relative = path.strip_prefix(root).unwrap_or(&path);
        let title = relative.to_string_lossy().replace('\\', "/");
        let id = path.to_string_lossy().into_owned();
        items.push(FinderItem {
            id,
            title,
            subtitle: String::new(),
            path: Some(path),
            kind,
        });
    }
    items
}
