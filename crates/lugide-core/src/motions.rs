use crate::buffer::Buffer;
use crate::Cursor;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MotionKind {
    Exclusive,
    Inclusive,
    Linewise,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MotionResult {
    pub target: Cursor,
    pub kind: MotionKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MotionSpec {
    CharLeft,
    CharRight,
    LineDown,
    LineUp,
    LineStart,
    FirstNonBlank,
    LineEnd,
    WordForward { big: bool },
    WordBackward { big: bool },
    WordEnd { big: bool },
    FindChar { forward: bool, till: bool, ch: char },
    ParagraphForward,
    ParagraphBackward,
    GotoLine { line: usize },
    ScreenTop,
    ScreenMiddle,
    ScreenBottom,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OpRange {
    Chars {
        start: usize,
        end: usize,
    },
    Lines {
        start_line: usize,
        end_line: usize,
    },
    Block {
        start_line: usize,
        end_line: usize,
        start_col: usize,
        end_col: usize,
    },
}

fn is_space(c: char) -> bool {
    c.is_whitespace()
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Word,
    Punct,
    Space,
}

fn class(c: char, big: bool) -> CharClass {
    if is_space(c) {
        CharClass::Space
    } else if big || is_word_char(c) {
        CharClass::Word
    } else {
        CharClass::Punct
    }
}

pub(crate) fn first_nonblank(buffer: &Buffer, line: usize) -> usize {
    let chars = buffer.line_chars(line);
    for (i, c) in chars.iter().enumerate() {
        if !is_space(*c) {
            return i;
        }
    }
    0
}

fn clamp_line(buffer: &Buffer, line: usize) -> usize {
    line.min(buffer.line_count().saturating_sub(1))
}

/// Compute a motion endpoint without modifying the buffer.
pub(crate) fn compute_motion(
    buffer: &Buffer,
    cursor: Cursor,
    view_top: usize,
    view_height: usize,
    spec: &MotionSpec,
    count: usize,
) -> Option<MotionResult> {
    let count = count.max(1);
    let last_line = buffer.line_count().saturating_sub(1);
    let cursor = buffer.clamp_normal(cursor);
    match spec {
        MotionSpec::CharLeft => {
            let _line_chars = buffer.line_chars(cursor.line);
            let mut col = cursor.col;
            for _ in 0..count {
                if col > 0 {
                    col -= 1;
                    continue;
                }
                if cursor.line == 0 {
                    break;
                }
                let prev = cursor.line - 1;
                let prev_len = line_chars_len(buffer, prev);
                let prev_col = if prev_len == 0 { 0 } else { prev_len - 1 };
                // Motion h does not normally wrap lines in Vim? It stops at column 0.
                let _ = (prev, prev_col);
                break;
            }
            Some(MotionResult {
                target: Cursor {
                    line: cursor.line,
                    col,
                },
                kind: MotionKind::Exclusive,
            })
        }
        MotionSpec::CharRight => {
            let len = line_chars_len(buffer, cursor.line);
            let col = (cursor.col + count).min(if len == 0 { 0 } else { len - 1 });
            Some(MotionResult {
                target: Cursor {
                    line: cursor.line,
                    col,
                },
                kind: MotionKind::Exclusive,
            })
        }
        MotionSpec::LineDown => {
            let line = (cursor.line + count).min(last_line);
            let len = line_chars_len(buffer, line);
            let max_col = if len == 0 { 0 } else { len - 1 };
            Some(MotionResult {
                target: Cursor {
                    line,
                    col: cursor.col.min(max_col),
                },
                kind: MotionKind::Linewise,
            })
        }
        MotionSpec::LineUp => {
            let line = cursor.line.saturating_sub(count);
            let len = line_chars_len(buffer, line);
            let max_col = if len == 0 { 0 } else { len - 1 };
            Some(MotionResult {
                target: Cursor {
                    line,
                    col: cursor.col.min(max_col),
                },
                kind: MotionKind::Linewise,
            })
        }
        MotionSpec::LineStart => Some(MotionResult {
            target: Cursor {
                line: cursor.line,
                col: 0,
            },
            kind: MotionKind::Exclusive,
        }),
        MotionSpec::FirstNonBlank => {
            let col = first_nonblank(buffer, cursor.line);
            Some(MotionResult {
                target: Cursor {
                    line: cursor.line,
                    col,
                },
                kind: MotionKind::Exclusive,
            })
        }
        MotionSpec::LineEnd => {
            let line = clamp_line(buffer, cursor.line + count - 1);
            let len = line_chars_len(buffer, line);
            let col = len.saturating_sub(1);
            Some(MotionResult {
                target: Cursor { line, col },
                kind: MotionKind::Inclusive,
            })
        }
        MotionSpec::WordForward { big } => {
            let target = word_forward(buffer, cursor, count, *big)?;
            Some(MotionResult {
                target,
                kind: MotionKind::Exclusive,
            })
        }
        MotionSpec::WordBackward { big } => {
            let target = word_backward(buffer, cursor, count, *big)?;
            Some(MotionResult {
                target,
                kind: MotionKind::Exclusive,
            })
        }
        MotionSpec::WordEnd { big } => {
            let target = word_end(buffer, cursor, count, *big)?;
            Some(MotionResult {
                target,
                kind: MotionKind::Inclusive,
            })
        }
        MotionSpec::FindChar { forward, till, ch } => {
            let target = find_char(buffer, cursor, *forward, *till, *ch, count)?;
            let kind = if *forward {
                MotionKind::Inclusive
            } else {
                MotionKind::Exclusive
            };
            Some(MotionResult { target, kind })
        }
        MotionSpec::ParagraphForward => {
            let end_line = buffer.line_count().saturating_sub(1);
            let mut target_line = None;
            for line in cursor.line + 1..buffer.line_count() {
                if buffer.line(line).is_some_and(|l| l.trim().is_empty()) {
                    target_line = Some(line);
                    break;
                }
            }
            let target = if let Some(line) = target_line {
                Cursor { line, col: 0 }
            } else {
                let len = line_chars_len(buffer, end_line);
                Cursor {
                    line: end_line,
                    col: len,
                }
            };
            Some(MotionResult {
                target,
                kind: MotionKind::Exclusive,
            })
        }
        MotionSpec::ParagraphBackward => {
            let mut target_line = None;
            for line in (0..cursor.line).rev() {
                if buffer.line(line).is_some_and(|l| l.trim().is_empty()) {
                    target_line = Some(line);
                    break;
                }
            }
            let target = if let Some(line) = target_line {
                Cursor { line, col: 0 }
            } else {
                Cursor { line: 0, col: 0 }
            };
            Some(MotionResult {
                target,
                kind: MotionKind::Exclusive,
            })
        }
        MotionSpec::GotoLine { line } => {
            let line = clamp_line(buffer, *line);
            let col = first_nonblank(buffer, line);
            Some(MotionResult {
                target: Cursor { line, col },
                kind: MotionKind::Linewise,
            })
        }
        MotionSpec::ScreenTop => {
            let line = clamp_line(buffer, view_top + count - 1);
            let col = first_nonblank(buffer, line);
            Some(MotionResult {
                target: Cursor { line, col },
                kind: MotionKind::Linewise,
            })
        }
        MotionSpec::ScreenMiddle => {
            let line = clamp_line(buffer, view_top + (view_height / 2));
            let col = first_nonblank(buffer, line);
            Some(MotionResult {
                target: Cursor { line, col },
                kind: MotionKind::Linewise,
            })
        }
        MotionSpec::ScreenBottom => {
            let last_visible = view_top + view_height.saturating_sub(count.max(1));
            let line = clamp_line(buffer, last_visible);
            let col = first_nonblank(buffer, line);
            Some(MotionResult {
                target: Cursor { line, col },
                kind: MotionKind::Linewise,
            })
        }
    }
}

fn line_chars_len(buffer: &Buffer, line: usize) -> usize {
    buffer.line_len(line)
}

fn word_forward(buffer: &Buffer, cursor: Cursor, count: usize, big: bool) -> Option<Cursor> {
    let mut line = cursor.line;
    let mut col = cursor.col;
    let last_line = buffer.line_count().saturating_sub(1);
    for _ in 0..count {
        let mut found = None;
        let mut l = line;
        let mut c = col;
        // Move at least one char beyond current position.
        let chars = buffer.line_chars(l);
        let mut progressed = false;
        if c < chars.len() && !is_space(chars[c]) {
            let start_cls = class(chars[c], big);
            while c < chars.len() && !is_space(chars[c]) && class(chars[c], big) == start_cls {
                c += 1;
                progressed = true;
            }
        }
        // Skip whitespace, crossing lines and empty lines.
        loop {
            let chars = buffer.line_chars(l);
            while c < chars.len() && is_space(chars[c]) {
                c += 1;
                progressed = true;
            }
            if c < chars.len() {
                found = Some(Cursor { line: l, col: c });
                break;
            }
            if l >= last_line {
                break;
            }
            l += 1;
            c = 0;
            progressed = true;
        }
        if let Some(target) = found {
            line = target.line;
            col = target.col;
        } else {
            let len = buffer.line_len(last_line);
            let _ = progressed;
            return Some(Cursor {
                line: last_line,
                col: len,
            });
        }
    }
    Some(Cursor { line, col })
}

fn word_backward(buffer: &Buffer, cursor: Cursor, count: usize, big: bool) -> Option<Cursor> {
    let mut pos = cursor;
    for _ in 0..count {
        let mut line = pos.line;
        let mut col = pos.col;
        // Move one character backwards.
        if col > 0 {
            col -= 1;
        } else if line > 0 {
            line -= 1;
            let len = buffer.line_len(line);
            if len == 0 {
                col = 0;
            } else {
                col = len - 1;
            }
        } else {
            return None;
        }
        // Skip whitespace backwards across lines.
        loop {
            let chars = buffer.line_chars(line);
            if chars.is_empty() {
                if line == 0 {
                    return None;
                }
                line -= 1;
                let len = buffer.line_len(line);
                col = len.saturating_sub(1);
                continue;
            }
            if col >= chars.len() {
                col = chars.len() - 1;
            }
            if is_space(chars[col]) {
                if col > 0 {
                    col -= 1;
                    continue;
                }
                if line == 0 {
                    return None;
                }
                line -= 1;
                let len = buffer.line_len(line);
                col = len.saturating_sub(1);
                continue;
            }
            break;
        }
        // Move to the start of this word/WORD class run.
        let chars = buffer.line_chars(line);
        let cls = class(chars[col], big);
        while col > 0 && !is_space(chars[col - 1]) && class(chars[col - 1], big) == cls {
            col -= 1;
        }
        pos = Cursor { line, col };
    }
    Some(pos)
}

fn word_end(buffer: &Buffer, cursor: Cursor, count: usize, big: bool) -> Option<Cursor> {
    let mut pos = cursor;
    for _ in 0..count {
        let mut line = pos.line;
        let mut col = pos.col + 1;
        loop {
            let chars = buffer.line_chars(line);
            while col < chars.len() && is_space(chars[col]) {
                col += 1;
            }
            if col < chars.len() {
                break;
            }
            if line + 1 >= buffer.line_count() {
                return None;
            }
            line += 1;
            col = 0;
        }
        let chars = buffer.line_chars(line);
        let cls = class(chars[col], big);
        let mut end = col;
        while end + 1 < chars.len()
            && !is_space(chars[end + 1])
            && class(chars[end + 1], big) == cls
        {
            end += 1;
        }
        pos = Cursor { line, col: end };
    }
    Some(pos)
}

fn find_char(
    buffer: &Buffer,
    cursor: Cursor,
    forward: bool,
    till: bool,
    ch: char,
    count: usize,
) -> Option<Cursor> {
    let chars = buffer.line_chars(cursor.line);
    if chars.is_empty() {
        return None;
    }
    let mut remaining = count.max(1);
    if forward {
        let mut i = cursor.col + 1;
        while i < chars.len() {
            if chars[i] == ch {
                remaining -= 1;
                if remaining == 0 {
                    let target = if till { i.saturating_sub(1) } else { i };
                    if till && i == 0 {
                        return None;
                    }
                    return Some(Cursor {
                        line: cursor.line,
                        col: target,
                    });
                }
            }
            i += 1;
        }
    } else {
        if cursor.col == 0 {
            return None;
        }
        let mut i = cursor.col - 1;
        loop {
            if chars[i] == ch {
                remaining -= 1;
                if remaining == 0 {
                    let target = if till {
                        if i + 1 >= chars.len() {
                            return None;
                        }
                        i + 1
                    } else {
                        i
                    };
                    return Some(Cursor {
                        line: cursor.line,
                        col: target,
                    });
                }
            }
            if i == 0 {
                break;
            }
            i -= 1;
        }
    }
    None
}

/// Convert a motion result into an operator range, applying Vim exclusive rules.
pub(crate) fn op_range_from_motion(
    buffer: &Buffer,
    start: Cursor,
    motion: &MotionResult,
    paragraph: bool,
) -> Option<OpRange> {
    let start = buffer.clamp_normal(start);
    match motion.kind {
        MotionKind::Linewise => {
            let sl = start.line.min(motion.target.line);
            let el = start
                .line
                .max(motion.target.line)
                .min(buffer.line_count().saturating_sub(1));
            Some(OpRange::Lines {
                start_line: sl,
                end_line: el,
            })
        }
        MotionKind::Exclusive | MotionKind::Inclusive => {
            let mut target = motion.target;
            if motion.kind == MotionKind::Exclusive
                && target.col == 0
                && target.line > start.line
                && target.line < buffer.line_count()
            {
                let prev_line = target.line - 1;
                target = Cursor {
                    line: prev_line,
                    col: buffer.line_len(prev_line),
                };
            }
            if paragraph
                && motion.kind == MotionKind::Exclusive
                && start.col <= first_nonblank(buffer, start.line)
                && motion.target.col == 0
                && motion.target.line > start.line
            {
                let end_line = motion.target.line.saturating_sub(1);
                return Some(OpRange::Lines {
                    start_line: start.line,
                    end_line,
                });
            }
            if paragraph
                && motion.kind == MotionKind::Exclusive
                && start.col <= first_nonblank(buffer, start.line)
                && motion.target.col == 0
                && motion.target.line < start.line
            {
                return Some(OpRange::Lines {
                    start_line: motion.target.line,
                    end_line: start.line,
                });
            }
            let start_off = buffer.char_offset(start.line, start.col);
            let target_off = buffer.char_offset(target.line, target.col);
            let range = match motion.kind {
                MotionKind::Exclusive => {
                    if target_off >= start_off {
                        OpRange::Chars {
                            start: start_off,
                            end: target_off,
                        }
                    } else {
                        OpRange::Chars {
                            start: target_off,
                            end: start_off,
                        }
                    }
                }
                MotionKind::Inclusive => {
                    if target_off >= start_off {
                        let end = inclusive_end_offset(buffer, target);
                        OpRange::Chars {
                            start: start_off,
                            end,
                        }
                    } else {
                        let end = inclusive_end_offset(buffer, start);
                        OpRange::Chars {
                            start: target_off,
                            end,
                        }
                    }
                }
                _ => unreachable!(),
            };
            if let OpRange::Chars { start, end } = &range {
                if start == end {
                    return None;
                }
            }
            Some(range)
        }
    }
}

fn inclusive_end_offset(buffer: &Buffer, pos: Cursor) -> usize {
    let line_len = buffer.line_len(pos.line);
    let offset = buffer.char_offset(pos.line, pos.col);
    if pos.col >= line_len {
        offset
    } else {
        offset + 1
    }
}

/// Word (or whitespace run) under cursor for `*` / `#`.
pub(crate) fn word_under_cursor(buffer: &Buffer, cursor: Cursor) -> Option<String> {
    let chars = buffer.line_chars(cursor.line);
    if chars.is_empty() {
        return None;
    }
    let col = cursor.col.min(chars.len().saturating_sub(1));
    if is_space(chars[col]) {
        return None;
    }
    let cls = class(chars[col], false);
    let mut start = col;
    while start > 0 && class(chars[start - 1], false) == cls && !is_space(chars[start - 1]) {
        start -= 1;
    }
    let mut end = col + 1;
    while end < chars.len() && class(chars[end], false) == cls && !is_space(chars[end]) {
        end += 1;
    }
    Some(chars[start..end].iter().collect())
}

pub(crate) fn find_text_object(
    buffer: &Buffer,
    cursor: Cursor,
    around: bool,
    object: char,
    count: usize,
) -> Option<OpRange> {
    let count = count.max(1);
    match object {
        'w' => text_object_word(buffer, cursor, around, count),
        '"' | '\'' | '`' => text_object_quote(buffer, cursor, around, object),
        '(' | ')' | 'b' => text_object_pair(buffer, cursor, around, '(', ')', count),
        '[' | ']' => text_object_pair(buffer, cursor, around, '[', ']', count),
        '{' | '}' | 'B' => text_object_pair(buffer, cursor, around, '{', '}', count),
        '<' | '>' => text_object_pair(buffer, cursor, around, '<', '>', count),
        _ => None,
    }
}

fn text_object_word(
    buffer: &Buffer,
    cursor: Cursor,
    around: bool,
    count: usize,
) -> Option<OpRange> {
    let chars = buffer.line_chars(cursor.line);
    if chars.is_empty() {
        return None;
    }
    let col = cursor.col.min(chars.len() - 1);
    let space_start = is_space(chars[col]);
    let cls = class(chars[col], false);
    let mut start = col;
    let mut end = col + 1;
    if space_start {
        while start > 0 && is_space(chars[start - 1]) {
            start -= 1;
        }
        while end < chars.len() && is_space(chars[end]) {
            end += 1;
        }
    } else {
        while start > 0 && !is_space(chars[start - 1]) && class(chars[start - 1], false) == cls {
            start -= 1;
        }
        while end < chars.len() && !is_space(chars[end]) && class(chars[end], false) == cls {
            end += 1;
        }
    }
    // Extend for count (words on the same line).
    let mut remaining = count.saturating_sub(1);
    while remaining > 0 {
        if end >= chars.len() {
            break;
        }
        while end < chars.len() && is_space(chars[end]) {
            end += 1;
        }
        if end >= chars.len() {
            break;
        }
        let c = class(chars[end], false);
        while end < chars.len() && !is_space(chars[end]) && class(chars[end], false) == c {
            end += 1;
        }
        remaining -= 1;
    }
    let mut range_start = start;
    let mut range_end = end;
    if around {
        if space_start {
            // Include the following word (if any) with whitespace.
            while range_end < chars.len() && is_space(chars[range_end]) {
                range_end += 1;
            }
            if range_end < chars.len() {
                let c = class(chars[range_end], false);
                while range_end < chars.len()
                    && !is_space(chars[range_end])
                    && class(chars[range_end], false) == c
                {
                    range_end += 1;
                }
            }
        } else {
            let mut trailing = range_end;
            while trailing < chars.len() && is_space(chars[trailing]) {
                trailing += 1;
            }
            if trailing > range_end {
                range_end = trailing;
            } else {
                while range_start > 0 && is_space(chars[range_start - 1]) {
                    range_start -= 1;
                }
            }
        }
    }
    let start_off = buffer.char_offset(cursor.line, range_start);
    let end_off = buffer.char_offset(cursor.line, range_end);
    Some(OpRange::Chars {
        start: start_off,
        end: end_off,
    })
}

fn text_object_quote(
    buffer: &Buffer,
    cursor: Cursor,
    around: bool,
    quote: char,
) -> Option<OpRange> {
    let chars = buffer.line_chars(cursor.line);
    if chars.is_empty() {
        return None;
    }
    let col = cursor.col.min(chars.len() - 1);
    // Find candidate pairs on the line.
    let mut positions: Vec<usize> = Vec::new();
    for (i, c) in chars.iter().enumerate() {
        if *c == quote {
            positions.push(i);
        }
    }
    if positions.len() < 2 {
        return None;
    }
    let mut pair = None;
    let mut i = 0;
    while i + 1 < positions.len() {
        let open = positions[i];
        let close = positions[i + 1];
        if col >= open && col <= close {
            pair = Some((open, close));
            break;
        }
        i += 2;
    }
    if pair.is_none() {
        // Fallback: nearest pair surrounding or after cursor.
        for j in 0..positions.len() / 2 {
            let open = positions[j * 2];
            let close = positions[j * 2 + 1];
            if col <= close {
                pair = Some((open, close));
                break;
            }
        }
    }
    let (open, close) = pair?;
    let (start, end) = if around {
        (open, close + 1)
    } else {
        (open + 1, close)
    };
    if start >= end && !around {
        return None;
    }
    let start_off = buffer.char_offset(cursor.line, start);
    let end_off = buffer.char_offset(cursor.line, end);
    Some(OpRange::Chars {
        start: start_off,
        end: end_off,
    })
}

fn text_object_pair(
    buffer: &Buffer,
    cursor: Cursor,
    around: bool,
    open: char,
    close: char,
    count: usize,
) -> Option<OpRange> {
    buffer.line(cursor.line)?;
    let total_len = buffer.char_len();
    if total_len == 0 {
        return None;
    }
    let cursor_off = buffer.char_offset(cursor.line, cursor.col);
    // Find open bracket at or before cursor (including cursor position).
    let mut depth = 0usize;
    let mut open_pos = None;
    let mut idx = cursor_off.min(total_len - 1);
    loop {
        let c = buffer.char_at(idx)?;
        if c == close && idx != cursor_off {
            depth += 1;
        } else if c == open {
            if depth == 0 {
                open_pos = Some(idx);
                break;
            }
            depth -= 1;
        }
        if idx == 0 {
            break;
        }
        idx -= 1;
    }
    let mut open_pos = open_pos?;
    // Optionally expand for count > 1.
    let mut level = count.max(1);
    while level > 1 {
        // Find another enclosing open before open_pos.
        let mut d = 1usize;
        let mut j = open_pos;
        let mut found = None;
        while j > 0 {
            j -= 1;
            let c = buffer.char_at(j)?;
            if c == close {
                d += 1;
            } else if c == open {
                d -= 1;
                if d == 0 {
                    found = Some(j);
                    break;
                }
            }
        }
        open_pos = found?;
        level -= 1;
    }
    // Find matching close.
    let mut depth = 0usize;
    let mut close_pos = None;
    let mut j = open_pos;
    while j < total_len {
        let c = buffer.char_at(j)?;
        if c == open {
            depth += 1;
        } else if c == close {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                close_pos = Some(j);
                break;
            }
        }
        j += 1;
    }
    let close_pos = close_pos?;
    let (start_off, end_off) = if around {
        (open_pos, close_pos + 1)
    } else {
        (open_pos + 1, close_pos)
    };
    if start_off >= end_off && !around {
        return None;
    }
    Some(OpRange::Chars {
        start: start_off,
        end: end_off,
    })
}
