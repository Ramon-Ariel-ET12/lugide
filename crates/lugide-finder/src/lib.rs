//! Native asynchronous fuzzy finder built on the `nucleo` matcher engine.
//!
//! Providers run on a background worker so the UI thread never traverses the
//! filesystem or scores items. Queries are coalesced through shared state with
//! a condition variable; results are capped to a small top-K list. Built-in
//! providers bound memory with `max_items`. Live grep is a query-driven
//! provider using `ignore` + `regex`; preview loading/syntax highlighting runs
//! on its own latest-wins worker.

mod engine;
mod path_format;
mod preview;
mod provider;
mod session;
mod types;

pub use path_format::{format_path, home_dir_from_env, PathFormatContext};
pub use preview::{
    load_preview, PreviewDocument, PreviewHighlight, PreviewLine, PreviewRequest, PreviewSession,
    PreviewStatus, DEFAULT_PREVIEW_CONTEXT_LINES, DEFAULT_PREVIEW_MAX_BYTES,
    DEFAULT_PREVIEW_MAX_LINES, PREVIEW_SYNTAX_MAX_BYTES,
};
pub use provider::{
    DirectoryProvider, FileProvider, GitFilesProvider, GrepProvider, SearchProvider,
    StaticProvider, GREP_MAX_FILE_BYTES, GREP_SNIPPET_CHARS,
};
pub use session::{Finder, FinderSession, DEFAULT_RESULT_LIMIT};
pub use types::{FinderItem, FinderKind, FinderLocation, FinderMatch};
