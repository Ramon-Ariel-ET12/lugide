use crate::{Overlay, PlacementSpec};
use lugide_config::Options;
use lugide_core::{
    Buffer, BufferId, Cursor, Editor, MessageLevel, Mode, VisualKind, VisualSelection, WindowRect,
};
use lugide_terminal::{TermCell, TermColor, TerminalManager, TerminalSnapshot};
use ratatui::buffer::Buffer as RenderBuffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::Frame;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub(crate) struct RenderOutput {
    pub cursor: Option<(u16, u16)>,
    pub placements: Vec<PlacementSpec>,
}

pub(crate) fn content_height(rect_height: u16) -> u16 {
    if rect_height >= 2 {
        rect_height - 1
    } else {
        1
    }
}

pub(crate) fn render_frame(
    frame: &mut Frame<'_>,
    editor: &Editor,
    terminals: &TerminalManager,
    overlay: Option<&Overlay>,
    rects: &[WindowRect],
    cell_px: Option<(u32, u32)>,
    graphics_any: bool,
) -> RenderOutput {
    let area = frame.area();
    if area.width == 0 || area.height == 0 {
        return RenderOutput {
            cursor: None,
            placements: Vec::new(),
        };
    }
    let (cursor, placements) = {
        let buf = frame.buffer_mut();
        if let Some(ov) = overlay {
            render_overlay(buf, area, ov);
            (None, Vec::new())
        } else {
            render_editor(buf, area, editor, terminals, rects, cell_px, graphics_any)
        }
    };
    let max_x = area.right().saturating_sub(1);
    let max_y = area.bottom().saturating_sub(1);
    let cursor = cursor.map(|(x, y)| (x.min(max_x).max(area.x), y.min(max_y).max(area.y)));
    if let Some((x, y)) = cursor {
        frame.set_cursor_position((x, y));
    }
    RenderOutput { cursor, placements }
}

pub(crate) fn nudge_wrap_scroll(editor: &mut Editor, rects: &[WindowRect]) {
    for r in rects {
        let content_w = r.width as usize;
        let content_h = content_height(r.height) as usize;
        if content_w == 0 || content_h == 0 {
            continue;
        }
        let opts = editor.effective_options(r.window);
        if !opts.wrap {
            continue;
        }
        let tabstop = opts.tabstop.max(1);
        let mut target_line: Option<usize> = None;
        {
            if let Some(win) = editor.window(r.window) {
                let cursor = win.cursor();
                let top = win.top_line();
                let buffer_id = win.buffer_id();
                if let Some(buffer) = editor.buffer(buffer_id) {
                    if buffer.terminal_id().is_none() {
                        let line_count = buffer.line_count();
                        if line_count > 0 && cursor.line < line_count && cursor.line >= top {
                            let mut visual_row = 0usize;
                            let mut overflow = false;
                            for idx in top..cursor.line {
                                let line = buffer.line(idx).unwrap_or_default();
                                visual_row = visual_row
                                    .saturating_add(line_visual_rows(&line, content_w, tabstop));
                                if visual_row >= content_h {
                                    overflow = true;
                                    break;
                                }
                            }
                            let need = if overflow {
                                true
                            } else {
                                let line = buffer.line(cursor.line).unwrap_or_default();
                                let (vrow, _x) = cursor_cell_in_line(
                                    &line, cursor.col, true, 0, content_w, tabstop,
                                );
                                visual_row.saturating_add(vrow) >= content_h
                            };
                            if need {
                                target_line = Some(cursor.line);
                            }
                        }
                    }
                }
            }
        }
        if let Some(line) = target_line {
            editor.set_window_scroll(r.window, line, 0);
        }
    }
}

fn render_editor(
    buf: &mut RenderBuffer,
    area: Rect,
    editor: &Editor,
    terminals: &TerminalManager,
    rects: &[WindowRect],
    cell_px: Option<(u32, u32)>,
    graphics_any: bool,
) -> (Option<(u16, u16)>, Vec<PlacementSpec>) {
    let mode = editor.mode();
    let active_wid = editor.active_window_id();
    let visual = editor.visual_selection();
    let mut cursor: Option<(u16, u16)> = None;
    let mut placements: Vec<PlacementSpec> = Vec::new();

    for r in rects {
        let wx = r.x;
        let wy = r.y;
        if wx >= area.right() || wy >= area.bottom() {
            continue;
        }
        let ww = r.width.min(area.right().saturating_sub(wx));
        let wh = r.height.min(area.bottom().saturating_sub(wy));
        if ww == 0 || wh == 0 {
            continue;
        }
        let content_h = if wh >= 2 { wh - 1 } else { 1 };
        let content = Rect::new(wx, wy, ww, content_h);
        let status_rect = Rect::new(wx, wy.saturating_add(wh.saturating_sub(1)), ww, 1);
        let is_active = r.window == active_wid;

        let Some(win) = editor.window(r.window) else {
            continue;
        };
        let buffer_id = win.buffer_id();
        let cursor_pos = win.cursor();
        let top_line = win.top_line();
        let left_col = win.left_col();
        let opts = editor.effective_options(r.window);
        let Some(buffer) = editor.buffer(buffer_id) else {
            continue;
        };

        if let Some(tid) = buffer.terminal_id() {
            let snap = terminals.snapshot(tid);
            match &snap {
                Some(s) => render_terminal_grid(buf, content, s),
                None => {
                    let style = Style::default().add_modifier(Modifier::DIM);
                    write_str(
                        buf,
                        content.x,
                        content.y,
                        content.width as usize,
                        "[Terminal starting...]",
                        style,
                    );
                }
            }
            if let Some(s) = &snap {
                if is_active && mode == Mode::Terminal {
                    if let Some((cr, cc)) = s.cursor {
                        let max_x = content.x.saturating_add(content.width.saturating_sub(1));
                        let max_y = content.y.saturating_add(content.height.saturating_sub(1));
                        let cx = content.x.saturating_add(cc).min(max_x);
                        let cy = content.y.saturating_add(cr).min(max_y);
                        cursor = Some((cx, cy));
                    }
                }
                if graphics_any && s.scrollback_offset == 0 {
                    collect_placements(&mut placements, tid, s, content, cell_px, terminals);
                }
            }
            draw_status_line(
                buf,
                area,
                status_rect,
                &opts,
                buffer,
                cursor_pos,
                is_active,
                mode,
                snap.as_ref(),
            );
        } else {
            render_text(
                buf,
                editor,
                buffer,
                buffer_id,
                content,
                &opts,
                is_active,
                mode,
                visual,
                top_line,
                left_col,
                cursor_pos,
                &mut cursor,
            );
            draw_status_line(
                buf,
                area,
                status_rect,
                &opts,
                buffer,
                cursor_pos,
                is_active,
                mode,
                None,
            );
        }
    }

    draw_bottom(buf, area, editor, &mut cursor);
    (cursor, placements)
}

fn render_terminal_grid(buf: &mut RenderBuffer, content: Rect, snap: &TerminalSnapshot) {
    for rr in 0..content.height {
        fill_row(
            buf,
            content,
            content.y.saturating_add(rr),
            content.x,
            content.width,
            Style::default(),
        );
    }
    let max_r = (snap.rows as usize).min(content.height as usize);
    let max_c = (snap.cols as usize).min(content.width as usize);
    for rr in 0..max_r {
        let Some(row) = snap.cells.get(rr) else {
            continue;
        };
        for cc in 0..max_c {
            let Some(cell) = row.get(cc) else {
                continue;
            };
            if cell.wide_continuation {
                continue;
            }
            let style = term_cell_style(cell);
            let contents = if cell.contents.is_empty() {
                " "
            } else {
                cell.contents.as_str()
            };
            let x = content.x.saturating_add(cc as u16);
            let y = content.y.saturating_add(rr as u16);
            let max_w = (content.width as usize).saturating_sub(cc);
            if max_w > 0 {
                buf.set_stringn(x, y, contents, max_w, style);
            }
        }
    }
}

fn term_color(color: TermColor) -> Color {
    match color {
        TermColor::Default => Color::Reset,
        TermColor::Indexed(index) => Color::Indexed(index),
        TermColor::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}

fn term_cell_style(cell: &TermCell) -> Style {
    let mut style = Style::default()
        .fg(term_color(cell.fg))
        .bg(term_color(cell.bg));
    let mut modifiers = Modifier::empty();
    if cell.bold {
        modifiers |= Modifier::BOLD;
    }
    if cell.dim {
        modifiers |= Modifier::DIM;
    }
    if cell.italic {
        modifiers |= Modifier::ITALIC;
    }
    if cell.underline {
        modifiers |= Modifier::UNDERLINED;
    }
    if cell.inverse {
        modifiers |= Modifier::REVERSED;
    }
    style = style.add_modifier(modifiers);
    style
}

fn collect_placements(
    out: &mut Vec<PlacementSpec>,
    session: u64,
    snap: &TerminalSnapshot,
    content: Rect,
    cell_px: Option<(u32, u32)>,
    terminals: &TerminalManager,
) {
    if snap.scrollback_offset != 0 {
        return;
    }
    let left = content.x as i64;
    let top = content.y as i64;
    let content_right = left + content.width as i64;
    let content_bottom = top + content.height as i64;
    for p in &snap.graphics {
        if p.unicode_placeholder {
            // Unicode placeholder forwarding is a documented limitation; do not
            // turn a virtual placement into a misplaced direct placement.
            continue;
        }
        let Some(img) = terminals.image(session, p.image_id) else {
            continue;
        };
        let cx = content.x as i64 + p.col as i64;
        let cy = content.y as i64 + p.row as i64;
        if cx < left || cy < top || cx >= content_right || cy >= content_bottom {
            continue;
        }
        let avail_cols = (content_right - cx) as u64;
        let avail_rows = (content_bottom - cy) as u64;

        let natural_source_w = if img.width_px > 0 {
            u64::from(img.width_px)
        } else if p.source_width > 0 {
            u64::from(p.source_width)
        } else {
            0
        };
        let natural_source_h = if img.height_px > 0 {
            u64::from(img.height_px)
        } else if p.source_height > 0 {
            u64::from(p.source_height)
        } else {
            0
        };
        let src_x = u64::try_from(p.x_pixel.max(0)).unwrap_or(0);
        let src_y = u64::try_from(p.y_pixel.max(0)).unwrap_or(0);
        let mut src_w = if p.source_width > 0 {
            u64::from(p.source_width)
        } else {
            natural_source_w.saturating_sub(src_x)
        };
        let mut src_h = if p.source_height > 0 {
            u64::from(p.source_height)
        } else {
            natural_source_h.saturating_sub(src_y)
        };
        if src_w == 0 || src_h == 0 {
            continue;
        }

        let mut cols = if p.cols > 0 {
            u64::from(p.cols)
        } else if let (Some((cw, _)), true) = (cell_px, natural_source_w > 0) {
            natural_source_w.div_ceil(u64::from(cw.max(1))).max(1)
        } else {
            0
        };
        let mut rows = if p.rows > 0 {
            u64::from(p.rows)
        } else if let (Some((_, ch)), true) = (cell_px, natural_source_h > 0) {
            natural_source_h.div_ceil(u64::from(ch.max(1))).max(1)
        } else {
            0
        };

        // Clip to the visible pane by cropping the source rectangle while
        // keeping the advertised cell rectangle proportional.
        if cols > avail_cols {
            src_w = (src_w.saturating_mul(avail_cols.max(1)) / cols.max(1)).max(1);
            cols = avail_cols;
        }
        if rows > avail_rows {
            src_h = (src_h.saturating_mul(avail_rows.max(1)) / rows.max(1)).max(1);
            rows = avail_rows;
        }
        if p.cols > 0 && cols == 0 {
            continue;
        }
        if p.rows > 0 && rows == 0 {
            continue;
        }
        if p.cols == 0 && cols > avail_cols {
            cols = avail_cols;
        }
        if p.rows == 0 && rows > avail_rows {
            rows = avail_rows;
        }

        out.push(PlacementSpec {
            session,
            image_id: p.image_id,
            serial: p.serial,
            x: cx as u16,
            y: cy as u16,
            cols: cols.min(u64::from(u32::MAX)) as u32,
            rows: rows.min(u64::from(u32::MAX)) as u32,
            source_x: src_x.min(u64::from(u32::MAX)) as u32,
            source_y: src_y.min(u64::from(u32::MAX)) as u32,
            source_width: src_w.min(u64::from(u32::MAX)) as u32,
            source_height: src_h.min(u64::from(u32::MAX)) as u32,
            offset_x: p.x_offset_cells,
            offset_y: p.y_offset_cells,
            z_index: p.z_index,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn render_text(
    buf: &mut RenderBuffer,
    editor: &Editor,
    buffer: &Buffer,
    buffer_id: BufferId,
    content: Rect,
    opts: &Options,
    is_active: bool,
    mode: Mode,
    visual: Option<VisualSelection>,
    top_line: usize,
    left_col: usize,
    cursor_pos: Cursor,
    cursor_out: &mut Option<(u16, u16)>,
) {
    let line_count = buffer.line_count();
    let show_gutter = opts.number || opts.relativenumber;
    let num_width = digits(line_count.max(1));
    let gutter_w = if show_gutter { num_width + 1 } else { 0 };
    let content_w = content.width as usize;
    let gutter_cells = gutter_w.min(content_w);
    let text_x = content
        .x
        .saturating_add(gutter_w.min(u16::MAX as usize) as u16);
    let text_w = content_w.saturating_sub(gutter_w);
    let tabstop = opts.tabstop.max(1);
    let wrap = opts.wrap;
    let visual_style = Style::default().fg(Color::White).bg(Color::Blue);
    let search_style = Style::default().fg(Color::Black).bg(Color::Yellow);
    let base_style = Style::default();
    let mut row_cursor: u16 = 0;
    let mut cursor_line_start: Option<u16> = None;
    let mut line_idx = top_line;

    while row_cursor < content.height && line_idx < line_count {
        let current_line = line_idx;
        if current_line == cursor_pos.line {
            cursor_line_start = Some(row_cursor);
        }
        let line = buffer.line(current_line).unwrap_or_default();
        let search = editor.search_highlight(buffer_id, current_line);

        if show_gutter && gutter_cells > 0 {
            let num = if opts.number && opts.relativenumber {
                if current_line == cursor_pos.line {
                    current_line.saturating_add(1)
                } else {
                    current_line.abs_diff(cursor_pos.line)
                }
            } else if opts.number {
                current_line.saturating_add(1)
            } else if current_line == cursor_pos.line {
                0
            } else {
                current_line.abs_diff(cursor_pos.line)
            };
            let label = format!("{:>width$} ", num, width = num_width);
            let gstyle = if current_line == cursor_pos.line {
                Style::default()
                    .fg(Color::Gray)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::DarkGray)
            };
            let gy = content.y.saturating_add(row_cursor);
            write_str(buf, content.x, gy, gutter_cells, &label, gstyle);
        }

        if text_w == 0 {
            row_cursor = row_cursor.saturating_add(1);
            line_idx = line_idx.saturating_add(1);
            continue;
        }

        let style_for = |char_start: usize, char_count: usize| -> Style {
            let char_end = char_start.saturating_add(char_count.max(1));
            let selected = if is_active {
                match visual {
                    Some(sel) => visual_contains(sel, current_line, char_start),
                    None => false,
                }
            } else {
                false
            };
            let hit_search = search.iter().any(|&(s, e)| s < char_end && e > char_start);
            if selected {
                visual_style
            } else if hit_search {
                search_style
            } else {
                base_style
            }
        };

        if wrap {
            let wrap_w = text_w;
            let remaining_rows = content.height.saturating_sub(row_cursor) as usize;
            if remaining_rows == 0 {
                break;
            }
            let mut vrow = 0usize;
            let mut cell_x = 0usize;
            let mut disp_col = 0usize;
            let mut char_idx = 0usize;
            'graphemes: for g in UnicodeSegmentation::graphemes(line.as_str(), true) {
                let gc = g.chars().count().max(1);
                let style = style_for(char_idx, gc);
                if g == "\t" {
                    let tw = tabstop - (disp_col % tabstop);
                    for _ in 0..tw {
                        if cell_x >= wrap_w {
                            vrow += 1;
                            cell_x = 0;
                        }
                        if vrow >= remaining_rows {
                            break 'graphemes;
                        }
                        let x = text_x.saturating_add(cell_x as u16);
                        let y = content
                            .y
                            .saturating_add(row_cursor)
                            .saturating_add(vrow as u16);
                        if let Some(cell) = buf.cell_mut((x, y)) {
                            cell.set_symbol(" ");
                            cell.set_style(style);
                        }
                        cell_x += 1;
                    }
                    disp_col = disp_col.saturating_add(tw);
                } else {
                    let w = UnicodeWidthStr::width(g);
                    if w > 0 {
                        if cell_x + w > wrap_w && cell_x > 0 {
                            vrow += 1;
                            cell_x = 0;
                        }
                        if vrow >= remaining_rows {
                            break 'graphemes;
                        }
                        if cell_x + w <= wrap_w && w <= wrap_w {
                            let x = text_x.saturating_add(cell_x as u16);
                            let y = content
                                .y
                                .saturating_add(row_cursor)
                                .saturating_add(vrow as u16);
                            paint_grapheme(buf, x, y, g, w, style);
                        }
                        cell_x += w;
                        disp_col = disp_col.saturating_add(w);
                    }
                }
                char_idx += gc;
            }
            if vrow >= remaining_rows {
                row_cursor = content.height;
            } else {
                let used = (vrow + 1).min(remaining_rows) as u16;
                row_cursor = row_cursor.saturating_add(used).min(content.height);
            }
        } else {
            let view_start = left_col;
            let view_end = left_col.saturating_add(text_w);
            let mut disp_col = 0usize;
            let mut char_idx = 0usize;
            let y = content.y.saturating_add(row_cursor);
            for g in UnicodeSegmentation::graphemes(line.as_str(), true) {
                let gc = g.chars().count().max(1);
                let style = style_for(char_idx, gc);
                if g == "\t" {
                    let tw = tabstop - (disp_col % tabstop);
                    let start = disp_col.max(view_start);
                    let end = disp_col.saturating_add(tw).min(view_end);
                    if start < end {
                        let x0 = text_x.saturating_add((start - view_start) as u16);
                        for i in 0..(end - start) {
                            let x = x0.saturating_add(i as u16);
                            if let Some(cell) = buf.cell_mut((x, y)) {
                                cell.set_symbol(" ");
                                cell.set_style(style);
                            }
                        }
                    }
                    disp_col = disp_col.saturating_add(tw);
                } else {
                    let w = UnicodeWidthStr::width(g);
                    if w > 0 {
                        if disp_col >= view_start && disp_col.saturating_add(w) <= view_end {
                            let x = text_x.saturating_add((disp_col - view_start) as u16);
                            paint_grapheme(buf, x, y, g, w, style);
                        }
                        disp_col = disp_col.saturating_add(w);
                    }
                }
                char_idx += gc;
                if disp_col >= view_end {
                    break;
                }
            }
            row_cursor = row_cursor.saturating_add(1);
        }

        if row_cursor >= content.height {
            break;
        }
        line_idx = line_idx.saturating_add(1);
    }

    if is_active && mode != Mode::CommandLine {
        if let Some(start_row) = cursor_line_start {
            if content.width > 0 && content.height > 0 {
                let cursor_line = buffer.line(cursor_pos.line).unwrap_or_default();
                let (vr, xcell) = cursor_cell_in_line(
                    &cursor_line,
                    cursor_pos.col,
                    wrap,
                    left_col,
                    text_w,
                    tabstop,
                );
                let rel_row = (start_row as usize).saturating_add(vr);
                let row_clamped = rel_row.min(content.height.saturating_sub(1) as usize);
                let y = content.y.saturating_add(row_clamped as u16);
                let max_x = content.x.saturating_add(content.width.saturating_sub(1));
                let x = if text_w > 0 {
                    text_x.saturating_add(xcell as u16)
                } else {
                    content.x
                };
                *cursor_out = Some((x.min(max_x), y));
            }
        }
    }

    if row_cursor < content.height && text_w > 0 {
        let style = Style::default()
            .fg(Color::DarkGray)
            .add_modifier(Modifier::DIM);
        for rr in row_cursor..content.height {
            let y = content.y.saturating_add(rr);
            write_str(buf, text_x, y, text_w, "~", style);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_status_line(
    buf: &mut RenderBuffer,
    area: Rect,
    status: Rect,
    opts: &Options,
    buffer: &Buffer,
    cursor_pos: Cursor,
    is_active: bool,
    mode: Mode,
    snap: Option<&TerminalSnapshot>,
) {
    if status.width == 0 || status.height == 0 {
        return;
    }
    let y = status.y;
    if y < area.top() || y >= area.bottom() {
        return;
    }
    let left_edge = status.x.max(area.left());
    let right_edge = status.x.saturating_add(status.width).min(area.right());
    if left_edge >= right_edge {
        return;
    }
    let width = right_edge - left_edge;
    let style = if is_active {
        Style::default()
            .fg(Color::White)
            .bg(Color::Blue)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(Color::DarkGray)
            .add_modifier(Modifier::DIM)
    };
    fill_row(buf, area, y, left_edge, width, style);

    let mut left = String::new();
    if is_active {
        left.push(' ');
        left.push_str(mode.display_name());
        left.push(' ');
    }
    let mut name = buffer.display_name();
    if name.is_empty() {
        name = "[No Name]".to_string();
    }
    left.push(' ');
    left.push_str(&name);
    if buffer.is_modified() {
        left.push_str(" [+]");
    }

    let right = if buffer.terminal_id().is_some() {
        let scrolled = snap.map(|s| s.scrollback_offset > 0).unwrap_or(false);
        if scrolled {
            " [SCROLL] ".to_string()
        } else {
            " [Terminal] ".to_string()
        }
    } else if opts.ruler {
        format!(
            " {}:{} ",
            cursor_pos.line.saturating_add(1),
            cursor_pos.col.saturating_add(1)
        )
    } else {
        String::new()
    };

    let width_usize = width as usize;
    let right_w = UnicodeWidthStr::width(right.as_str());
    let right_len = right_w.min(width_usize);
    let left_len = width_usize.saturating_sub(right_len);
    if left_len > 0 {
        write_str(buf, left_edge, y, left_len, &left, style);
    }
    if right_len > 0 {
        let rx = left_edge.saturating_add((width_usize - right_len) as u16);
        write_str(buf, rx, y, right_len, &right, style);
    }
}

fn draw_bottom(
    buf: &mut RenderBuffer,
    area: Rect,
    editor: &Editor,
    cursor: &mut Option<(u16, u16)>,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let y = area.bottom().saturating_sub(1);
    let x = area.left();
    let width = area.width as usize;
    let mode = editor.mode();

    if mode == Mode::CommandLine {
        if let Some(cl) = editor.cmdline() {
            fill_row(buf, area, y, x, area.width, Style::default());
            let prefix = cl.prefix();
            let chars: Vec<char> = cl.text.chars().collect();
            let cursor_idx = cl.cursor.min(chars.len());
            let mut cursor_cell = UnicodeWidthStr::width(prefix);
            for ch in chars.iter().take(cursor_idx) {
                cursor_cell = cursor_cell.saturating_add(UnicodeWidthChar::width(*ch).unwrap_or(0));
            }
            let window_start = if width == 0 {
                0
            } else if cursor_cell >= width {
                cursor_cell.saturating_add(1).saturating_sub(width)
            } else {
                0
            };
            let combined = format!("{}{}", prefix, cl.text);
            let style = Style::default();
            let mut cell_pos = 0usize;
            for g in UnicodeSegmentation::graphemes(combined.as_str(), true) {
                let w = UnicodeWidthStr::width(g);
                if w == 0 {
                    continue;
                }
                let start = cell_pos;
                cell_pos = cell_pos.saturating_add(w);
                if start < window_start {
                    continue;
                }
                let target = start - window_start;
                if target >= width {
                    break;
                }
                let avail = width - target;
                if avail >= w {
                    let sx = x.saturating_add(target as u16);
                    write_str(buf, sx, y, avail, g, style);
                } else {
                    break;
                }
            }
            if width > 0 {
                let cx = x
                    .saturating_add(cursor_cell.saturating_sub(window_start).min(width - 1) as u16);
                *cursor = Some((cx.min(area.right().saturating_sub(1)), y));
            }
            return;
        }
    }

    if let Some(prompt) = editor.confirm_prompt() {
        let style = Style::default().fg(Color::Yellow);
        fill_row(buf, area, y, x, area.width, style);
        write_str(buf, x, y, width, prompt, style);
        if width > 0 {
            let pw = UnicodeWidthStr::width(prompt);
            let cx = x.saturating_add(pw.min(width - 1) as u16);
            *cursor = Some((cx.min(area.right().saturating_sub(1)), y));
        }
    } else if let Some(msg) = editor.status_message() {
        let style = match msg.level {
            MessageLevel::Error => Style::default().fg(Color::Red),
            MessageLevel::Warning => Style::default().fg(Color::Yellow),
            MessageLevel::Info => Style::default(),
        };
        fill_row(buf, area, y, x, area.width, style);
        write_str(buf, x, y, width, &msg.text, style);
    } else {
        let active = editor.active_window_id();
        let opts = editor.effective_options(active);
        let show = opts.showmode && matches!(mode, Mode::Insert | Mode::Replace | Mode::Visual(_));
        if show {
            let text = format!("-- {} --", mode.display_name());
            let style = Style::default().fg(Color::White);
            write_str(buf, x, y, width, &text, style);
        }
    }
}

fn render_overlay(buf: &mut RenderBuffer, area: Rect, overlay: &Overlay) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let width = area.width as usize;
    let height = area.height as usize;
    let title_style = Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD);
    let title_y = area.top();
    fill_row(buf, area, title_y, area.x, area.width, title_style);
    let title = format!(" {} ", overlay.title);
    write_str(buf, area.x, title_y, width, &title, title_style);
    if height >= 2 {
        let footer_y = area.bottom().saturating_sub(1);
        let footer_style = Style::default().fg(Color::DarkGray);
        fill_row(buf, area, footer_y, area.x, area.width, footer_style);
        write_str(
            buf,
            area.x,
            footer_y,
            width,
            " j/k scroll · q/Esc close ",
            footer_style,
        );
        if height >= 3 {
            let lines = overlay.lines();
            let content_rows = height - 2;
            for i in 0..content_rows {
                let line_idx = overlay.scroll.saturating_add(i);
                if let Some(line) = lines.get(line_idx) {
                    let y = area.top().saturating_add(1).saturating_add(i as u16);
                    write_str(buf, area.x, y, width, line, Style::default());
                }
            }
        }
    }
}

fn visual_contains(sel: VisualSelection, line: usize, col: usize) -> bool {
    match sel.kind {
        VisualKind::Char => {
            let a = (sel.anchor.line, sel.anchor.col);
            let c = (sel.cursor.line, sel.cursor.col);
            let (start, end) = if a <= c { (a, c) } else { (c, a) };
            line >= start.0
                && line <= end.0
                && (line != start.0 || col >= start.1)
                && (line != end.0 || col <= end.1)
        }
        VisualKind::Line => {
            let lo = sel.anchor.line.min(sel.cursor.line);
            let hi = sel.anchor.line.max(sel.cursor.line);
            line >= lo && line <= hi
        }
        VisualKind::Block => {
            let lo_l = sel.anchor.line.min(sel.cursor.line);
            let hi_l = sel.anchor.line.max(sel.cursor.line);
            let lo_c = sel.anchor.col.min(sel.cursor.col);
            let hi_c = sel.anchor.col.max(sel.cursor.col);
            line >= lo_l && line <= hi_l && col >= lo_c && col <= hi_c
        }
    }
}

fn cursor_cell_in_line(
    line: &str,
    cursor_col: usize,
    wrap: bool,
    left_col: usize,
    text_w: usize,
    tabstop: usize,
) -> (usize, usize) {
    let tabstop = tabstop.max(1);
    let mut char_idx = 0usize;
    let mut disp_col = 0usize;
    let mut vrow = 0usize;
    let mut cell_x = 0usize;
    let mut found: Option<(usize, usize, usize)> = None;
    for g in UnicodeSegmentation::graphemes(line, true) {
        let gc = g.chars().count();
        if gc == 0 {
            continue;
        }
        if found.is_none() && cursor_col < char_idx + gc {
            found = Some((disp_col, vrow, cell_x));
        }
        if g == "\t" {
            let tw = tabstop - (disp_col % tabstop);
            if wrap && text_w > 0 {
                for _ in 0..tw {
                    if cell_x >= text_w {
                        vrow += 1;
                        cell_x = 0;
                    }
                    cell_x += 1;
                }
            }
            disp_col = disp_col.saturating_add(tw);
        } else {
            let w = UnicodeWidthStr::width(g);
            if w > 0 {
                if wrap && text_w > 0 {
                    if cell_x + w > text_w && cell_x > 0 {
                        vrow += 1;
                        cell_x = 0;
                    }
                    cell_x += w;
                }
                disp_col = disp_col.saturating_add(w);
            }
        }
        char_idx += gc;
    }
    let (d, vr, cx) = found.unwrap_or((disp_col, vrow, cell_x));
    if wrap {
        if text_w == 0 {
            return (0, 0);
        }
        let x = if cx >= text_w { text_w - 1 } else { cx };
        (vr, x)
    } else {
        if text_w == 0 {
            return (0, 0);
        }
        let x = d.saturating_sub(left_col);
        (0, if x >= text_w { text_w - 1 } else { x })
    }
}

fn line_visual_rows(line: &str, wrap_w: usize, tabstop: usize) -> usize {
    if wrap_w == 0 {
        return 1;
    }
    let tabstop = tabstop.max(1);
    let mut vrow = 0usize;
    let mut cell_x = 0usize;
    let mut disp_col = 0usize;
    for g in UnicodeSegmentation::graphemes(line, true) {
        if g == "\t" {
            let tw = tabstop - (disp_col % tabstop);
            for _ in 0..tw {
                if cell_x >= wrap_w {
                    vrow += 1;
                    cell_x = 0;
                }
                cell_x += 1;
            }
            disp_col = disp_col.saturating_add(tw);
        } else {
            let w = UnicodeWidthStr::width(g);
            if w == 0 {
                continue;
            }
            if cell_x + w > wrap_w && cell_x > 0 {
                vrow += 1;
                cell_x = 0;
            }
            cell_x += w;
            disp_col = disp_col.saturating_add(w);
        }
    }
    vrow.saturating_add(1)
}

fn digits(mut n: usize) -> usize {
    let mut d = 1;
    while n >= 10 {
        n /= 10;
        d += 1;
    }
    d
}

fn paint_grapheme(buf: &mut RenderBuffer, x: u16, y: u16, g: &str, width: usize, style: Style) {
    let area = buf.area;
    if x < area.left() || x >= area.right() || y < area.top() || y >= area.bottom() {
        return;
    }
    let available = (area.right() - x) as usize;
    if available < width {
        return;
    }
    buf.set_stringn(x, y, g, width, style);
}

fn write_str(buf: &mut RenderBuffer, x: u16, y: u16, max_width: usize, text: &str, style: Style) {
    if max_width == 0 {
        return;
    }
    let area = buf.area;
    if x < area.left() || x >= area.right() || y < area.top() || y >= area.bottom() {
        return;
    }
    let available = (area.right() - x) as usize;
    let limit = max_width.min(available);
    if limit == 0 {
        return;
    }
    buf.set_stringn(x, y, text, limit, style);
}

fn fill_row(buf: &mut RenderBuffer, area: Rect, y: u16, x: u16, width: u16, style: Style) {
    if width == 0 || y < area.top() || y >= area.bottom() {
        return;
    }
    let start = x.max(area.left());
    let end = x.saturating_add(width).min(area.right());
    if start >= end {
        return;
    }
    for xx in start..end {
        if let Some(cell) = buf.cell_mut((xx, y)) {
            cell.reset();
            cell.set_symbol(" ");
            cell.set_style(style);
        }
    }
}
