use crate::error::FsError;
use crate::model::{DirEntry, EntryKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineMarker {
    File,
    Directory,
    Symlink,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedLine {
    /// Unescaped relative name without the type marker.
    pub name: String,
    pub marker: LineMarker,
    /// Exact edited line after stripping a trailing CR.
    pub raw: String,
}

/// Render the line for one directory entry (without a newline).
pub(crate) fn render_entry_line(entry: &DirEntry) -> String {
    let mut line = escape_name(&entry.name);
    match entry.kind {
        EntryKind::Directory => line.push('/'),
        EntryKind::Symlink { .. } => line.push('@'),
        EntryKind::File => {}
    }
    line
}

/// Escape a name so it round-trips through a single rendered line.
pub(crate) fn escape_name(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut escaped = String::with_capacity(name.len());
    for ch in chars.iter().copied() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            '@' => escaped.push_str("\\@"),
            other => escaped.push(other),
        }
    }
    escaped
}

/// Parse edited text into non-empty logical lines.
pub(crate) fn parse_edited_lines(text: &str) -> Result<Vec<ParsedLine>, FsError> {
    let mut lines = Vec::new();
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.is_empty() {
            continue;
        }
        lines.push(parse_line(line)?);
    }
    Ok(lines)
}

fn parse_line(line: &str) -> Result<ParsedLine, FsError> {
    let (stem, marker) = if let Some(stem) = line.strip_suffix('/') {
        (stem, LineMarker::Directory)
    } else if ends_with_unescaped_at(line) {
        (&line[..line.len() - 1], LineMarker::Symlink)
    } else {
        (line, LineMarker::File)
    };

    let name = unescape_name(stem, line)?;
    Ok(ParsedLine {
        name,
        marker,
        raw: line.to_string(),
    })
}

fn ends_with_unescaped_at(line: &str) -> bool {
    let bytes = line.as_bytes();
    if bytes.last() != Some(&b'@') {
        return false;
    }
    let mut backslashes = 0usize;
    for byte in bytes[..bytes.len() - 1].iter().rev() {
        if *byte == b'\\' {
            backslashes += 1;
        } else {
            break;
        }
    }
    backslashes.is_multiple_of(2)
}

fn unescape_name(stem: &str, full_line: &str) -> Result<String, FsError> {
    let mut chars = stem.chars();
    let mut decoded = String::with_capacity(stem.len());
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            decoded.push(ch);
            continue;
        }
        match chars.next() {
            Some('\\') => decoded.push('\\'),
            Some('n') => decoded.push('\n'),
            Some('r') => decoded.push('\r'),
            Some('t') => decoded.push('\t'),
            Some('@') => decoded.push('@'),
            Some(other) => {
                return Err(FsError::InvalidName {
                    name: full_line.to_string(),
                    reason: format!("unsupported escape sequence \\{other}"),
                });
            }
            None => {
                return Err(FsError::InvalidName {
                    name: full_line.to_string(),
                    reason: "dangling backslash escape".to_string(),
                });
            }
        }
    }
    Ok(decoded)
}
