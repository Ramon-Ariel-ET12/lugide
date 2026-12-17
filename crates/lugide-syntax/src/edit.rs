use tree_sitter::InputEdit;

/// A text edit in Tree-sitter byte/position coordinates.
///
/// Rows are 0-based lines and columns are byte offsets from line start,
/// matching Tree-sitter's UTF-8 points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyntaxEdit {
    pub start_byte: usize,
    pub old_end_byte: usize,
    pub new_end_byte: usize,
    pub start_position: (usize, usize),
    pub old_end_position: (usize, usize),
    pub new_end_position: (usize, usize),
}

impl SyntaxEdit {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        start_byte: usize,
        old_end_byte: usize,
        new_end_byte: usize,
        start_position: (usize, usize),
        old_end_position: (usize, usize),
        new_end_position: (usize, usize),
    ) -> Self {
        Self {
            start_byte,
            old_end_byte,
            new_end_byte,
            start_position,
            old_end_position,
            new_end_position,
        }
    }

    /// Build an edit from byte offsets into `old_source` and replacement text.
    /// Offsets are clamped to the source length and UTF-8 char boundaries.
    pub fn from_text_change(
        old_source: &str,
        start_byte: usize,
        old_end_byte: usize,
        replacement: &str,
    ) -> Self {
        let start_byte = clamp_char_boundary(old_source, start_byte.min(old_source.len()));
        let mut end_byte = old_end_byte.min(old_source.len());
        if end_byte < start_byte {
            end_byte = start_byte;
        }
        let old_end_byte = clamp_char_boundary(old_source, end_byte);

        let start_position = point_at(old_source, start_byte);
        let old_end_position = point_at(old_source, old_end_byte);
        let new_end_position = advance_position(start_position, replacement);
        let new_end_byte = start_byte.saturating_add(replacement.len());

        Self {
            start_byte,
            old_end_byte,
            new_end_byte,
            start_position,
            old_end_position,
            new_end_position,
        }
    }

    pub fn from_byte_change(
        old_source: &str,
        start_byte: usize,
        old_end_byte: usize,
        replacement: &str,
    ) -> Self {
        Self::from_text_change(old_source, start_byte, old_end_byte, replacement)
    }

    pub fn to_input_edit(&self) -> InputEdit {
        InputEdit {
            start_byte: self.start_byte,
            old_end_byte: self.old_end_byte,
            new_end_byte: self.new_end_byte,
            start_position: tree_sitter::Point::new(self.start_position.0, self.start_position.1),
            old_end_position: tree_sitter::Point::new(
                self.old_end_position.0,
                self.old_end_position.1,
            ),
            new_end_position: tree_sitter::Point::new(
                self.new_end_position.0,
                self.new_end_position.1,
            ),
        }
    }

    pub fn input_edit(&self) -> InputEdit {
        self.to_input_edit()
    }
}

/// Compute the Tree-sitter `(row, byte_column)` for a byte offset.
pub fn point_at(source: &str, byte_offset: usize) -> (usize, usize) {
    let mut offset = byte_offset.min(source.len());
    while offset > 0 && !source.is_char_boundary(offset) {
        offset -= 1;
    }
    let prefix = &source[..offset];
    let row = prefix.bytes().filter(|&b| b == b'\n').count();
    let column = match prefix.rfind('\n') {
        Some(index) => offset - (index + 1),
        None => offset,
    };
    (row, column)
}

fn advance_position(start: (usize, usize), text: &str) -> (usize, usize) {
    let newlines = text.bytes().filter(|&b| b == b'\n').count();
    if newlines == 0 {
        (start.0, start.1 + text.len())
    } else {
        let last_newline = text.rfind('\n').unwrap_or(0);
        (
            start.0 + newlines,
            text.len().saturating_sub(last_newline + 1),
        )
    }
}

fn clamp_char_boundary(source: &str, mut byte: usize) -> usize {
    byte = byte.min(source.len());
    while byte > 0 && !source.is_char_boundary(byte) {
        byte -= 1;
    }
    byte
}

/// Replace a byte range in `source`, returning both new text and its matching
/// [`SyntaxEdit`]. Offsets are clamped exactly as in
/// [`SyntaxEdit::from_text_change`].
pub fn replace_range(
    source: &str,
    start_byte: usize,
    old_end_byte: usize,
    replacement: &str,
) -> (String, SyntaxEdit) {
    let edit = SyntaxEdit::from_text_change(source, start_byte, old_end_byte, replacement);
    let removed = edit.old_end_byte.saturating_sub(edit.start_byte);
    let mut new_source =
        String::with_capacity(source.len().saturating_sub(removed) + replacement.len());
    new_source.push_str(&source[..edit.start_byte]);
    new_source.push_str(replacement);
    new_source.push_str(&source[edit.old_end_byte..]);
    (new_source, edit)
}
