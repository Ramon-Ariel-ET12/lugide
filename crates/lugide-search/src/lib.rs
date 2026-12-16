//! Search patterns and substitution.
//!
//! Lugide uses Rust `regex` syntax as its search pattern language. This module is the
//! compatibility layer: Vim-style `\<` / `\>` word boundaries, `\c` / `\C` case flags and
//! Vim-style replacement escapes (`&`, `\0`..`\9`, `\&`, `\\`, `\r` line split marker) are
//! translated here while matching and captures are delegated to `regex`.

use std::ops::Range;
use thiserror::Error;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchOptions {
    /// `ignorecase`
    pub ignorecase: bool,
    /// `smartcase` (only meaningful together with `ignorecase`)
    pub smartcase: bool,
    /// `wrapscan`
    pub wrapscan: bool,
}

#[derive(Clone, Debug)]
pub struct SearchPattern {
    raw: String,
    regex: regex::Regex,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchInfo {
    /// Char index of match start in the original line.
    pub start: usize,
    /// Char index of match end (exclusive) in the original line.
    pub end: usize,
    /// Replacement text expanded for this match (`&`, `\1`, ... already resolved).
    pub replacement: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubstitutedLine {
    pub new_line: String,
    /// Char ranges in the original line that were replaced.
    pub ranges: Vec<(usize, usize)>,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[error("{0}")]
pub struct SearchError(pub String);

impl SearchPattern {
    /// Compile `raw` with the given search options (caller already resolved `hlsearch` etc.).
    pub fn compile(raw: &str, opts: &SearchOptions) -> Result<Self, SearchError> {
        if raw.is_empty() {
            return Err(SearchError("E35: Empty pattern".to_string()));
        }
        let (translated, explicit_case) = translate_pattern(raw);
        let default_case_insensitive =
            opts.ignorecase && !(opts.smartcase && raw.chars().any(|ch| ch.is_uppercase()));
        let case_insensitive = explicit_case.unwrap_or(default_case_insensitive);
        let regex = regex::RegexBuilder::new(&translated)
            .case_insensitive(case_insensitive)
            .build()
            .map_err(|err| SearchError(format!("E55: Invalid pattern: {err}")))?;
        Ok(Self {
            raw: raw.to_string(),
            regex,
        })
    }

    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// Find the earliest match in `line` starting at or after char column `from_col`.
    /// Returns char indices `(start, end)` (end exclusive). Empty matches are permitted.
    pub fn find_forward(&self, line: &str, from_col: usize) -> Option<(usize, usize)> {
        let offsets = char_offsets(line);
        let start_byte = *offsets.get(from_col)?;
        let matched = self.regex.find_at(line, start_byte)?;
        Some(byte_range_to_char_range(
            line,
            matched.start()..matched.end(),
        ))
    }

    /// Find the last match in `line` whose end is at or before char column `before_col`
    /// (used for backward search, where the cursor itself should not match unless it is
    /// at the end boundary). Returns char indices `(start, end)`.
    pub fn find_backward(&self, line: &str, before_col: usize) -> Option<(usize, usize)> {
        let mut result = None;
        for (start, end) in self.find_all_in_line(line) {
            if start >= before_col {
                break;
            }
            if end <= before_col {
                result = Some((start, end));
            }
        }
        result
    }

    /// All non-overlapping matches in `line` as char ranges from left to right.
    pub fn find_all_in_line(&self, line: &str) -> Vec<(usize, usize)> {
        let mut matches = Vec::new();
        let mut search_from = 0usize;
        while search_from <= line.len() {
            let Some(matched) = self.regex.find_at(line, search_from) else {
                break;
            };
            let start = matched.start();
            let end = matched.end();
            matches.push(byte_range_to_char_range(line, start..end));
            if start == end {
                if end >= line.len() {
                    break;
                }
                let char_len = line[end..]
                    .chars()
                    .next()
                    .map(|ch| ch.len_utf8())
                    .unwrap_or(1);
                search_from = end + char_len;
            } else {
                search_from = end;
            }
        }
        matches
    }

    /// All matches in `line` with their expanded replacement strings.
    pub fn matches_with_replacement(
        &self,
        line: &str,
        replacement: &str,
    ) -> Result<Vec<MatchInfo>, SearchError> {
        let mut matches = Vec::new();
        for captures in self.regex.captures_iter(line) {
            let Some(whole) = captures.get(0) else {
                continue;
            };
            let (start, end) = byte_range_to_char_range(line, whole.start()..whole.end());
            let mut groups = Vec::with_capacity(captures.len().saturating_sub(1));
            for index in 1..captures.len() {
                groups.push(captures.get(index).map(|group| group.as_str().to_string()));
            }
            let expanded = expand_replacement(replacement, whole.as_str(), &groups);
            matches.push(MatchInfo {
                start,
                end,
                replacement: expanded,
            });
        }
        Ok(matches)
    }
}

/// Substitute matches in one line. If `global` is false, only the first match is replaced.
pub fn substitute_line(
    pattern: &SearchPattern,
    line: &str,
    replacement: &str,
    global: bool,
) -> Result<SubstitutedLine, SearchError> {
    let matches = pattern.matches_with_replacement(line, replacement)?;
    let selected: Vec<usize> = if global {
        (0..matches.len()).collect()
    } else if matches.is_empty() {
        Vec::new()
    } else {
        vec![0]
    };
    Ok(substitute_matches(line, &matches, &selected))
}

/// Substitute a specific set of matches (indices into the match list, e.g. from confirm mode).
pub fn substitute_matches(
    line: &str,
    matches: &[MatchInfo],
    selected: &[usize],
) -> SubstitutedLine {
    let offsets = char_offsets(line);
    let mut chosen: Vec<usize> = selected
        .iter()
        .copied()
        .filter(|&index| index < matches.len())
        .collect();
    chosen.sort_unstable();
    chosen.dedup();
    let mut ordered: Vec<&MatchInfo> = chosen
        .into_iter()
        .filter_map(|index| matches.get(index))
        .collect();
    ordered.sort_by_key(|info| (info.start, info.end));

    let mut new_line = String::with_capacity(line.len());
    let mut ranges = Vec::new();
    let mut cursor_char = 0usize;
    let mut cursor_byte = 0usize;

    for info in ordered {
        if info.start > info.end || info.start < cursor_char {
            continue;
        }
        let Some(&start_byte) = offsets.get(info.start) else {
            continue;
        };
        let Some(&end_byte) = offsets.get(info.end) else {
            continue;
        };
        if start_byte < cursor_byte {
            continue;
        }
        new_line.push_str(&line[cursor_byte..start_byte]);
        new_line.push_str(&info.replacement);
        ranges.push((info.start, info.end));
        cursor_char = info.end;
        cursor_byte = end_byte;
    }
    new_line.push_str(&line[cursor_byte..]);
    SubstitutedLine { new_line, ranges }
}

/// Escape a literal string so it matches itself as a regex.
pub fn escape_literal(text: &str) -> String {
    regex::escape(text)
}

/// Build a whole-word search pattern for `*` / `#`.
pub fn word_pattern(word: &str) -> String {
    format!(r"\b{}\b", regex::escape(word))
}

/// Expand a Vim-style replacement string for one match. Exposed for the confirm flow.
pub fn expand_replacement(
    replacement: &str,
    whole_match: &str,
    captures: &[Option<String>],
) -> String {
    let mut output = String::with_capacity(replacement.len());
    let mut chars = replacement.chars();
    while let Some(ch) = chars.next() {
        if ch == '&' {
            output.push_str(whole_match);
        } else if ch == '\\' {
            match chars.next() {
                Some('&') => output.push('&'),
                Some('\\') => output.push('\\'),
                Some('0') => output.push_str(whole_match),
                Some(digit @ '1'..='9') => {
                    let index = (digit as u8 - b'1') as usize;
                    if let Some(group) = captures.get(index).and_then(|value| value.as_deref()) {
                        output.push_str(group);
                    }
                }
                Some('r') => output.push('\n'),
                Some('t') => output.push('\t'),
                Some('n') => output.push_str("\\n"),
                Some(other) => output.push(other),
                None => output.push('\\'),
            }
        } else {
            output.push(ch);
        }
    }
    output
}

/// Convert byte ranges in `line` to char ranges. Utility for callers.
pub fn byte_range_to_char_range(line: &str, range: Range<usize>) -> (usize, usize) {
    let start_byte = floor_char_boundary(line, range.start.min(line.len()));
    let end_byte = floor_char_boundary(line, range.end.min(line.len()));
    let start = line[..start_byte].chars().count();
    let end = line[..end_byte].chars().count();
    (start, end)
}

/// Translate the Vim compatibility subset into Rust `regex` syntax.
///
/// `\c` / `\C` are only recognized outside character classes; inside classes they are
/// preserved verbatim. Escaped backslashes are consumed as pairs so `\\<` stays a literal
/// `\<` rather than becoming a word boundary. Explicit `\c` / `\C` override ignorecase for
/// the whole pattern (the last one wins), matching Vim behavior more closely than positional
/// inline flags alone.
fn translate_pattern(raw: &str) -> (String, Option<bool>) {
    let mut translated = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    let mut in_class = false;
    let mut explicit_case = None;

    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.peek().copied() {
                Some('\\') => {
                    translated.push('\\');
                    translated.push('\\');
                    chars.next();
                }
                Some('<') if !in_class => {
                    translated.push_str(r"\b");
                    chars.next();
                }
                Some('>') if !in_class => {
                    translated.push_str(r"\b");
                    chars.next();
                }
                Some('c') if !in_class => {
                    translated.push_str("(?i)");
                    explicit_case = Some(true);
                    chars.next();
                }
                Some('C') if !in_class => {
                    translated.push_str("(?-i)");
                    explicit_case = Some(false);
                    chars.next();
                }
                Some(next) => {
                    translated.push('\\');
                    translated.push(next);
                    chars.next();
                }
                None => translated.push('\\'),
            },
            '[' if !in_class => {
                in_class = true;
                translated.push('[');
            }
            ']' if in_class => {
                in_class = false;
                translated.push(']');
            }
            other => translated.push(other),
        }
    }

    (translated, explicit_case)
}

fn char_offsets(line: &str) -> Vec<usize> {
    let mut offsets: Vec<usize> = line.char_indices().map(|(index, _)| index).collect();
    offsets.push(line.len());
    offsets
}

fn floor_char_boundary(line: &str, mut index: usize) -> usize {
    if index >= line.len() {
        return line.len();
    }
    while index > 0 && !line.is_char_boundary(index) {
        index -= 1;
    }
    index
}
