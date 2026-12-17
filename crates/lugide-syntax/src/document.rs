use std::ops::Range;

use tree_sitter::{Node, Parser, Query, Tree};

use crate::edit::SyntaxEdit;
use crate::fold::{collect_folds, FoldRange};
use crate::highlight::{
    collect_fallback_candidates, collect_query_candidates, normalize_candidates, HighlightSpan,
};
use crate::language::{bundled_highlight_query, language as resolve_language, LanguageId};

/// Incremental syntax state for one document.
pub struct DocumentSyntax {
    language: LanguageId,
    parser: Option<Parser>,
    query: Option<Query>,
    tree: Option<Tree>,
    highlights: Vec<HighlightSpan>,
    folds: Vec<FoldRange>,
    line_starts: Vec<usize>,
    parse_error: bool,
    last_source_hash: Option<u64>,
    last_source_len: usize,
    parse_count: u64,
}

impl DocumentSyntax {
    pub fn new(language: LanguageId) -> Self {
        let mut document = Self {
            language,
            parser: None,
            query: None,
            tree: None,
            highlights: Vec::new(),
            folds: Vec::new(),
            line_starts: Vec::new(),
            parse_error: false,
            last_source_hash: None,
            last_source_len: 0,
            parse_count: 0,
        };
        document.configure_language(language);
        document
    }

    pub fn language(&self) -> LanguageId {
        self.language
    }

    pub fn set_language(&mut self, language: LanguageId) {
        if self.language == language {
            return;
        }
        self.tree = None;
        self.highlights.clear();
        self.folds.clear();
        self.parse_error = false;
        self.line_starts.clear();
        self.last_source_hash = None;
        self.last_source_len = 0;
        self.configure_language(language);
    }

    fn configure_language(&mut self, language: LanguageId) {
        self.language = language;
        self.parser = None;
        self.query = None;
        if language == LanguageId::Plain {
            return;
        }
        let Some(grammar) = resolve_language(language) else {
            return;
        };
        let mut parser = Parser::new();
        if parser.set_language(&grammar).is_ok() {
            if let Some(query_source) = bundled_highlight_query(language) {
                if let Ok(query) = Query::new(&grammar, query_source) {
                    self.query = Some(query);
                }
            }
            self.parser = Some(parser);
        }
    }

    /// Full parse of `source`. No-op when the exact same source is already
    /// parsed and a tree exists.
    pub fn parse(&mut self, source: &str) {
        let source_hash = hash_source(source);
        if self.tree.is_some()
            && self.last_source_hash == Some(source_hash)
            && self.last_source_len == source.len()
        {
            return;
        }

        if self.language == LanguageId::Plain || self.parser.is_none() {
            self.tree = None;
            self.highlights.clear();
            self.folds.clear();
            self.parse_error = false;
            self.finish_metadata(source, source_hash);
            return;
        }

        let tree = self.parser.as_mut().and_then(|parser| {
            parser.reset();
            parser.parse(source, None)
        });
        self.tree = tree;
        self.parse_count = self.parse_count.saturating_add(1);
        self.refresh(source, source_hash);
    }

    /// Apply an incremental edit and reparse against the edited previous tree.
    /// `source` must be the full new document text.
    pub fn apply_edit(&mut self, edit: SyntaxEdit, source: &str) {
        let source_hash = hash_source(source);
        if self.language == LanguageId::Plain || self.parser.is_none() {
            self.tree = None;
            self.highlights.clear();
            self.folds.clear();
            self.parse_error = false;
            self.finish_metadata(source, source_hash);
            return;
        }

        let input_edit = edit.to_input_edit();
        let old_tree = self.tree.take();
        let new_tree = match self.parser.as_mut() {
            Some(parser) => match old_tree {
                Some(mut tree) => {
                    tree.edit(&input_edit);
                    parser.parse(source, Some(&tree))
                }
                None => {
                    parser.reset();
                    parser.parse(source, None)
                }
            },
            None => None,
        };
        self.tree = new_tree;
        self.parse_count = self.parse_count.saturating_add(1);
        self.refresh(source, source_hash);
    }

    fn refresh(&mut self, source: &str, source_hash: u64) {
        let mut highlights = Vec::new();
        let mut folds = Vec::new();
        let mut parse_error = false;

        if let Some(tree) = self.tree.as_ref() {
            let root = tree.root_node();
            parse_error = root.has_error();
            let mut candidates = Vec::new();
            if let Some(query) = self.query.as_ref() {
                collect_query_candidates(self.language, query, root, source, &mut candidates);
            }
            collect_fallback_candidates(self.language, root, source, &mut candidates);
            highlights = normalize_candidates(candidates, source);
            adjust_highlights(self.language, source, &mut highlights);
            if !source.trim().is_empty() {
                folds = collect_folds(root);
            }
        }

        self.highlights = highlights;
        self.folds = folds;
        self.parse_error = parse_error;
        self.finish_metadata(source, source_hash);
    }

    fn finish_metadata(&mut self, source: &str, source_hash: u64) {
        self.line_starts = compute_line_starts(source);
        self.last_source_len = source.len();
        self.last_source_hash = Some(source_hash);
    }

    pub fn highlights(&self) -> &[HighlightSpan] {
        &self.highlights
    }

    pub fn folds(&self) -> &[FoldRange] {
        &self.folds
    }

    pub fn has_parse_error(&self) -> bool {
        self.parse_error
    }

    pub fn root_node(&self) -> Option<Node<'_>> {
        self.tree.as_ref().map(|tree| tree.root_node())
    }

    pub fn tree(&self) -> Option<&Tree> {
        self.tree.as_ref()
    }

    /// Number of parse/update operations performed; unchanged `parse` calls
    /// do not increment this.
    pub fn parse_count(&self) -> u64 {
        self.parse_count
    }

    pub fn line_count(&self) -> usize {
        self.line_starts.len().max(1)
    }

    /// Byte range for a 0-based line, including its trailing newline.
    pub fn line_byte_range(&self, line: usize) -> Option<Range<usize>> {
        if line >= self.line_starts.len() {
            return None;
        }
        let start = self.line_starts[line];
        let end = self
            .line_starts
            .get(line + 1)
            .copied()
            .unwrap_or(self.last_source_len);
        Some(start..end)
    }

    /// Cached highlight spans intersecting a 0-based line.
    pub fn highlights_for_line(&self, line: usize) -> &[HighlightSpan] {
        let Some(range) = self.line_byte_range(line) else {
            return &[];
        };
        self.highlights_in_byte_range(range.start, range.end)
    }

    pub fn highlights_in_byte_range(&self, start_byte: usize, end_byte: usize) -> &[HighlightSpan] {
        if start_byte >= end_byte {
            return &[];
        }
        let spans = &self.highlights;
        let start_index = spans.partition_point(|span| span.end_byte <= start_byte);
        let end_index = spans.partition_point(|span| span.start_byte < end_byte);
        if start_index >= end_index {
            &[]
        } else {
            &spans[start_index..end_index]
        }
    }
}

fn adjust_highlights(language: LanguageId, source: &str, spans: &mut [HighlightSpan]) {
    use crate::HighlightGroup;
    for span in spans.iter_mut() {
        if !source.is_char_boundary(span.start_byte) || !source.is_char_boundary(span.end_byte) {
            continue;
        }
        let before = &source[..span.start_byte];
        let after = &source[span.end_byte..];
        let text = &source[span.start_byte..span.end_byte];
        if span.group == HighlightGroup::Constant
            && text.chars().next().is_some_and(|ch| ch.is_ascii_digit())
        {
            span.group = HighlightGroup::Number;
        }
        match language {
            LanguageId::Json | LanguageId::Yaml
                if span.group == HighlightGroup::String
                    && after.trim_start_matches([' ', '\t']).starts_with(':') =>
            {
                span.group = HighlightGroup::Property;
            }
            LanguageId::JavaScript | LanguageId::TypeScript | LanguageId::Tsx
                if matches!(span.group, HighlightGroup::Variable | HighlightGroup::Type)
                    && before.trim_end().ends_with("function") =>
            {
                span.group = HighlightGroup::Function;
            }
            _ => {}
        }
    }
}

fn compute_line_starts(source: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (index, byte) in source.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(index + 1);
        }
    }
    starts
}

fn hash_source(source: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for &byte in source.as_bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}
