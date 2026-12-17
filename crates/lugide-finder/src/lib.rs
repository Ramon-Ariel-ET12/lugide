//! Native asynchronous fuzzy finder built on the `nucleo` matcher engine.
//!
//! Providers run on a background worker so the UI thread never traverses the
//! filesystem or scores items. Queries are coalesced through shared state with
//! a condition variable; results are capped to a small top-K list. Built-in
//! providers bound memory with `max_items`.

mod engine;
mod provider;
mod session;
mod types;

pub use provider::{DirectoryProvider, FileProvider, SearchProvider, StaticProvider};
pub use session::{Finder, FinderSession, DEFAULT_RESULT_LIMIT};
pub use types::{FinderItem, FinderKind, FinderMatch};
