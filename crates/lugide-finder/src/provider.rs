use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use ignore::WalkBuilder;
use lugide_search::{SearchOptions, SearchPattern};

use crate::path_format::PathFormatContext;
use crate::types::{FinderItem, FinderKind, FinderLocation, FinderMatch};

/// Maximum bytes inspected for one grep file.
pub const GREP_MAX_FILE_BYTES: u64 = 512 * 1024;
/// Maximum characters kept in one grep snippet/subtitle.
pub const GREP_SNIPPET_CHARS: usize = 160;

/// Extensible item source. Default providers collect items once and are scored
/// by the fuzzy engine. Query-driven providers (such as live grep) override
/// `is_query_driven` and `search_query` to perform cancellable live searches.
pub trait SearchProvider: Send + 'static {
    fn collect(&self, cancel: &AtomicBool) -> Vec<FinderItem>;

    fn kind(&self) -> FinderKind {
        FinderKind::Files
    }

    fn is_query_driven(&self) -> bool {
        false
    }

    fn search_query(&self, query: &str, cancel: &AtomicBool) -> Vec<FinderMatch> {
        let _ = (query, cancel);
        Vec::new()
    }

    /// Query-driven providers can surface a structured query error (for
    /// example an invalid regex) without aborting the background session.
    fn search_query_result(
        &self,
        query: &str,
        cancel: &AtomicBool,
    ) -> Result<Vec<FinderMatch>, String> {
        Ok(self.search_query(query, cancel))
    }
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
            &self.root,
            FinderKind::Files,
            self.hidden,
            self.respect_gitignore,
            self.max_items,
            cancel,
        )
    }

    fn kind(&self) -> FinderKind {
        FinderKind::Files
    }
}

/// Files from the nearest enclosing git repository (no git subprocesses).
/// Returns no items when the start directory is not inside a git work tree.
#[derive(Debug, Clone)]
pub struct GitFilesProvider {
    pub start: PathBuf,
    pub root: Option<PathBuf>,
    pub hidden: bool,
    pub max_items: usize,
}

impl GitFilesProvider {
    pub fn new(start: impl Into<PathBuf>) -> Self {
        let start = start.into();
        let root = find_git_root(&start);
        Self {
            start,
            root,
            hidden: false,
            max_items: 50_000,
        }
    }

    pub fn hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }

    pub fn max_items(mut self, max_items: usize) -> Self {
        self.max_items = max_items;
        self
    }
}

fn find_git_root(start: &Path) -> Option<PathBuf> {
    let mut current = if start.is_absolute() {
        start.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(start)
    };
    if current.is_file() {
        current.pop();
    }
    loop {
        if current.join(".git").exists() {
            return Some(current);
        }
        if !current.pop() {
            return None;
        }
    }
}

impl SearchProvider for GitFilesProvider {
    fn collect(&self, cancel: &AtomicBool) -> Vec<FinderItem> {
        let Some(root) = &self.root else {
            return Vec::new();
        };
        walk_provider(
            root,
            &self.start,
            FinderKind::GitFiles,
            self.hidden,
            true,
            self.max_items,
            cancel,
        )
    }

    fn kind(&self) -> FinderKind {
        FinderKind::GitFiles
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
            &self.root,
            FinderKind::Directories,
            self.hidden,
            self.respect_gitignore,
            self.max_items,
            cancel,
        )
    }

    fn kind(&self) -> FinderKind {
        FinderKind::Directories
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

    fn kind(&self) -> FinderKind {
        self.items
            .first()
            .map(|item| item.kind)
            .unwrap_or(FinderKind::Files)
    }
}

/// Native live grep provider: walks the workspace with `ignore` rules and
/// searches file contents with a smartcase regex. Runs entirely in-process and
/// checks cancellation between files, lines, and matches.
#[derive(Debug, Clone)]
pub struct GrepProvider {
    pub root: PathBuf,
    pub hidden: bool,
    pub respect_gitignore: bool,
    pub max_files: usize,
    pub max_matches: usize,
    pub max_file_bytes: u64,
    pub ignorecase: bool,
    pub smartcase: bool,
}

impl GrepProvider {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            hidden: false,
            respect_gitignore: true,
            max_files: 20_000,
            max_matches: 500,
            max_file_bytes: GREP_MAX_FILE_BYTES,
            ignorecase: true,
            smartcase: true,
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

    pub fn max_files(mut self, max_files: usize) -> Self {
        self.max_files = max_files;
        self
    }

    pub fn max_matches(mut self, max_matches: usize) -> Self {
        self.max_matches = max_matches;
        self
    }

    pub fn ignorecase(mut self, ignorecase: bool) -> Self {
        self.ignorecase = ignorecase;
        self
    }

    pub fn smartcase(mut self, smartcase: bool) -> Self {
        self.smartcase = smartcase;
        self
    }
}

impl SearchProvider for GrepProvider {
    fn collect(&self, _cancel: &AtomicBool) -> Vec<FinderItem> {
        Vec::new()
    }

    fn kind(&self) -> FinderKind {
        FinderKind::Grep
    }

    fn is_query_driven(&self) -> bool {
        true
    }

    fn search_query(&self, query: &str, cancel: &AtomicBool) -> Vec<FinderMatch> {
        self.search_query_result(query, cancel).unwrap_or_default()
    }

    fn search_query_result(
        &self,
        query: &str,
        cancel: &AtomicBool,
    ) -> Result<Vec<FinderMatch>, String> {
        if query.trim().is_empty() || cancel.load(Ordering::Relaxed) {
            return Ok(Vec::new());
        }
        let options = SearchOptions {
            ignorecase: self.ignorecase,
            smartcase: self.smartcase,
            wrapscan: false,
        };
        let pattern = SearchPattern::compile(query, &options).map_err(|err| err.0)?;
        let path_context = PathFormatContext::for_workspace(self.root.clone());
        let mut builder = WalkBuilder::new(&self.root);
        builder
            .hidden(!self.hidden)
            .follow_links(false)
            .ignore(false)
            .parents(self.respect_gitignore)
            .git_ignore(self.respect_gitignore)
            .git_global(self.respect_gitignore)
            .git_exclude(self.respect_gitignore)
            .require_git(false);
        let mut results = Vec::new();
        let mut files_seen = 0usize;
        'walk: for entry in builder.build() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            if results.len() >= self.max_matches || files_seen >= self.max_files {
                break;
            }
            let Ok(entry) = entry else { continue };
            if entry.depth() == 0 {
                continue;
            }
            let Some(file_type) = entry.file_type() else {
                continue;
            };
            if !file_type.is_file() || file_type.is_symlink() {
                continue;
            }
            files_seen += 1;
            let path = entry.path().to_path_buf();
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.len() > self.max_file_bytes {
                continue;
            }
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            if bytes.len() as u64 > self.max_file_bytes {
                continue;
            }
            if bytes.iter().take(8192).any(|byte| *byte == 0) {
                continue;
            }
            let Ok(content) = String::from_utf8(bytes) else {
                continue;
            };
            let display_path = path_context.format(&path);
            for (line_idx, line) in content.split('\n').enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    break 'walk;
                }
                if results.len() >= self.max_matches {
                    break 'walk;
                }
                let line = line.strip_suffix('\r').unwrap_or(line);
                let matches_on_line = pattern.find_all_in_line(line);
                let Some(first) = matches_on_line.first().copied() else {
                    continue;
                };
                let column = first.0;
                let (snippet, snippet_matches) = build_grep_snippet(line, &matches_on_line);
                let prefix = format!("{}:{}  ", line_idx + 1, column + 1);
                let prefix_chars = prefix.chars().count() as u32;
                let mut subtitle_indices = Vec::new();
                for (start, end) in &snippet_matches {
                    for index in *start..*end {
                        subtitle_indices.push(prefix_chars + index as u32);
                    }
                }
                subtitle_indices.sort_unstable();
                subtitle_indices.dedup();
                let item = FinderItem::new(
                    format!("{}:{}:{}", path.display(), line_idx + 1, column + 1),
                    display_path.clone(),
                    format!("{prefix}{snippet}"),
                    Some(path.clone()),
                    FinderKind::Grep,
                )
                .with_location(FinderLocation::new(line_idx, column))
                .with_snippet(snippet);
                results.push(FinderMatch {
                    item,
                    score: 0,
                    indices: Vec::new(),
                    subtitle_indices,
                });
            }
        }
        Ok(results)
    }
}

/// Build a bounded snippet centred on the first match, preserving leading
/// whitespace and mapping every visible match to snippet-relative char ranges.
fn build_grep_snippet(line: &str, matches: &[(usize, usize)]) -> (String, Vec<(usize, usize)>) {
    let chars: Vec<char> = line.chars().collect();
    let total = chars.len();
    if total <= GREP_SNIPPET_CHARS {
        return (line.to_string(), matches.to_vec());
    }
    let first = matches.first().copied().unwrap_or((0, 1));
    let max = GREP_SNIPPET_CHARS.max(4);
    let budget = max.saturating_sub(2);
    let first_len = first.1.saturating_sub(first.0).max(1).min(budget);
    let before = budget.saturating_sub(first_len) / 3;
    let mut start = first.0.saturating_sub(before);
    let mut end = start.saturating_add(budget).min(total);
    if end < first.1 {
        end = first.1.min(total);
        start = end.saturating_sub(budget);
    }
    let has_prefix = start > 0;
    let has_suffix = end < total;
    let mut out = String::new();
    if has_prefix {
        out.push('…');
    }
    let offset = usize::from(has_prefix);
    for ch in &chars[start..end] {
        out.push(*ch);
    }
    if has_suffix {
        out.push('…');
    }
    let mapped = matches
        .iter()
        .filter_map(|(match_start, match_end)| {
            let clipped_start = (*match_start).max(start);
            let clipped_end = (*match_end).min(end);
            if clipped_start >= clipped_end {
                return None;
            }
            Some((
                offset + (clipped_start - start),
                offset + (clipped_end - start),
            ))
        })
        .collect();
    (out, mapped)
}

fn walk_provider(
    root: &PathBuf,
    workspace_root: &Path,
    kind: FinderKind,
    include_hidden: bool,
    respect_gitignore: bool,
    max_items: usize,
    cancel: &AtomicBool,
) -> Vec<FinderItem> {
    if cancel.load(Ordering::Relaxed) || max_items == 0 {
        return Vec::new();
    }
    let path_context = PathFormatContext::for_workspace(workspace_root.to_path_buf());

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
            FinderKind::Files | FinderKind::GitFiles => file_type.is_file(),
            FinderKind::Directories => file_type.is_dir(),
            FinderKind::Grep | FinderKind::Buffers | FinderKind::Recent | FinderKind::Commands => {
                false
            }
        };
        if !keep || file_type.is_symlink() {
            continue;
        }

        let path = entry.path().to_path_buf();
        let title = path_context.format(&path);
        let id = path.to_string_lossy().into_owned();
        let subtitle = match kind {
            FinderKind::Files => "file",
            FinderKind::Directories => "directory",
            FinderKind::GitFiles => "git file",
            _ => "",
        };
        items.push(FinderItem::new(id, title, subtitle, Some(path), kind));
    }
    items
}
