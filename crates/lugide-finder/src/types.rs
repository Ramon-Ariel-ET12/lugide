use std::path::PathBuf;

/// Broad category of finder result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FinderKind {
    Files,
    Buffers,
    Recent,
    Directories,
    Grep,
    GitFiles,
    Commands,
}

/// Zero-based line and character column target (used for grep and buffer jumps).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct FinderLocation {
    pub line: usize,
    pub column: usize,
}

impl FinderLocation {
    pub fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }
}

/// One searchable item supplied by a provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinderItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub path: Option<PathBuf>,
    pub kind: FinderKind,
    /// Optional jump target (grep match line/column, buffer cursor, ...).
    pub location: Option<FinderLocation>,
    /// Optional snippet/context text associated with a match.
    pub snippet: Option<String>,
}

impl FinderItem {
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        path: Option<PathBuf>,
        kind: FinderKind,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: subtitle.into(),
            path,
            kind,
            location: None,
            snippet: None,
        }
    }

    pub fn with_location(mut self, location: FinderLocation) -> Self {
        self.location = Some(location);
        self
    }

    pub fn with_snippet(mut self, snippet: impl Into<String>) -> Self {
        self.snippet = Some(snippet.into());
        self
    }
}

/// One ranked match. `indices` are Unicode scalar (char) indices into
/// `item.title`, sorted ascending, for highlighting. `subtitle_indices` use the
/// same convention for `item.subtitle`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinderMatch {
    pub item: FinderItem,
    pub score: u32,
    pub indices: Vec<u32>,
    pub subtitle_indices: Vec<u32>,
}
