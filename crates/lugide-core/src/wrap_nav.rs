//! Wrapping-aware visual-line navigation helpers.
//!
//! All cell calculations use Unicode display width and expand tabs using the
//! effective `tabstop`, matching the TUI renderer. Character columns are
//! Unicode scalar indices (not bytes).

use unicode_width::UnicodeWidthChar;

pub(crate) fn char_display_width(ch: char, cell_x: usize, tabstop: usize) -> usize {
    let ts = tabstop.max(1);
    if ch == '\t' {
        ts - (cell_x % ts)
    } else {
        UnicodeWidthChar::width(ch).unwrap_or(0)
    }
}

/// Number of visual rows occupied by a logical line.
pub(crate) fn line_visual_rows(line: &str, wrap_width: usize, tabstop: usize) -> usize {
    if wrap_width == 0 {
        return 1;
    }
    let mut rows = 1usize;
    let mut cell_x = 0usize;
    for ch in line.chars() {
        if ch == '\t' {
            let cells = char_display_width(ch, cell_x, tabstop);
            for _ in 0..cells {
                if cell_x >= wrap_width {
                    rows += 1;
                    cell_x = 0;
                }
                cell_x += 1;
            }
        } else {
            let width = char_display_width(ch, cell_x, tabstop);
            if width == 0 {
                continue;
            }
            if cell_x + width > wrap_width && cell_x > 0 {
                rows += 1;
                cell_x = 0;
            }
            if width > wrap_width {
                // Extremely narrow pane: keep the grapheme on its own row.
                rows += 1;
                cell_x = width.min(wrap_width);
            } else {
                cell_x += width;
            }
        }
    }
    rows
}

/// Visual `(row, cell_x)` of a character-column cursor within one logical line.
pub(crate) fn cursor_cell(
    line: &str,
    col: usize,
    wrap_width: usize,
    tabstop: usize,
) -> (usize, usize) {
    let mut row = 0usize;
    let mut cell_x = 0usize;
    if wrap_width == 0 {
        return (0, 0);
    }
    for (char_idx, ch) in line.chars().enumerate() {
        if char_idx >= col {
            break;
        }
        if ch == '\t' {
            let cells = char_display_width(ch, cell_x, tabstop);
            for _ in 0..cells {
                if cell_x >= wrap_width {
                    row += 1;
                    cell_x = 0;
                }
                cell_x += 1;
            }
        } else {
            let width = char_display_width(ch, cell_x, tabstop);
            if width > 0 {
                if cell_x + width > wrap_width && cell_x > 0 {
                    row += 1;
                    cell_x = 0;
                }
                cell_x += width;
            }
        }
    }
    if cell_x >= wrap_width && wrap_width > 0 {
        // Cursor at end of a full row: place it on the next visual row cell 0.
        row += 1;
        cell_x = 0;
    }
    (row, cell_x)
}

/// Convert a visual row/cell target within a logical line to a character column.
pub(crate) fn cell_to_col(
    line: &str,
    target_row: usize,
    target_cell: usize,
    wrap_width: usize,
    tabstop: usize,
    insert: bool,
) -> usize {
    if wrap_width == 0 {
        return 0;
    }
    let chars: Vec<char> = line.chars().collect();
    if chars.is_empty() {
        return 0;
    }
    let mut row = 0usize;
    let mut cell_x = 0usize;
    let mut best_on_row: Option<usize> = None;
    let mut best_before: Option<usize> = None;
    for (idx, ch) in chars.iter().enumerate() {
        if ch == &'\t' {
            let cells = char_display_width(*ch, cell_x, tabstop);
            let start_row = row;
            let mut end_row = row;
            let mut end_cell = cell_x;
            for _ in 0..cells {
                if end_cell >= wrap_width {
                    end_row += 1;
                    end_cell = 0;
                }
                end_cell += 1;
            }
            if start_row == target_row && cell_x <= target_cell && target_cell < cell_x + cells {
                return idx;
            }
            if start_row <= target_row && target_row <= end_row {
                best_on_row = Some(idx);
            }
            row = end_row;
            cell_x = end_cell;
        } else {
            let width = char_display_width(*ch, cell_x, tabstop);
            if width > 0 && cell_x + width > wrap_width && cell_x > 0 {
                row += 1;
                cell_x = 0;
            }
            let start_row = row;
            let start_cell = cell_x;
            if start_row == target_row {
                if start_cell >= target_cell && best_before.is_none() {
                    best_before = Some(idx);
                }
                best_on_row = Some(idx);
                if start_cell <= target_cell && target_cell < start_cell + width {
                    return idx;
                }
            }
            cell_x += width;
            if cell_x >= wrap_width && cell_x > 0 {
                // The next character begins on the next visual row.
                if start_row == target_row && target_cell >= wrap_width {
                    return idx;
                }
            }
        }
    }
    if insert {
        if row == target_row || (row + 1 == target_row && cell_x >= wrap_width) {
            return chars.len();
        }
        if let Some(idx) = best_on_row.or(best_before) {
            return idx;
        }
        return chars.len();
    }
    // Normal mode: prefer the character at/after the target cell on the row,
    // otherwise the last character on that row, otherwise clamp to line end.
    if let Some(idx) = best_before.or(best_on_row) {
        return idx;
    }
    chars.len().saturating_sub(1)
}

/// Move by visual display rows across the whole buffer, preserving a desired
/// screen column. Returns `(line, col, desired_screen_col)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn move_vertical(
    lines: &[String],
    line: usize,
    col: usize,
    delta_rows: isize,
    desired_x: Option<usize>,
    wrap_width: usize,
    tabstop: usize,
    insert: bool,
) -> (usize, usize, usize) {
    if lines.is_empty() {
        return (0, 0, 0);
    }
    let line = line.min(lines.len() - 1);
    let (cur_row, cur_x) = cursor_cell(&lines[line], col, wrap_width, tabstop);
    let desired_x = desired_x.unwrap_or(cur_x);
    let mut current_abs = cur_row;
    for (idx, text) in lines.iter().enumerate() {
        if idx >= line {
            break;
        }
        current_abs += line_visual_rows(text, wrap_width, tabstop);
    }
    let total_rows: usize = lines
        .iter()
        .map(|text| line_visual_rows(text, wrap_width, tabstop))
        .sum();
    let target_abs = if delta_rows >= 0 {
        current_abs
            .saturating_add(delta_rows as usize)
            .min(total_rows.saturating_sub(1))
    } else {
        current_abs.saturating_sub(delta_rows.unsigned_abs())
    };
    let mut remaining = target_abs;
    for (idx, text) in lines.iter().enumerate() {
        let rows = line_visual_rows(text, wrap_width, tabstop);
        if remaining < rows {
            let col = cell_to_col(text, remaining, desired_x, wrap_width, tabstop, insert);
            return (idx, col, desired_x);
        }
        remaining -= rows;
    }
    let last = lines.len() - 1;
    let last_col = cell_to_col(
        &lines[last],
        line_visual_rows(&lines[last], wrap_width, tabstop).saturating_sub(1),
        desired_x,
        wrap_width,
        tabstop,
        insert,
    );
    (last, last_col, desired_x)
}

/// Compute a `top_line` that keeps the cursor visible with wrapping and
/// `scrolloff` measured in visual rows.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn ensure_visible_top(
    lines: &[String],
    current_top: usize,
    cursor_line: usize,
    cursor_col: usize,
    wrap_width: usize,
    view_height: usize,
    tabstop: usize,
    wrap: bool,
    scrolloff: usize,
) -> usize {
    if lines.is_empty() {
        return 0;
    }
    let view_height = view_height.max(1);
    let last_line = lines.len() - 1;
    let cursor_line = cursor_line.min(last_line);
    if !wrap {
        let so = scrolloff.min(view_height.saturating_sub(1) / 2);
        let mut top = current_top.min(last_line);
        if cursor_line < top + so {
            top = cursor_line.saturating_sub(so);
        }
        if cursor_line + so >= top + view_height {
            top = (cursor_line + so + 1).saturating_sub(view_height);
        }
        if top.min(last_line).saturating_add(view_height) > lines.len()
            && lines.len() >= view_height
        {
            top = top.min(lines.len().saturating_sub(view_height));
        }
        return top.min(last_line);
    }
    let (cursor_subrow, _) = cursor_cell(&lines[cursor_line], cursor_col, wrap_width, tabstop);
    let mut top = current_top.min(cursor_line);
    loop {
        let mut used_before = 0usize;
        for text in lines.iter().take(cursor_line).skip(top) {
            used_before += line_visual_rows(text, wrap_width, tabstop);
        }
        let cursor_row = used_before + cursor_subrow;
        if cursor_row >= view_height {
            if top >= cursor_line {
                break;
            }
            top += 1;
            continue;
        }
        if cursor_row < scrolloff.min(view_height.saturating_sub(1) / 2) && top > 0 {
            // Move top up one logical line to provide scrolloff context.
            top -= 1;
            continue;
        }
        break;
    }
    // When the cursor is below the viewport, advance top until it fits.
    while top < cursor_line {
        let mut used = 0usize;
        for text in lines.iter().take(cursor_line).skip(top) {
            used += line_visual_rows(text, wrap_width, tabstop);
        }
        if used + cursor_subrow < view_height {
            break;
        }
        top += 1;
    }
    top.min(last_line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_long_lines_and_wide_unicode() {
        let line = "abcdefghij"; // 10 cells
        assert_eq!(line_visual_rows(line, 4, 4), 3);
        assert_eq!(cursor_cell(line, 4, 4, 4), (1, 0));
        assert_eq!(cell_to_col(line, 1, 0, 4, 4, false), 4);
        // CJK wide characters: each takes two cells.
        let wide = "你好世界";
        assert_eq!(line_visual_rows(wide, 4, 4), 2);
        assert_eq!(cursor_cell(wide, 2, 4, 4), (1, 0));
        assert_eq!(cell_to_col(wide, 1, 0, 4, 4, false), 2);
    }

    #[test]
    fn vertical_movement_preserves_screen_column_across_wrapped_lines() {
        let lines = vec![
            "0123456789".to_string(),
            "abcdefghijklmnopqrst".to_string(),
            "xy".to_string(),
        ];
        // From visual row 0 at screen col 3, moving down stays on the same
        // logical line's second wrapped visual row (col 8).
        let (l, c, x) = move_vertical(&lines, 0, 3, 1, None, 5, 4, false);
        assert_eq!((l, c, x), (0, 8, 3));
        // Moving down again goes to line 1's first visual row at screen col 3.
        let (l, c, x) = move_vertical(&lines, 0, 8, 1, Some(3), 5, 4, false);
        assert_eq!((l, c, x), (1, 3, 3));
        // Moving down again goes to line 1's second visual row.
        let (l, c, _x) = move_vertical(&lines, 1, 3, 1, Some(3), 5, 4, false);
        assert_eq!((l, c), (1, 8));
        // Moving down again advances to line 1's third visual row.
        let (l, c, x) = move_vertical(&lines, 1, 8, 1, Some(3), 5, 4, false);
        assert_eq!((l, c, x), (1, 13, 3));
        // Continuing down advances to line 1's fourth visual row.
        let (l, c, x) = move_vertical(&lines, 1, 13, 1, Some(3), 5, 4, false);
        assert_eq!((l, c, x), (1, 18, 3));
        // Another down reaches line 2 and clamps to its last character.
        let (l, c, x) = move_vertical(&lines, 1, 18, 1, Some(3), 5, 4, false);
        assert_eq!((l, c, x), (2, 1, 3));
    }

    #[test]
    fn tabs_expand_to_tabstop_stops() {
        let line = "\tx";
        // 4-wide tab then x on the second visual row in a width-4 view.
        assert_eq!(line_visual_rows(line, 4, 4), 2);
        assert_eq!(cursor_cell(line, 1, 4, 4), (1, 0));
        assert_eq!(cell_to_col(line, 0, 2, 4, 4, false), 0);
    }

    #[test]
    fn ensure_visible_top_handles_wrapped_cursor_and_resize() {
        let lines = vec!["abcdefghijklmnopqrst".to_string(); 5];
        let top = ensure_visible_top(&lines, 0, 2, 15, 5, 6, 4, true, 0);
        assert!(top <= 2);
        let mut used = 0;
        for text in lines.iter().take(2).skip(top) {
            used += line_visual_rows(text, 5, 4);
        }
        assert!(used + cursor_cell(&lines[2], 15, 5, 4).0 < 6);
    }
}
