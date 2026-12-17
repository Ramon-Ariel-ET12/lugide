use std::path::PathBuf;

/// Broad category of finder result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FinderKind {
    Files,
    Buffers,
    Recent,
    Directories,
}

/// One searchable item supplied by a provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinderItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub path: Option<PathBuf>,
    pub kind: FinderKind,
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
        }
    }
}

/// One ranked match. `indices` are Unicode scalar (char) indices into
/// `item.title`, sorted ascending, for highlighting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinderMatch {
    pub item: FinderItem,
    pub score: u32,
    pub indices: Vec<u32>,
}
