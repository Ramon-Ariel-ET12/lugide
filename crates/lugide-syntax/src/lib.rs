//! Native Tree-sitter syntax support for Lugide.
//!
//! Bundles Tree-sitter grammars for Rust, JavaScript, TypeScript, TSX, Python,
//! C, C++, Go, JSON, TOML, Markdown, Bash, HTML, CSS, and YAML. Provides
//! language detection, incremental parsing, cached syntax highlighting, and
//! syntax-based folding.
//!
//! # Highlight query sourcing
//!
//! Each grammar crate ships its own highlight query as a constant
//! (`HIGHLIGHTS_QUERY`, `HIGHLIGHT_QUERY`, or `HIGHLIGHT_QUERY_BLOCK` for
//! Markdown). [`language::bundled_highlight_query`] exposes those constants and
//! [`DocumentSyntax`] compiles one query per document language. Captures are
//! mapped by [`HighlightGroup::from_capture_name`], which understands standard
//! Tree-sitter capture names and dotted variants (`function.method`,
//! `type.builtin`, `string.escape`, `constant.builtin`, `punctuation.bracket`,
//! `markup.heading`, etc.).
//!
//! A low-priority AST walker supplements query captures by classifying
//! remaining leaf tokens and whole string/comment/number/scalar nodes. This
//! keeps highlighting robust if a grammar query omits a construct or fails to
//! compile. Normalized spans are sorted, non-overlapping, and UTF-8 safe;
//! more specific (shorter) spans win over container spans, and query spans
//! win over fallback spans of the same range.
//!
//! # Incremental parsing
//!
//! [`DocumentSyntax::apply_edit`] edits the previous tree with `Tree::edit`
//! and reparses against it so Tree-sitter can reuse unchanged subtrees.
//! [`DocumentSyntax::parse`] performs a full parse and is a no-op when called
//! again with the exact same source. `highlights()`/`folds()` only return
//! cached results and never parse.

mod document;
mod edit;
mod fold;
mod highlight;
mod language;

pub use document::DocumentSyntax;
pub use edit::{replace_range, SyntaxEdit};
pub use fold::FoldRange;
pub use highlight::{HighlightGroup, HighlightSpan};
pub use language::{language, LanguageId, LanguageRegistry};
