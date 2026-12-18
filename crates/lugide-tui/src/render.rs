use crate::ui::{
    self, BorderKind, CardSpec, FocusState, LayoutManager, Padding, SurfaceId, UiPalette,
    UiPosition,
};
use crate::{FinderDisplay, FinderRow, Overlay, PlacementSpec};
use lugide_config::{KeyHintsUiConfig, Options, UiConfig};
use lugide_core::{
    keyhints::KeyHintState, Buffer, BufferId, CmdlineKind, Cursor, Editor, MessageLevel, Mode,
    VisualKind, VisualSelection, WindowId, WindowRect,
};
use lugide_syntax::HighlightGroup;
use lugide_terminal::{TermCell, TermColor, TerminalManager, TerminalSnapshot};
use ratatui::buffer::Buffer as RenderBuffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::Frame;
use std::collections::BTreeMap;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub(crate) struct RenderOutput {
    pub cursor: Option<(u16, u16)>,
    pub placements: Vec<PlacementSpec>,
}

pub(crate) fn content_height(rect_height: u16) -> u16 {
    rect_height.max(1)
}

#[derive(Clone, Debug)]
struct KeyHintsPanelLayout {
    rect: Rect,
    cols: usize,
    key_w: usize,
    visible_rows: usize,
    visible_count: usize,
    title: String,
    footer: String,
}

#[derive(Clone, Debug)]
struct NotificationCardLayout {
    rect: Rect,
    level: MessageLevel,
    title: String,
    lines: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FocusTarget {
    Editor,
    KeyHints,
    Prompt,
    Confirm,
    Finder,
    Overlay,
    Terminal,
}

struct FrameLayout {
    editor: Rect,
    statusline: Rect,
    keyhints: Option<KeyHintsPanelLayout>,
    prompt: Option<Rect>,
    confirm: Option<Rect>,
    finder: Option<Rect>,
    overlay: Option<Rect>,
    terminal: Option<Rect>,
    notifications: Vec<NotificationCardLayout>,
    focused: FocusTarget,
}

impl FrameLayout {
    fn compute(
        area: Rect,
        editor: &Editor,
        overlay: Option<&Overlay>,
        finder: Option<&FinderDisplay>,
        keyhints: Option<&KeyHintState>,
    ) -> Self {
        let mut manager = LayoutManager::new(area);
        let work = manager.work_area();
        let ui_config = editor.ui_config();
        let finder_active = finder.is_some();
        let overlay_active = overlay.is_some() && !finder_active;
        let confirm_visible = editor.confirm_prompt().is_some()
            && editor.mode() != Mode::CommandLine
            && !finder_active
            && !overlay_active;
        let prompt_visible = editor.mode() == Mode::CommandLine
            && editor.cmdline().is_some()
            && !finder_active
            && !overlay_active;
        let terminal_visible = editor.floating_terminal().is_some_and(|view| view.visible);
        let focused = if finder_active {
            FocusTarget::Finder
        } else if overlay_active {
            FocusTarget::Overlay
        } else if confirm_visible {
            FocusTarget::Confirm
        } else if prompt_visible {
            FocusTarget::Prompt
        } else if terminal_visible && editor.mode() == Mode::Terminal {
            FocusTarget::Terminal
        } else {
            FocusTarget::Editor
        };

        let mut frame = FrameLayout {
            editor: work,
            statusline: manager.statusline(),
            keyhints: None,
            prompt: None,
            confirm: None,
            finder: None,
            overlay: None,
            terminal: None,
            notifications: Vec::new(),
            focused,
        };

        // Which-Key docks at the bottom of the work area (above the global
        // statusline) and is suppressed beneath modal input surfaces.
        if let Some(hints) = keyhints {
            if !finder_active && !overlay_active && !confirm_visible {
                if let Some(panel) =
                    layout_key_hints(&mut manager, work, hints, &ui_config.keyhints)
                {
                    frame.keyhints = Some(panel);
                }
            }
        }
        // Which-Key is a passive panel: it receives the focused border only
        // when no active input surface (prompt/terminal/etc.) owns focus.
        if frame.keyhints.is_some() && frame.focused == FocusTarget::Editor {
            frame.focused = FocusTarget::KeyHints;
        }

        // Command-line / search prompt: always top anchored.
        if prompt_visible {
            if let Some(cl) = editor.cmdline() {
                let (enabled, position, width_percent, min_width, max_width) = match cl.kind {
                    CmdlineKind::Ex => (
                        ui_config.cmdline.enabled,
                        ui_config.cmdline.position.clone(),
                        ui_config.cmdline.width_percent,
                        ui_config.cmdline.min_width,
                        ui_config.cmdline.max_width,
                    ),
                    CmdlineKind::SearchForward | CmdlineKind::SearchBackward => (
                        ui_config.search.enabled,
                        ui_config.search.position.clone(),
                        ui_config.search.width_percent,
                        ui_config.search.min_width,
                        ui_config.search.max_width,
                    ),
                };
                if enabled {
                    let suggestion_count = if matches!(cl.kind, CmdlineKind::Ex)
                        && ui_config.cmdline.show_completion
                    {
                        editor.cmdline_completions().len()
                    } else {
                        0
                    };
                    let suggestion_rows = suggestion_count
                        .min(ui_config.cmdline.completion_rows)
                        .min(work.height.saturating_sub(8).max(1) as usize);
                    let show_feedback =
                        !matches!(cl.kind, CmdlineKind::Ex) && ui_config.search.show_count;
                    let body_lines = 1 + usize::from(show_feedback) + suggestion_rows;
                    let height = (body_lines + 4).min(work.height.max(1) as usize) as u16;
                    let width = ((u32::from(work.width) * u32::from(width_percent) / 100) as u16)
                        .max(min_width)
                        .min(max_width)
                        .min(work.width)
                        .max(1);
                    frame.prompt = manager.place_top(
                        SurfaceId::Prompt,
                        width,
                        height,
                        UiPosition::parse(&position),
                        1,
                    );
                } else {
                    // Disabled popup: still top-anchored inline input, never the
                    // legacy bottom command row.
                    frame.prompt =
                        manager.place_top(SurfaceId::Prompt, work.width, 1, UiPosition::Top, 0);
                }
            }
        }

        // Floating terminal: 80% default of available work area (statusline and
        // bottom reservations excluded), centered.
        if terminal_visible {
            let cfg = &ui_config.terminal;
            frame.terminal = manager.place_centered(
                SurfaceId::FloatingTerminal,
                cfg.width_percent,
                cfg.height_percent,
                cfg.min_width,
                cfg.min_height,
                0,
            );
        }

        if finder_active {
            let cfg = &ui_config.finder;
            frame.finder = manager.place_centered(
                SurfaceId::Finder,
                cfg.width_percent,
                cfg.height_percent,
                cfg.min_width,
                cfg.min_height,
                0,
            );
        } else if overlay_active {
            frame.overlay = manager.place_centered(SurfaceId::Overlay, 88, 85, 40, 7, 0);
        } else if let Some(prompt) = editor.confirm_prompt() {
            if editor.mode() != Mode::CommandLine {
                let max_width = work.width.saturating_sub(4).clamp(24, 72).min(work.width);
                let inner_w = max_width.saturating_sub(4).max(1) as usize;
                let lines = ui::wrap_text_natural(prompt.trim_end(), inner_w);
                let text_width = lines
                    .iter()
                    .map(|line| UnicodeWidthStr::width(line.as_str()))
                    .max()
                    .unwrap_or(0);
                let desired_width = (text_width.saturating_add(4) as u16)
                    .max(24)
                    .min(max_width.max(1));
                let height =
                    (lines.len().saturating_add(4)).min(work.height.max(1) as usize) as u16;
                frame.confirm =
                    manager.place_centered_size(SurfaceId::Confirm, desired_width, height, 1);
            }
        }

        frame.notifications = layout_notifications(&mut manager, editor, &ui_config.notifications);
        frame
    }
}

fn layout_key_hints(
    manager: &mut LayoutManager,
    work: Rect,
    hints: &KeyHintState,
    config: &KeyHintsUiConfig,
) -> Option<KeyHintsPanelLayout> {
    if !config.enabled || work.width < 8 || work.height < 3 || hints.entries.is_empty() {
        return None;
    }
    let width = work.width as usize;
    let inner_w = width.saturating_sub(4).max(1);
    let max_panel_h = (work.height as usize).min(config.max_height).max(3);
    let max_rows = max_panel_h.saturating_sub(4).max(1);
    let count = hints.entries.len();
    let key_w = hints
        .entries
        .iter()
        .map(|entry| UnicodeWidthStr::width(entry.next_key.as_str()))
        .max()
        .unwrap_or(1)
        .clamp(1, 10);
    let preferred_desc = hints
        .entries
        .iter()
        .map(|entry| {
            UnicodeWidthStr::width(entry.description.as_str()) + usize::from(entry.group) * 2
        })
        .max()
        .unwrap_or(12)
        .max(12);
    let preferred_cell = (key_w + 2 + preferred_desc + 4).clamp(22, 54);
    let mut cols = (inner_w / preferred_cell).max(1).min(count);
    let mut rows = count.div_ceil(cols);
    if rows > max_rows {
        cols = count.div_ceil(max_rows).max(cols).min(count);
        rows = count.div_ceil(cols);
    }
    let visible_rows = rows.min(max_rows).max(1);
    let visible_count = (cols * visible_rows).min(count);
    let height = (visible_rows + 4).min(work.height as usize).max(1) as u16;
    let rect = manager.place_bottom_full_width(SurfaceId::KeyHints, height)?;
    let mode_label = map_mode_label(hints.mode);
    let title = if width >= 48 {
        format!(
            "{mode_label} · prefix {} · {count} next key{}",
            hints.prefix,
            if count == 1 { "" } else { "s" }
        )
    } else if width >= 30 {
        format!("{mode_label} {} ({count})", hints.prefix)
    } else {
        format!("{mode_label} {}", hints.prefix)
    };
    let hidden = count.saturating_sub(visible_count);
    let footer = if hidden > 0 {
        format!("Esc cancels · keep typing · +{hidden} more")
    } else {
        "Esc cancels · keep typing a valid key · live mappings + native keys".to_string()
    };
    Some(KeyHintsPanelLayout {
        rect,
        cols: cols.min(inner_w).max(1),
        key_w,
        visible_rows,
        visible_count,
        title,
        footer,
    })
}

fn notification_title(level: MessageLevel, repeat: u32) -> String {
    let icon = match level {
        MessageLevel::Info => "ℹ",
        MessageLevel::Success => "✔",
        MessageLevel::Warning => "⚠",
        MessageLevel::Error => "✖",
    };
    let label = notification_label(level);
    if repeat > 1 {
        format!("{icon} {label} x{repeat}")
    } else {
        format!("{icon} {label}")
    }
}

fn layout_notifications(
    manager: &mut LayoutManager,
    editor: &Editor,
    config: &lugide_config::NotificationsUiConfig,
) -> Vec<NotificationCardLayout> {
    if !config.enabled {
        return Vec::new();
    }
    let work = manager.work_area();
    if work.width < 8 || work.height < 3 {
        return Vec::new();
    }
    let entries: Vec<_> = editor.notifications().cloned().collect();
    if entries.is_empty() {
        return Vec::new();
    }
    let percent_max = ((u32::from(work.width) * u32::from(config.max_width_percent)) / 100) as u16;
    let max_width = config.width.min(percent_max).min(work.width).max(4);
    if max_width < 4 {
        return Vec::new();
    }
    let max_lines = work.height.saturating_sub(2).max(1) as usize;
    let inner_max = max_width.saturating_sub(4).max(1) as usize;
    let align = ui::top_anchor(UiPosition::parse(&config.position));
    let margin = 1u16.min(work.width.saturating_sub(1));
    let mut cards = Vec::new();
    let mut previous_bottom: Option<u16> = None;
    for notification in entries.iter().rev().take(config.max_visible) {
        let mut lines = ui::wrap_text_natural(&notification.text, inner_max);
        if lines.len() > max_lines {
            let hidden = lines.len().saturating_sub(max_lines.saturating_sub(1));
            lines.truncate(max_lines.saturating_sub(1));
            lines.push(format!(
                "… +{hidden} more line{} (see :messages)",
                if hidden == 1 { "" } else { "s" }
            ));
        }
        if lines.is_empty() {
            continue;
        }
        let title = notification_title(notification.level, notification.repeat);
        let title_width = UnicodeWidthStr::width(title.as_str()).saturating_add(5);
        let body_width = lines
            .iter()
            .map(|line| UnicodeWidthStr::width(line.as_str()))
            .max()
            .unwrap_or(0);
        let width = (body_width.saturating_add(4) as u16)
            .max(title_width as u16)
            .min(max_width)
            .max(4);
        let height = (lines.len().saturating_add(2)).min(work.height as usize) as u16;
        let x = match align {
            UiPosition::TopLeft => work.x.saturating_add(margin),
            UiPosition::TopRight => work
                .x
                .saturating_add(work.width.saturating_sub(width).saturating_sub(margin)),
            _ => work.x.saturating_add(work.width.saturating_sub(width) / 2),
        };
        let start_y = match previous_bottom {
            Some(bottom) => bottom.saturating_add(config.spacing as u16),
            None => work.y.saturating_add(margin),
        };
        let rect = match manager.place_avoiding_vertical(
            SurfaceId::Notifications,
            x,
            width,
            height,
            start_y,
        ) {
            Some(rect) => rect,
            None if cards.is_empty() => {
                let preferred = Rect::new(x, work.y.saturating_add(margin), width, height);
                manager.register(SurfaceId::Notifications, preferred)
            }
            None => break,
        };
        previous_bottom = Some(rect.bottom());
        cards.push(NotificationCardLayout {
            rect,
            level: notification.level,
            title,
            lines,
        });
    }
    cards
}

fn notification_label(level: MessageLevel) -> &'static str {
    match level {
        MessageLevel::Info => "INFO",
        MessageLevel::Success => "SUCCESS",
        MessageLevel::Warning => "WARN",
        MessageLevel::Error => "ERROR",
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_frame(
    frame: &mut Frame<'_>,
    editor: &Editor,
    terminals: &TerminalManager,
    overlay: Option<&Overlay>,
    finder: Option<&FinderDisplay>,
    keyhints: Option<&KeyHintState>,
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
    let palette = UiPalette::from_ui(editor.ui_config());
    let layout = FrameLayout::compute(area, editor, overlay, finder, keyhints);
    let (cursor, placements) = {
        let buf = frame.buffer_mut();
        let (mut cursor, mut placements) = render_editor(
            buf,
            layout.editor,
            editor,
            terminals,
            rects,
            cell_px,
            graphics_any,
            &palette,
        );
        if let Some(rect) = layout.terminal {
            render_floating_terminal(
                buf,
                area,
                rect,
                editor,
                terminals,
                cell_px,
                graphics_any,
                layout.focused == FocusTarget::Terminal,
                &mut cursor,
                &mut placements,
            );
        }
        if let Some(finder) = finder {
            cursor = layout.finder.and_then(|rect| {
                render_finder(
                    buf,
                    area,
                    rect,
                    finder,
                    editor.ui_config(),
                    &palette,
                    layout.focused == FocusTarget::Finder,
                )
            });
        } else if let Some(ov) = overlay {
            if let Some(rect) = layout.overlay {
                render_overlay(
                    buf,
                    area,
                    rect,
                    ov,
                    editor.ui_config(),
                    &palette,
                    layout.focused == FocusTarget::Overlay,
                );
            }
            cursor = None;
        } else {
            if let Some(prompt_rect) = layout.prompt {
                if let Some(prompt_cursor) =
                    render_prompt_popup(buf, area, prompt_rect, editor, &palette)
                {
                    cursor = Some(prompt_cursor);
                } else {
                    cursor = None;
                }
            }
            if let Some(confirm_rect) = layout.confirm {
                render_confirm_popup(
                    buf,
                    area,
                    confirm_rect,
                    editor,
                    &palette,
                    layout.focused == FocusTarget::Confirm,
                );
                cursor = None;
            }
        }
        render_notifications(buf, area, &layout.notifications, editor, &palette);
        if let (Some(panel), Some(hints)) = (layout.keyhints.as_ref(), keyhints) {
            render_key_hints(
                buf,
                area,
                panel,
                hints,
                &editor.ui_config().keyhints,
                &palette,
                layout.focused == FocusTarget::KeyHints,
            );
        }
        render_global_statusline(buf, area, layout.statusline, editor, terminals);
        (cursor, placements)
    };
    let max_x = area.right().saturating_sub(1);
    let max_y = area.bottom().saturating_sub(1);
    let cursor = cursor.map(|(x, y)| (x.min(max_x).max(area.x), y.min(max_y).max(area.y)));
    if let Some((x, y)) = cursor {
        frame.set_cursor_position((x, y));
    }
    RenderOutput { cursor, placements }
}

#[allow(clippy::too_many_arguments)]
fn render_editor(
    buf: &mut RenderBuffer,
    area: Rect,
    editor: &Editor,
    terminals: &TerminalManager,
    rects: &[WindowRect],
    cell_px: Option<(u32, u32)>,
    graphics_any: bool,
    palette: &UiPalette,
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
        let content = Rect::new(wx, wy, ww, wh);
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
        } else if buffer.is_directory() {
            render_directory_text(
                buf,
                buffer,
                content,
                &opts,
                is_active,
                top_line,
                cursor_pos,
                &mut cursor,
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
        }
    }

    draw_split_separators(buf, area, rects, active_wid, palette);
    (cursor, placements)
}

#[derive(Clone, Copy, Default)]
struct SplitCell {
    vertical: bool,
    horizontal: bool,
}

/// Draw visible box-drawing borders in the one-cell gaps reserved between
/// editor split panes. Segments touching the active window use the focused
/// bold configured border color; other split segments stay visible in the
/// subdued unfocused color. Junction glyphs are derived from segment neighbors.
fn draw_split_separators(
    buf: &mut RenderBuffer,
    area: Rect,
    rects: &[WindowRect],
    active_wid: WindowId,
    palette: &UiPalette,
) {
    if rects.len() < 2 || area.width == 0 || area.height == 0 {
        return;
    }
    let mut cells: BTreeMap<(u16, u16), SplitCell> = BTreeMap::new();
    let mark = |cells: &mut BTreeMap<(u16, u16), SplitCell>,
                x: u16,
                y: u16,
                vertical: bool,
                horizontal: bool| {
        if x < area.left() || x >= area.right() || y < area.top() || y >= area.bottom() {
            return;
        }
        let entry = cells.entry((x, y)).or_default();
        entry.vertical |= vertical;
        entry.horizontal |= horizontal;
    };

    for i in 0..rects.len() {
        for j in (i + 1)..rects.len() {
            let a = &rects[i];
            let b = &rects[j];
            // Side-by-side panes: gap column between left.right() and right.x.
            for (left, right) in [(a, b), (b, a)] {
                if left.x.saturating_add(left.width).saturating_add(1) == right.x {
                    let x = left.x.saturating_add(left.width);
                    let y0 = left.y.max(right.y);
                    let y1 = left
                        .y
                        .saturating_add(left.height)
                        .min(right.y.saturating_add(right.height));
                    for y in y0..y1 {
                        mark(&mut cells, x, y, true, false);
                    }
                }
            }
            // Stacked panes: gap row between top.bottom() and bottom.y.
            for (top, bottom) in [(a, b), (b, a)] {
                if top.y.saturating_add(top.height).saturating_add(1) == bottom.y {
                    let y = top.y.saturating_add(top.height);
                    let x0 = top.x.max(bottom.x);
                    let x1 = top
                        .x
                        .saturating_add(top.width)
                        .min(bottom.x.saturating_add(bottom.width));
                    for x in x0..x1 {
                        mark(&mut cells, x, y, false, true);
                    }
                }
            }
        }
    }

    // Extend endpoints to meet at junctions in asymmetric/2x2 layouts.
    for _ in 0..3 {
        let snapshot = cells.clone();
        for (&(x, y), cell) in &snapshot {
            if cell.horizontal {
                for nx in [x.checked_sub(1), x.checked_add(1)].into_iter().flatten() {
                    let meets_vertical = [
                        y.checked_sub(1).map(|yy| (nx, yy)),
                        y.checked_add(1).map(|yy| (nx, yy)),
                    ]
                    .into_iter()
                    .flatten()
                    .any(|key| snapshot.get(&key).is_some_and(|c| c.vertical));
                    if meets_vertical {
                        mark(&mut cells, nx, y, true, true);
                    }
                }
            }
            if cell.vertical {
                for ny in [y.checked_sub(1), y.checked_add(1)].into_iter().flatten() {
                    let meets_horizontal = [
                        x.checked_sub(1).map(|xx| (xx, ny)),
                        x.checked_add(1).map(|xx| (xx, ny)),
                    ]
                    .into_iter()
                    .flatten()
                    .any(|key| snapshot.get(&key).is_some_and(|c| c.horizontal));
                    if meets_horizontal {
                        mark(&mut cells, x, ny, true, true);
                    }
                }
            }
        }
    }

    let vertical_at = |x: Option<u16>, y: Option<u16>| -> bool {
        x.zip(y)
            .and_then(|key| cells.get(&key))
            .is_some_and(|cell| cell.vertical)
    };
    let horizontal_at = |x: Option<u16>, y: Option<u16>| -> bool {
        x.zip(y)
            .and_then(|key| cells.get(&key))
            .is_some_and(|cell| cell.horizontal)
    };
    let focused_style = Style::default()
        .fg(palette.border)
        .add_modifier(Modifier::BOLD);
    let unfocused_style = Style::default().fg(palette.inactive);

    for (&(x, y), cell) in &cells {
        let up = vertical_at(Some(x), y.checked_sub(1));
        let down = vertical_at(Some(x), y.checked_add(1));
        let left = horizontal_at(x.checked_sub(1), Some(y));
        let right = horizontal_at(x.checked_add(1), Some(y));
        let glyph = if cell.vertical && cell.horizontal {
            match (up, down, left, right) {
                (true, true, true, true) => '┼',
                (true, true, false, true) => '├',
                (true, true, true, false) => '┤',
                (false, true, true, true) => '┬',
                (true, false, true, true) => '┴',
                (true, true, _, _) => '│',
                (_, _, true, true) => '─',
                _ if cell.vertical => '│',
                _ => '─',
            }
        } else if cell.vertical {
            '│'
        } else {
            '─'
        };
        let touches_active = rects.iter().any(|r| {
            if r.window != active_wid {
                return false;
            }
            let right = r.x.saturating_add(r.width);
            let bottom = r.y.saturating_add(r.height);
            if cell.vertical && (x == r.x.saturating_sub(1) || x == right) && y >= r.y && y < bottom
            {
                return true;
            }
            if cell.horizontal
                && (y == r.y.saturating_sub(1) || y == bottom)
                && x >= r.x
                && x < right
            {
                return true;
            }
            false
        });
        let style = if touches_active {
            focused_style
        } else {
            unfocused_style
        };
        ui::put_cell(buf, area, x, y, glyph, style);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_floating_terminal(
    buf: &mut RenderBuffer,
    area: Rect,
    panel: Rect,
    editor: &Editor,
    terminals: &TerminalManager,
    cell_px: Option<(u32, u32)>,
    graphics_any: bool,
    focused: bool,
    cursor_out: &mut Option<(u16, u16)>,
    placements: &mut Vec<PlacementSpec>,
) {
    let Some(view) = editor.floating_terminal() else {
        return;
    };
    if !view.visible || panel.width < 2 || panel.height < 2 {
        return;
    }
    let terminal_ui = &editor.ui_config().terminal;
    let title = if view.exited {
        format!("Terminal {} · exited · Ctrl-\\ reopen", view.instance)
    } else {
        format!("Terminal {} · {}", view.instance, view.name)
    };
    let footer = if view.exited {
        "Ctrl-\\ hides · Ctrl-\\ again restarts · :TerminalClose closes"
    } else {
        "Ctrl-\\ hides (process stays alive) · :TerminalClose closes"
    };
    let terminal_bg = ui::option_color(&terminal_ui.background);
    let spec = CardSpec::new(
        &title,
        BorderKind::parse(&terminal_ui.border),
        ui::color_from_spec(&terminal_ui.border_color),
        ui::color_from_spec(&terminal_ui.title_color),
        terminal_bg,
    )
    .footer(footer, ui::color_from_spec("gray"))
    .padding(Padding::none())
    .focus(if focused {
        FocusState::Focused
    } else {
        FocusState::Unfocused
    })
    .inactive_colors(Color::Gray, Color::Gray);
    let chrome = ui::render_card(buf, area, panel, &spec);
    let content = chrome.body;
    if content.width == 0 || content.height == 0 {
        return;
    }

    let snap = terminals.snapshot(view.terminal_id);
    match &snap {
        Some(s) => {
            render_terminal_grid(buf, content, s);
            if focused {
                if let Some((cr, cc)) = s.cursor {
                    let max_x = content.x.saturating_add(content.width.saturating_sub(1));
                    let max_y = content.y.saturating_add(content.height.saturating_sub(1));
                    let cx = content.x.saturating_add(cc).min(max_x);
                    let cy = content.y.saturating_add(cr).min(max_y);
                    *cursor_out = Some((cx, cy));
                }
            }
            if graphics_any && s.scrollback_offset == 0 {
                collect_placements(placements, view.terminal_id, s, content, cell_px, terminals);
            }
        }
        None => {
            let text = if view.exited {
                "[Terminal exited]"
            } else {
                "[Terminal starting...]"
            };
            let style = Style::default()
                .fg(Color::DarkGray)
                .bg(terminal_bg.unwrap_or(Color::Reset))
                .add_modifier(Modifier::DIM);
            write_str(
                buf,
                content.x,
                content.y,
                content.width as usize,
                text,
                style,
            );
        }
    }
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
fn render_directory_text(
    buf: &mut RenderBuffer,
    buffer: &Buffer,
    content: Rect,
    opts: &Options,
    is_active: bool,
    top_line: usize,
    cursor_pos: Cursor,
    cursor_out: &mut Option<(u16, u16)>,
) {
    let model = buffer.directory_model();
    let line_count = buffer.line_count();
    let show_gutter = opts.number || opts.relativenumber;
    let num_width = digits(line_count.max(1));
    let gutter_w = if show_gutter { num_width + 1 } else { 0 };
    let content_w = content.width as usize;
    let gutter_cells = gutter_w.min(content_w);
    let text_x = content
        .x
        .saturating_add(gutter_w.min(u16::MAX as usize) as u16);
    let inner_w = content_w.saturating_sub(gutter_w);
    let show_icon = inner_w >= 18;
    let show_mtime = inner_w >= 68;
    let show_perms = inner_w >= 48;
    let show_size = inner_w >= 32;
    let icon_w = if show_icon { 2usize } else { 0 };
    let mut meta_total = 0usize;
    if show_size {
        meta_total += 9;
    }
    if show_perms {
        meta_total += 10;
    }
    if show_mtime {
        meta_total += 17;
    }
    let name_w = inner_w
        .saturating_sub(icon_w)
        .saturating_sub(meta_total)
        .max(1);
    let name_x = text_x.saturating_add(icon_w as u16);
    let tabstop = opts.tabstop.max(1);
    let cursor_bg = Style::default().bg(Color::Rgb(28, 31, 48));
    let muted = Style::default().fg(Color::DarkGray);
    for row in 0..content.height {
        let line_idx = top_line.saturating_add(row as usize);
        if line_idx >= line_count {
            break;
        }
        let y = content.y.saturating_add(row);
        let is_cursor_line = is_active && line_idx == cursor_pos.line && content.width > 0;
        if is_cursor_line {
            fill_row(buf, content, y, content.x, content.width, cursor_bg);
        }
        let line = buffer.line(line_idx).unwrap_or_default();
        let entry = model.and_then(|model| model.entry_for_line(&line));
        if show_gutter && gutter_cells > 0 {
            let num = if opts.number && opts.relativenumber {
                if line_idx == cursor_pos.line {
                    line_idx.saturating_add(1)
                } else {
                    line_idx.abs_diff(cursor_pos.line)
                }
            } else if opts.number {
                line_idx.saturating_add(1)
            } else if line_idx == cursor_pos.line {
                0
            } else {
                line_idx.abs_diff(cursor_pos.line)
            };
            let label = format!("{:>width$} ", num, width = num_width);
            let gstyle = if line_idx == cursor_pos.line {
                Style::default()
                    .fg(Color::Gray)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::DarkGray)
            };
            write_str(buf, content.x, y, gutter_cells, &label, gstyle);
        }
        if show_icon {
            let (icon, icon_color) = match entry {
                Some(entry) => {
                    let color = if entry.kind.is_dir() {
                        Color::Cyan
                    } else if entry.kind.is_symlink() {
                        Color::Magenta
                    } else {
                        Color::Green
                    };
                    (entry.icon(), color)
                }
                None if line.ends_with('/') => ("▸", Color::Cyan),
                None if line.ends_with('@') => ("↪", Color::Magenta),
                None => ("·", Color::Green),
            };
            let mut icon_style = Style::default().fg(icon_color);
            if is_cursor_line {
                icon_style = icon_style.bg(Color::Rgb(28, 31, 48));
            }
            write_str(
                buf,
                content.x.saturating_add(gutter_cells as u16),
                y,
                2,
                icon,
                icon_style,
            );
        }
        let mut name_style = Style::default();
        if entry.is_some_and(|entry| entry.hidden) {
            name_style = name_style.fg(Color::DarkGray);
        }
        if entry.is_some_and(|entry| entry.readonly) {
            name_style = name_style.fg(Color::Yellow);
        }
        if is_cursor_line {
            name_style = name_style
                .bg(Color::Rgb(28, 31, 48))
                .add_modifier(Modifier::BOLD);
        }
        write_str(buf, name_x, y, name_w, &line, name_style);
        if meta_total > 0 {
            let mut mx = name_x.saturating_add(name_w as u16).saturating_add(1);
            let meta_style = if is_cursor_line {
                muted.bg(Color::Rgb(28, 31, 48))
            } else {
                muted
            };
            if let Some(entry) = entry {
                if show_size {
                    let text = entry.size_display();
                    let padded = format!("{:>8}", text);
                    write_str(buf, mx, y, 8, padded.trim_end(), meta_style);
                    mx = mx.saturating_add(9);
                }
                if show_perms {
                    write_str(buf, mx, y, 9, entry.permissions_display(), meta_style);
                    mx = mx.saturating_add(10);
                }
                if show_mtime {
                    let modified = entry.modified_display();
                    write_str(buf, mx, y, 16, &modified, meta_style);
                }
            } else {
                let pending = if line.is_empty() { "empty" } else { "unsaved" };
                write_str(
                    buf,
                    mx,
                    y,
                    inner_w.saturating_sub(icon_w + name_w),
                    pending,
                    Style::default().fg(Color::Yellow),
                );
            }
        }
    }
    if is_active && content.width > 0 && content.height > 0 {
        let row = cursor_pos.line.saturating_sub(top_line);
        if (row as u16) < content.height {
            let line = buffer.line(cursor_pos.line).unwrap_or_default();
            let mut display_col = 0usize;
            for ch in line.chars().take(cursor_pos.col) {
                if ch == '\t' {
                    display_col += tabstop - (display_col % tabstop);
                } else {
                    display_col += UnicodeWidthChar::width(ch).unwrap_or(0);
                }
            }
            let max_name_x = name_x.saturating_add(name_w.saturating_sub(1) as u16);
            let x = name_x
                .saturating_add(display_col.min(name_w.saturating_sub(1)) as u16)
                .min(max_name_x)
                .min(content.right().saturating_sub(1));
            let y = content.y.saturating_add(row as u16);
            *cursor_out = Some((x, y));
        }
    }
    let used_rows = line_count
        .saturating_sub(top_line)
        .min(content.height as usize);
    if used_rows < content.height as usize
        && inner_w > 0
        && !model.is_some_and(|m| !m.entries.is_empty())
    {
        let style = Style::default()
            .fg(Color::DarkGray)
            .add_modifier(Modifier::DIM);
        if let Some(model) = model {
            if model.entries.is_empty() {
                write_str(buf, text_x, content.y, inner_w, "[empty directory]", style);
            }
        }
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
    let multi_selections = editor.multicursor_selections();
    let multi_cursors = editor.multicursor_cursors();
    let multi_primary = editor.current_window().cursor();
    let match_brackets = if opts.showmatch && is_active && mode != Mode::CommandLine {
        matching_bracket_pair(buffer, cursor_pos)
    } else {
        None
    };
    let syntax_enabled = opts.syntax;
    let folds_enabled = opts.foldenable;
    let mut row_cursor: u16 = 0;
    let mut cursor_line_start: Option<u16> = None;
    let mut line_idx = top_line;
    if folds_enabled {
        line_idx = buffer.snap_to_visible_line(line_idx, true);
    }

    while row_cursor < content.height && line_idx < line_count {
        let current_line = line_idx;
        if current_line == cursor_pos.line {
            cursor_line_start = Some(row_cursor);
        }
        let line = buffer.line(current_line).unwrap_or_default();
        let search = editor.search_highlight(buffer_id, current_line);
        let syntax_spans = if syntax_enabled {
            buffer.syntax_line_spans(current_line)
        } else {
            Vec::new()
        };
        let closed_fold = if folds_enabled {
            buffer.closed_fold_at(current_line)
        } else {
            None
        };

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
            let hit_match = match_brackets.is_some_and(|(a, b)| {
                (a.line == current_line && char_start <= a.col && a.col < char_end)
                    || (b.line == current_line && char_start <= b.col && b.col < char_end)
            });
            let syntax_group = syntax_spans
                .iter()
                .find(|(s, e, _)| *s < char_end && *e > char_start)
                .map(|(_, _, group)| *group);
            let multi_selected = multi_selections.iter().any(|(start, end)| {
                if current_line < start.line || current_line > end.line {
                    return false;
                }
                let after_start = current_line > start.line || char_start >= start.col;
                let before_end = current_line < end.line || char_start <= end.col;
                after_start && before_end
            });
            let multi_cursor = multi_cursors.len() > 1
                && multi_cursors.iter().any(|cursor| {
                    cursor != &multi_primary
                        && cursor.line == current_line
                        && cursor.col >= char_start
                        && cursor.col < char_end
                });
            if selected || multi_selected {
                visual_style
            } else if hit_search {
                search_style
            } else if hit_match {
                Style::default()
                    .fg(Color::LightCyan)
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
            } else if multi_cursor {
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Yellow)
                    .add_modifier(Modifier::BOLD)
            } else if let Some(group) = syntax_group {
                syntax_style(group)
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

        if let Some(fold) = closed_fold {
            let hidden = fold.end_line.saturating_sub(fold.start_line);
            if row_cursor < content.height {
                let y = content.y.saturating_add(row_cursor);
                let marker = format!("  ▸ [folded: {hidden} lines]");
                let marker_style = Style::default()
                    .fg(Color::LightCyan)
                    .add_modifier(Modifier::BOLD);
                let marker_w = write_str(buf, text_x, y, text_w, &marker, marker_style);
                let summary = buffer.fold_summary(fold);
                if !summary.is_empty() && marker_w < text_w {
                    let remaining = text_w - marker_w;
                    let summary_text = format!("  {summary}");
                    let summary_style = Style::default().fg(Color::Gray);
                    let x = text_x.saturating_add(marker_w as u16);
                    write_str(buf, x, y, remaining, &summary_text, summary_style);
                }
                row_cursor = row_cursor.saturating_add(1);
            }
        }

        if row_cursor >= content.height {
            break;
        }
        if let Some(fold) = closed_fold {
            line_idx = fold.end_line.saturating_add(1);
        } else {
            line_idx = line_idx.saturating_add(1);
        }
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

/// Render the single global statusline at the absolute bottom row of the
/// editor viewport. Floating cards never embed their own statusline; the model
/// follows the active editor/terminal context and shows macro recording.
fn render_global_statusline(
    buf: &mut RenderBuffer,
    area: Rect,
    status: Rect,
    editor: &Editor,
    terminals: &TerminalManager,
) {
    if status.width == 0 || status.height == 0 {
        return;
    }
    let terminal_context = |snap: &TerminalSnapshot| {
        if snap.scrollback_offset > 0 {
            "[Terminal SCROLL]".to_string()
        } else {
            "[Terminal]".to_string()
        }
    };
    let (model, context) = if let Some(view) = editor.floating_terminal() {
        let context = terminals
            .snapshot(view.terminal_id)
            .map(|snap| terminal_context(&snap));
        (editor.floating_terminal_statusline_model(), context)
    } else {
        let model = editor.statusline_model(editor.active_window_id());
        let active_buffer_id = editor.current_window().buffer_id();
        let context = editor
            .buffer(active_buffer_id)
            .and_then(|buffer| buffer.terminal_id())
            .and_then(|tid| terminals.snapshot(tid))
            .map(|snap| terminal_context(&snap));
        (model, context)
    };
    let Some(mut model) = model else {
        return;
    };
    if let Some(register) = editor.macro_recording() {
        model.mode_label = format!("{} ● REC @{register}", model.mode_label);
    }
    crate::statusline::render_statusline(
        buf,
        area,
        status,
        &model,
        editor.statusline_config(),
        true,
        context.as_deref(),
    );
}

fn render_overlay(
    buf: &mut RenderBuffer,
    area: Rect,
    popup: Rect,
    overlay: &Overlay,
    ui_config: &UiConfig,
    palette: &UiPalette,
    focused: bool,
) {
    if popup.width == 0 || popup.height == 0 {
        return;
    }
    let spec = CardSpec::new(
        overlay.title.trim(),
        BorderKind::parse(&ui_config.popup.border),
        palette.border,
        palette.title,
        palette.popup_background,
    )
    .footer("j/k scroll · q/Esc close", palette.muted)
    .padding(Padding::horizontal(1))
    .focus(if focused {
        FocusState::Focused
    } else {
        FocusState::Unfocused
    })
    .inactive_colors(palette.inactive, palette.inactive);
    let chrome = ui::render_card(buf, area, popup, &spec);
    let content = chrome.body;
    if content.width == 0 || content.height == 0 {
        return;
    }
    let lines = overlay.wrapped_lines(content.width as usize);
    for i in 0..content.height {
        let line_idx = overlay.scroll.saturating_add(i as usize);
        if let Some(line) = lines.get(line_idx) {
            ui::put_text(
                buf,
                area,
                content.x,
                content.y.saturating_add(i),
                content.width as usize,
                line,
                Style::default(),
            );
        }
    }
}

fn render_finder(
    buf: &mut RenderBuffer,
    area: Rect,
    popup: Rect,
    finder: &FinderDisplay,
    ui_config: &UiConfig,
    palette: &UiPalette,
    focused: bool,
) -> Option<(u16, u16)> {
    if popup.width == 0 || popup.height == 0 {
        return None;
    }
    let finder_cfg = &ui_config.finder;
    let title = if finder.loading {
        format!("Find {} (searching…)", finder.kind_label)
    } else {
        format!("Find {}", finder.kind_label)
    };
    let show_preview =
        finder.preview_enabled && finder_cfg.preview && popup.width >= 64 && popup.height >= 10;
    let footer = if show_preview {
        format!(
            "{} results · ↑/↓ select · PgUp/PgDn preview · Enter open · Esc cancel",
            finder.result_count
        )
    } else {
        format!(
            "{} results · ↑/↓/Tab select · Enter open · Ctrl-U clear · Esc cancel",
            finder.result_count
        )
    };
    let spec = CardSpec::new(
        &title,
        BorderKind::parse(&finder_cfg.border),
        ui::color_from_spec(&finder_cfg.border_color),
        ui::color_from_spec(&finder_cfg.title_color),
        ui::option_color(&finder_cfg.background),
    )
    .footer(&footer, palette.muted)
    .padding(Padding::horizontal(1))
    .focus(if focused {
        FocusState::Focused
    } else {
        FocusState::Unfocused
    })
    .inactive_colors(palette.inactive, palette.inactive);
    let chrome = ui::render_card(buf, area, popup, &spec);
    let body = chrome.body;
    if body.width == 0 || body.height < 3 {
        return None;
    }
    let bg = ui::option_color(&finder_cfg.background)
        .or(palette.popup_background)
        .unwrap_or(Color::Reset);
    let accent = Style::default()
        .fg(palette.title)
        .bg(bg)
        .add_modifier(Modifier::BOLD);
    let dim = Style::default().fg(palette.muted).bg(bg);

    // Two-column Telescope-style layout: left input/results, right preview.
    // The preview is its own bordered sub-Card; its left border is also the
    // visible column separator.
    let (left_w, preview_rect) = if show_preview {
        let max_preview = body.width.saturating_sub(22);
        let preview_w = (((u32::from(body.width) * u32::from(finder_cfg.preview_width_percent))
            / 100) as u16)
            .max(20)
            .min(max_preview.max(1));
        let preview_w = preview_w.min(body.width.saturating_sub(1)).max(1);
        let left_w = body.width.saturating_sub(preview_w).max(1);
        (
            left_w,
            Some(Rect::new(
                body.x.saturating_add(left_w),
                body.y,
                preview_w,
                body.height,
            )),
        )
    } else {
        (body.width, None)
    };

    // Left: search input with real cursor and horizontal scrolling.
    let input_styles = ui::InputStyle {
        prefix_style: accent,
        text_style: Style::default().fg(Color::Reset).bg(bg),
        cursor_style: Style::default().fg(Color::Black).bg(Color::White),
    };
    let cursor = ui::render_input_line(
        buf,
        area,
        body.x,
        body.y,
        left_w as usize,
        "> ",
        &finder.query,
        finder.cursor,
        &input_styles,
    );
    let sep: String = "─".repeat(left_w as usize);
    write_str(
        buf,
        body.x,
        body.y.saturating_add(1),
        left_w as usize,
        &sep,
        dim,
    );

    let list_top = body.y.saturating_add(2);
    let visible_rows = body.bottom().saturating_sub(list_top) as usize;
    if visible_rows > 0 {
        if finder.rows.is_empty() {
            let text = finder.empty_text.clone().unwrap_or_else(|| {
                if finder.loading {
                    "Searching…".to_string()
                } else {
                    "No matches".to_string()
                }
            });
            write_str(buf, body.x, list_top, left_w as usize, &text, dim);
        } else {
            let selected = finder.selected.min(finder.rows.len().saturating_sub(1));
            let row_height = |row: &FinderRow| -> usize {
                if row.subtitle.is_empty() {
                    1
                } else {
                    2
                }
            };
            let mut start = selected;
            let mut needed = row_height(&finder.rows[selected]);
            while start > 0 {
                let previous = row_height(&finder.rows[start - 1]);
                if needed + previous > visible_rows {
                    break;
                }
                start -= 1;
                needed += previous;
            }
            let sel_fg = palette.selection_fg;
            let sel_bg = palette.selection_bg;
            let mut y = list_top;
            let list_bottom = body.bottom();
            for (offset, row) in finder.rows.iter().enumerate().skip(start) {
                let height = row_height(row) as u16;
                if y.saturating_add(height) > list_bottom {
                    break;
                }
                let is_selected = offset == selected;
                let base = if is_selected {
                    fill_row(
                        buf,
                        area,
                        y,
                        body.x,
                        left_w,
                        Style::default().fg(sel_fg).bg(sel_bg),
                    );
                    if height > 1 {
                        fill_row(
                            buf,
                            area,
                            y.saturating_add(1),
                            body.x,
                            left_w,
                            Style::default().fg(sel_fg).bg(sel_bg),
                        );
                    }
                    Style::default().fg(sel_fg).bg(sel_bg)
                } else {
                    Style::default().fg(Color::Reset).bg(bg)
                };
                let matched_style = if is_selected {
                    Style::default()
                        .fg(palette.title)
                        .bg(sel_bg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    accent
                };
                write_indexed_text(
                    buf,
                    area,
                    body.x,
                    y,
                    left_w as usize,
                    &row.title,
                    &row.indices,
                    base,
                    matched_style,
                );
                if !row.subtitle.is_empty() {
                    let sub_base = if is_selected {
                        Style::default().fg(sel_fg).bg(sel_bg)
                    } else {
                        Style::default().fg(palette.muted).bg(bg)
                    };
                    let sub_matched = if is_selected {
                        matched_style
                    } else {
                        Style::default()
                            .fg(palette.warning)
                            .bg(bg)
                            .add_modifier(Modifier::BOLD)
                    };
                    write_indexed_text(
                        buf,
                        area,
                        body.x.saturating_add(2),
                        y.saturating_add(1),
                        (left_w as usize).saturating_sub(2),
                        &row.subtitle,
                        &row.subtitle_indices,
                        sub_base,
                        sub_matched,
                    );
                }
                y = y.saturating_add(height);
            }
        }
    }

    // Right: bounded synchronized preview inside a visible bordered sub-panel.
    if let Some(preview_rect) = preview_rect {
        let preview = finder.preview.as_ref();
        let header = match preview {
            Some(preview) if !preview.title.is_empty() => {
                if preview.truncated {
                    format!("Preview · {} · truncated", preview.title)
                } else {
                    format!("Preview · {}", preview.title)
                }
            }
            Some(preview) if preview.loading => "Preview · loading…".to_string(),
            Some(_) => "Preview".to_string(),
            None => "Preview".to_string(),
        };
        let preview_bg = ui::option_color(&finder_cfg.background).or(palette.popup_background);
        let preview_spec = CardSpec::new(
            &header,
            BorderKind::parse(&finder_cfg.border),
            ui::color_from_spec(&finder_cfg.border_color),
            ui::color_from_spec(&finder_cfg.title_color),
            preview_bg,
        )
        .padding(Padding::none())
        .focus(FocusState::Unfocused)
        .inactive_colors(palette.inactive, palette.inactive);
        let preview_chrome = ui::render_card(buf, area, preview_rect, &preview_spec);
        let preview_area = preview_chrome.body;
        let preview_rows = preview_area.height as usize;
        if preview_area.width > 0 && preview_rows > 0 {
            match preview {
                None => {
                    ui::put_text(
                        buf,
                        area,
                        preview_area.x,
                        preview_area.y,
                        preview_area.width as usize,
                        "No preview",
                        dim,
                    );
                }
                Some(preview) if preview.lines.is_empty() => {
                    let message = preview.message.clone().unwrap_or_else(|| {
                        if preview.loading {
                            "Loading preview…".to_string()
                        } else {
                            "No preview".to_string()
                        }
                    });
                    ui::put_text(
                        buf,
                        area,
                        preview_area.x,
                        preview_area.y,
                        preview_area.width as usize,
                        &message,
                        dim,
                    );
                }
                Some(preview) => {
                    let max_start = preview.lines.len().saturating_sub(preview_rows);
                    let mut start = preview.scroll.min(max_start);
                    // On fresh selection/query (scroll 0) keep the focused grep
                    // line visible; explicit preview scrolling is respected.
                    if preview.scroll == 0 {
                        if let Some(focus) = preview.focused_line {
                            if focus < start {
                                start = focus;
                            } else if focus >= start + preview_rows {
                                start = focus.saturating_add(1).saturating_sub(preview_rows);
                            }
                        }
                    }
                    let number_width = preview
                        .lines
                        .iter()
                        .map(|line| digits(line.number))
                        .max()
                        .unwrap_or(1)
                        .max(1);
                    for (offset, line) in preview
                        .lines
                        .iter()
                        .enumerate()
                        .skip(start)
                        .take(preview_rows)
                    {
                        let y = preview_area.y.saturating_add((offset - start) as u16);
                        let mut x = preview_area.x;
                        let marker = if line.is_focus { "▌" } else { " " };
                        let marker_style = if line.is_focus { accent } else { dim };
                        ui::put_text(buf, area, x, y, 1, marker, marker_style);
                        x = x.saturating_add(1);
                        let number = format!("{:>width$} ", line.number, width = number_width);
                        let number_style = if line.is_focus { accent } else { dim };
                        ui::put_text(buf, area, x, y, number_width + 1, &number, number_style);
                        x = x.saturating_add(number_width as u16 + 1);
                        let text_w = preview_area
                            .width
                            .saturating_sub(1 + number_width as u16 + 1);
                        render_preview_text(
                            buf,
                            area,
                            x,
                            y,
                            text_w as usize,
                            line,
                            preview.selected_match.filter(|_| line.is_focus),
                            palette,
                            bg,
                        );
                    }
                }
            }
        }
    }
    cursor
}

#[allow(clippy::too_many_arguments)]
fn write_indexed_text(
    buf: &mut RenderBuffer,
    area: Rect,
    x: u16,
    y: u16,
    max_width: usize,
    text: &str,
    indices: &[u32],
    base: Style,
    matched: Style,
) {
    let mut used = 0usize;
    for (index, ch) in text.chars().enumerate() {
        let width = UnicodeWidthChar::width(ch).unwrap_or(0);
        if width == 0 {
            continue;
        }
        if used + width > max_width {
            break;
        }
        let style = if indices.contains(&(index as u32)) {
            matched
        } else {
            base
        };
        let mut encoded = [0u8; 4];
        let cell_x = x.saturating_add(used as u16);
        ui::put_text(
            buf,
            area,
            cell_x,
            y,
            width,
            ch.encode_utf8(&mut encoded),
            style,
        );
        used += width;
    }
}

/// Keep the selected match visible on long lines by scrolling horizontally
/// around the focused occurrence instead of truncating it off-screen.
fn preview_horizontal_skip(
    line: &crate::FinderPreviewLine,
    selected_match: Option<(usize, usize)>,
    max_width: usize,
) -> usize {
    let Some((start, end)) = selected_match else {
        return 0;
    };
    if max_width == 0 {
        return 0;
    }
    let total = line.text.chars().count();
    let start = start.min(total);
    let end = end.min(total);
    if end <= max_width {
        return 0;
    }
    let budget = max_width.saturating_sub(1);
    if budget == 0 {
        return start;
    }
    let match_len = end.saturating_sub(start).max(1).min(budget);
    let before = (budget.saturating_sub(match_len)) / 4;
    let mut skip = start.saturating_sub(before);
    if end.saturating_sub(skip) > budget {
        skip = end.saturating_sub(budget);
    }
    skip.min(start)
}

#[allow(clippy::too_many_arguments)]
fn render_preview_text(
    buf: &mut RenderBuffer,
    area: Rect,
    x: u16,
    y: u16,
    max_width: usize,
    line: &crate::FinderPreviewLine,
    selected_match: Option<(usize, usize)>,
    palette: &UiPalette,
    bg: Color,
) {
    let skip = preview_horizontal_skip(line, selected_match, max_width);
    let mut used = 0usize;
    if skip > 0 && max_width > 0 {
        let ellipsis_style = Style::default().fg(palette.muted).bg(bg);
        ui::put_text(buf, area, x, y, 1, "…", ellipsis_style);
        used = 1;
    }
    for (char_index, ch) in line.text.chars().enumerate() {
        if char_index < skip {
            continue;
        }
        let chars_to_draw: Vec<char> = if ch == '\t' { vec![' '; 4] } else { vec![ch] };
        let syntax_group = line
            .syntax
            .iter()
            .find(|span| char_index >= span.start && char_index < span.end)
            .map(|span| span.group);
        let mut style = syntax_style_opt(syntax_group).bg(bg);
        let in_any_match = line
            .matches
            .iter()
            .any(|(start, end)| char_index >= *start && char_index < *end);
        if in_any_match {
            style = style.fg(palette.warning).add_modifier(Modifier::BOLD);
        }
        if selected_match.is_some_and(|(start, end)| char_index >= start && char_index < end) {
            style = Style::default()
                .fg(palette.selection_fg)
                .bg(palette.warning)
                .add_modifier(Modifier::BOLD);
        }
        for draw in chars_to_draw {
            let width = UnicodeWidthChar::width(draw).unwrap_or(0);
            if width == 0 {
                continue;
            }
            if used + width > max_width {
                return;
            }
            let cell_x = x.saturating_add(used as u16);
            let mut encoded = [0u8; 4];
            ui::put_text(
                buf,
                area,
                cell_x,
                y,
                width,
                draw.encode_utf8(&mut encoded),
                style,
            );
            used += width;
        }
    }
}

fn syntax_style_opt(group: Option<HighlightGroup>) -> Style {
    match group {
        Some(group) => syntax_style(group),
        None => Style::default(),
    }
}

fn map_mode_label(mode: lugide_input::MapMode) -> &'static str {
    use lugide_input::MapMode;
    match mode {
        MapMode::Normal => "NORMAL",
        MapMode::Insert => "INSERT",
        MapMode::Visual => "VISUAL",
        MapMode::Cmdline => "COMMAND",
        MapMode::Terminal => "TERMINAL",
    }
}

/// Full-width bottom keymap guide derived from the live mapping registry.
/// It stays visible until the mapping resolves, is cancelled with Esc, or the
/// pending input context is abandoned (no inactivity timer).
fn render_key_hints(
    buf: &mut RenderBuffer,
    area: Rect,
    panel: &KeyHintsPanelLayout,
    hints: &KeyHintState,
    config: &KeyHintsUiConfig,
    palette: &UiPalette,
    focused: bool,
) {
    if panel.rect.width < 4 || panel.rect.height < 3 {
        return;
    }
    let background = if config.transparent {
        None
    } else {
        ui::option_color(&config.background).or(Some(Color::Rgb(28, 30, 46)))
    };
    let bg = background.unwrap_or(Color::Reset);
    let key_color = ui::color_from_spec(&config.key_color);
    let group_color = ui::color_from_spec(&config.group_color);
    let desc_color = ui::color_from_spec(&config.desc_color);
    let key_style = Style::default()
        .fg(key_color)
        .bg(bg)
        .add_modifier(Modifier::BOLD);
    let group_style = Style::default()
        .fg(group_color)
        .bg(bg)
        .add_modifier(Modifier::BOLD);
    let desc_style = Style::default().fg(desc_color).bg(bg);
    let separator_style = Style::default().fg(palette.muted).bg(bg);
    let spec = CardSpec::new(
        &panel.title,
        BorderKind::parse(&config.border),
        ui::color_from_spec(&config.border_color),
        key_color,
        background,
    )
    .footer(&panel.footer, palette.muted)
    .padding(Padding::horizontal(1))
    .focus(if focused {
        FocusState::Focused
    } else {
        FocusState::Unfocused
    })
    .inactive_colors(palette.inactive, palette.inactive);
    let chrome = ui::render_card(buf, area, panel.rect, &spec);
    let content = chrome.body;
    if content.width == 0 || content.height == 0 {
        return;
    }
    let entries = &hints.entries;
    if entries.is_empty() {
        return;
    }
    let cols = panel.cols.min(content.width as usize).max(1);
    let cell_w = (content.width as usize / cols).max(1);
    let desc_w = cell_w.saturating_sub(panel.key_w + 3).max(1);
    for row in 0..panel.visible_rows.min(content.height as usize) {
        let y = content.y.saturating_add(row as u16);
        for col in 0..cols {
            let idx = row * cols + col;
            if idx >= panel.visible_count.min(entries.len()) {
                break;
            }
            let entry = &entries[idx];
            let cell_x = content.x.saturating_add((col * cell_w) as u16);
            if col > 0 {
                let sep_x = cell_x.saturating_sub(1);
                if sep_x > content.x && sep_x < content.right() {
                    ui::put_cell(buf, area, sep_x, y, '│', separator_style);
                }
            }
            ui::put_text(
                buf,
                area,
                cell_x,
                y,
                panel.key_w,
                &entry.next_key,
                key_style,
            );
            let desc_x = cell_x.saturating_add(panel.key_w as u16).saturating_add(2);
            let available_to_sep = if col + 1 < cols {
                desc_w
            } else {
                (content.width as usize)
                    .saturating_sub(col * cell_w)
                    .saturating_sub(panel.key_w + 2)
            };
            if entry.group {
                let desc = format!("▸ {}", entry.description);
                ui::put_text(
                    buf,
                    area,
                    desc_x,
                    y,
                    available_to_sep.max(1),
                    &desc,
                    group_style,
                );
            } else {
                ui::put_text(
                    buf,
                    area,
                    desc_x,
                    y,
                    available_to_sep.max(1),
                    &entry.description,
                    desc_style,
                );
            }
        }
    }
}

fn render_prompt_popup(
    buf: &mut RenderBuffer,
    area: Rect,
    popup: Rect,
    editor: &Editor,
    palette: &UiPalette,
) -> Option<(u16, u16)> {
    if editor.mode() != Mode::CommandLine || popup.width == 0 || popup.height == 0 {
        return None;
    }
    let cl = editor.cmdline()?;
    let ui_config = editor.ui_config();
    let (enabled, border, border_color, title_color, background) = match cl.kind {
        CmdlineKind::Ex => {
            let config = &ui_config.cmdline;
            (
                config.enabled,
                config.border.as_str(),
                config.border_color.as_str(),
                config.title_color.as_str(),
                config.background.clone(),
            )
        }
        CmdlineKind::SearchForward | CmdlineKind::SearchBackward => {
            let config = &ui_config.search;
            (
                config.enabled,
                config.border.as_str(),
                config.border_color.as_str(),
                config.title_color.as_str(),
                config.background.clone(),
            )
        }
    };
    let bg = chrome_background(&background).unwrap_or(Color::Reset);
    if !enabled {
        ui::clear_rect(buf, area, popup, None, Color::Reset);
        let input_styles = ui::InputStyle {
            prefix_style: Style::default()
                .fg(ui::color_from_spec(title_color))
                .bg(bg)
                .add_modifier(Modifier::BOLD),
            text_style: Style::default().bg(bg),
            cursor_style: Style::default().fg(Color::Black).bg(Color::White),
        };
        return ui::render_input_line(
            buf,
            area,
            popup.x,
            popup.y,
            popup.width as usize,
            cl.prefix(),
            &cl.text,
            cl.cursor,
            &input_styles,
        );
    }
    let suggestions = if matches!(cl.kind, CmdlineKind::Ex) && ui_config.cmdline.show_completion {
        editor.cmdline_completions()
    } else {
        Vec::new()
    };
    let work_h = area.height.saturating_sub(1);
    let suggestion_rows = suggestions
        .len()
        .min(ui_config.cmdline.completion_rows)
        .min(work_h.saturating_sub(8).max(1) as usize);
    let is_search = !matches!(cl.kind, CmdlineKind::Ex);
    let show_feedback = is_search && ui_config.search.show_count;
    let title = match cl.kind {
        CmdlineKind::Ex => "Command",
        CmdlineKind::SearchForward => "Search · /",
        CmdlineKind::SearchBackward => "Search · ?",
    };
    let footer = if is_search {
        "Enter search · Esc cancel"
    } else {
        "Tab complete · Enter run · Esc cancel"
    };
    let spec = CardSpec::new(
        title,
        BorderKind::parse(border),
        ui::color_from_spec(border_color),
        ui::color_from_spec(title_color),
        chrome_background(&background),
    )
    .footer(footer, palette.muted)
    .padding(Padding::horizontal(1))
    .focus(FocusState::Focused)
    .inactive_colors(palette.inactive, palette.inactive);
    let chrome = ui::render_card(buf, area, popup, &spec);
    let content = chrome.body;
    if content.width == 0 || content.height == 0 {
        return None;
    }
    let bg = chrome_background(&background).unwrap_or(Color::Reset);
    let input_styles = ui::InputStyle {
        prefix_style: Style::default()
            .fg(ui::color_from_spec(title_color))
            .bg(bg)
            .add_modifier(Modifier::BOLD),
        text_style: Style::default().bg(bg),
        cursor_style: Style::default().fg(Color::Black).bg(Color::White),
    };
    let cursor = ui::render_input_line(
        buf,
        area,
        content.x,
        content.y,
        content.width as usize,
        cl.prefix(),
        &cl.text,
        cl.cursor,
        &input_styles,
    );
    if is_search {
        if show_feedback {
            let feedback_y = content.y.saturating_add(1);
            if let Some(feedback) = editor.cmdline_search_feedback() {
                let (text, color) = if let Some(error) = feedback.error {
                    (format!("Invalid pattern: {error}"), palette.error)
                } else if feedback.query.is_empty() {
                    ("Incremental search ready".to_string(), palette.muted)
                } else {
                    match feedback.matches.unwrap_or(0) {
                        0 => ("No matches".to_string(), palette.warning),
                        count => (
                            format!("{count} match{}", if count == 1 { "" } else { "es" }),
                            palette.success,
                        ),
                    }
                };
                ui::put_text(
                    buf,
                    area,
                    content.x,
                    feedback_y,
                    content.width as usize,
                    &text,
                    Style::default().fg(color).bg(bg),
                );
            }
        }
    } else if suggestion_rows > 0 {
        let current = cl.text.trim();
        let selected = suggestions
            .iter()
            .position(|suggestion| suggestion.eq_ignore_ascii_case(current));
        let start = selected
            .map(|index| index.saturating_sub(suggestion_rows.saturating_sub(1)))
            .unwrap_or(0)
            .min(suggestions.len().saturating_sub(suggestion_rows));
        for (offset, suggestion) in suggestions
            .iter()
            .skip(start)
            .take(suggestion_rows)
            .enumerate()
        {
            let index = start + offset;
            let y = content.y.saturating_add(1).saturating_add(offset as u16);
            let row_rect = Rect::new(content.x, y, content.width, 1);
            let is_selected = selected == Some(index);
            let row_bg = if is_selected {
                palette.selection_bg
            } else {
                bg
            };
            let row_fg = if is_selected {
                palette.selection_fg
            } else {
                Color::Reset
            };
            ui::clear_rect(buf, area, row_rect, Some(row_bg), row_fg);
            let style = Style::default()
                .fg(row_fg)
                .bg(row_bg)
                .add_modifier(if is_selected {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                });
            ui::put_text(
                buf,
                area,
                content.x,
                y,
                content.width as usize,
                &format!("  {suggestion}"),
                style,
            );
        }
    }
    cursor
}

fn chrome_background(background: &Option<String>) -> Option<Color> {
    background.as_deref().map(ui::color_from_spec)
}

fn render_confirm_popup(
    buf: &mut RenderBuffer,
    area: Rect,
    popup: Rect,
    editor: &Editor,
    palette: &UiPalette,
    focused: bool,
) {
    let Some(prompt) = editor.confirm_prompt() else {
        return;
    };
    let ui_config = editor.ui_config();
    let bg = palette.popup_background.unwrap_or(Color::Reset);
    if popup.width == 0 || popup.height == 0 {
        return;
    }
    let spec = CardSpec::new(
        "Confirm",
        BorderKind::parse(&ui_config.popup.border),
        palette.border,
        palette.warning,
        palette.popup_background,
    )
    .footer("y confirm · n cancel · Esc cancel", palette.muted)
    .padding(Padding::horizontal(1))
    .focus(if focused {
        FocusState::Focused
    } else {
        FocusState::Unfocused
    })
    .inactive_colors(palette.inactive, palette.inactive);
    let chrome = ui::render_card(buf, area, popup, &spec);
    let content = chrome.body;
    let lines = ui::wrap_text_natural(prompt.trim_end(), content.width.max(1) as usize);
    for (index, line) in lines.iter().enumerate() {
        let y = content.y.saturating_add(index as u16);
        if y >= content.bottom() {
            break;
        }
        ui::put_text(
            buf,
            area,
            content.x,
            y,
            content.width as usize,
            line,
            Style::default().fg(Color::Reset).bg(bg),
        );
    }
}

fn notification_color(level: MessageLevel, palette: &UiPalette) -> Color {
    match level {
        MessageLevel::Info => palette.info,
        MessageLevel::Success => palette.success,
        MessageLevel::Warning => palette.warning,
        MessageLevel::Error => palette.error,
    }
}

fn render_notifications(
    buf: &mut RenderBuffer,
    area: Rect,
    cards: &[NotificationCardLayout],
    editor: &Editor,
    palette: &UiPalette,
) {
    let config = &editor.ui_config().notifications;
    if !config.enabled || cards.is_empty() {
        return;
    }
    let border = BorderKind::parse(&config.border);
    let border_color = ui::color_from_spec(&config.border_color);
    let background = ui::option_color(&config.background);
    let bg = background.unwrap_or(Color::Reset);
    for card in cards {
        if card.rect.width == 0 || card.rect.height == 0 {
            continue;
        }
        let level_color = notification_color(card.level, palette);
        let spec = CardSpec::new(
            card.title.trim(),
            border,
            border_color,
            level_color,
            background,
        )
        .padding(Padding::horizontal(1))
        .focus(FocusState::Unfocused)
        .inactive_colors(border_color, level_color);
        let chrome = ui::render_card(buf, area, card.rect, &spec);
        let content = chrome.body;
        for (index, line) in card.lines.iter().enumerate() {
            let row_y = content.y.saturating_add(index as u16);
            if row_y >= content.bottom() {
                break;
            }
            ui::put_text(
                buf,
                area,
                content.x,
                row_y,
                content.width as usize,
                line,
                Style::default().fg(Color::Reset).bg(bg),
            );
        }
    }
}

fn matching_bracket_pair(buffer: &Buffer, cursor: Cursor) -> Option<(Cursor, Cursor)> {
    let line = buffer.line(cursor.line)?;
    let chars: Vec<char> = line.chars().collect();
    let ch = *chars.get(cursor.col)?;
    let (open, close, forward) = match ch {
        '(' => ('(', ')', true),
        '[' => ('[', ']', true),
        '{' => ('{', '}', true),
        ')' => ('(', ')', false),
        ']' => ('[', ']', false),
        '}' => ('{', '}', false),
        _ => return None,
    };
    let line_count = buffer.line_count();
    if forward {
        let mut depth = 0usize;
        for line_idx in cursor.line..line_count {
            let text = buffer.line(line_idx).unwrap_or_default();
            let start_col = if line_idx == cursor.line {
                cursor.col
            } else {
                0
            };
            for (col, c) in text.chars().enumerate().skip(start_col) {
                if c == open {
                    depth += 1;
                } else if c == close {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some((
                            cursor,
                            Cursor {
                                line: line_idx,
                                col,
                            },
                        ));
                    }
                }
            }
        }
    } else {
        let mut depth = 0usize;
        for line_idx in (0..=cursor.line).rev() {
            let text = buffer.line(line_idx).unwrap_or_default();
            let chars: Vec<char> = text.chars().collect();
            let end_col = if line_idx == cursor.line {
                (cursor.col + 1).min(chars.len())
            } else {
                chars.len()
            };
            for col in (0..end_col).rev() {
                let c = chars[col];
                if c == close {
                    depth += 1;
                } else if c == open {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some((
                            cursor,
                            Cursor {
                                line: line_idx,
                                col,
                            },
                        ));
                    }
                }
            }
        }
    }
    None
}

fn syntax_style(group: HighlightGroup) -> Style {
    match group {
        HighlightGroup::Keyword => Style::default()
            .fg(Color::Magenta)
            .add_modifier(Modifier::BOLD),
        HighlightGroup::Function => Style::default().fg(Color::Yellow),
        HighlightGroup::Type => Style::default().fg(Color::Cyan),
        HighlightGroup::String => Style::default().fg(Color::Green),
        HighlightGroup::Number => Style::default().fg(Color::LightMagenta),
        HighlightGroup::Comment => Style::default()
            .fg(Color::DarkGray)
            .add_modifier(Modifier::ITALIC),
        HighlightGroup::Constant => Style::default().fg(Color::LightYellow),
        HighlightGroup::Variable => Style::default().fg(Color::Reset),
        HighlightGroup::Operator => Style::default().fg(Color::LightRed),
        HighlightGroup::Punctuation => Style::default().fg(Color::Gray),
        HighlightGroup::Property => Style::default().fg(Color::LightCyan),
        HighlightGroup::Tag => Style::default().fg(Color::Red),
        HighlightGroup::Attribute => Style::default().fg(Color::Yellow),
        HighlightGroup::Escape => Style::default()
            .fg(Color::LightCyan)
            .add_modifier(Modifier::BOLD),
        HighlightGroup::Error => Style::default().fg(Color::Red),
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

fn write_str(
    buf: &mut RenderBuffer,
    x: u16,
    y: u16,
    max_width: usize,
    text: &str,
    style: Style,
) -> usize {
    if max_width == 0 {
        return 0;
    }
    let area = buf.area;
    if x < area.left() || x >= area.right() || y < area.top() || y >= area.bottom() {
        return 0;
    }
    let available = (area.right() - x) as usize;
    let limit = max_width.min(available);
    if limit == 0 {
        return 0;
    }
    let written = UnicodeWidthStr::width(text).min(limit);
    buf.set_stringn(x, y, text, limit, style);
    written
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FinderPreview, FinderPreviewHighlight, FinderPreviewLine, FinderRow};
    use lugide_core::keyhints::KeyHintEntry;
    use lugide_input::{KeyCode, KeyEvent, MapMode};
    use ratatui::buffer::Buffer as RenderBuffer;

    fn buffer_text(buffer: &RenderBuffer) -> String {
        let area = buffer.area;
        let mut out = String::new();
        for y in area.top()..area.bottom() {
            for x in area.left()..area.right() {
                if let Some(cell) = buffer.cell((x, y)) {
                    out.push_str(cell.symbol());
                }
            }
            out.push('\n');
        }
        out
    }

    fn render_hints_test(
        buffer: &mut RenderBuffer,
        area: Rect,
        hints: &KeyHintState,
        config: &KeyHintsUiConfig,
        palette: &UiPalette,
    ) {
        let mut manager = LayoutManager::new(area);
        let work = manager.work_area();
        let Some(panel) = layout_key_hints(&mut manager, work, hints, config) else {
            return;
        };
        render_key_hints(buffer, area, &panel, hints, config, palette, true);
    }

    #[test]
    fn key_hint_panel_renders_full_width_bottom_panel_and_clips_in_narrow_areas() {
        let hints = KeyHintState {
            mode: MapMode::Normal,
            prefix: "<Space>".to_string(),
            entries: vec![
                KeyHintEntry {
                    next_key: "?".to_string(),
                    remaining: "?".to_string(),
                    description: "Show available keymaps".to_string(),
                    group: false,
                },
                KeyHintEntry {
                    next_key: "f".to_string(),
                    remaining: "f".to_string(),
                    description: "+find".to_string(),
                    group: true,
                },
            ],
        };
        let ui = UiConfig::default();
        let palette = UiPalette::from_ui(&ui);
        for width in [120u16, 80, 40, 20] {
            let area = Rect::new(0, 0, width, 24);
            let mut buffer = RenderBuffer::empty(area);
            render_hints_test(&mut buffer, area, &hints, &ui.keyhints, &palette);
            let text = buffer_text(&buffer);
            assert!(text.contains("NORMAL"), "{width}: {text}");
            assert!(text.contains("<Space>"), "{width}: {text}");
            if width >= 80 {
                assert!(text.contains("Show available keymaps"), "{width}: {text}");
                assert!(text.contains("+find"), "{width}: {text}");
                assert!(text.contains("Esc cancels"), "{width}: {text}");
            } else {
                assert!(text.contains("+find"), "{width}: {text}");
            }
            // Anchored above the global statusline row and spans the width.
            let mut top_y = None;
            for y in 0..24 {
                if buffer.cell((0, y)).map(|c| c.symbol()) == Some("╭") {
                    top_y = Some(y);
                    break;
                }
            }
            let top_y = top_y.expect("panel top border");
            assert_eq!(buffer.cell((0, top_y)).unwrap().symbol(), "╭");
            assert_eq!(buffer.cell((width - 1, top_y)).unwrap().symbol(), "╮");
            // Bottom border sits at row 22; row 23 remains reserved for the
            // single global statusline.
            assert_eq!(buffer.cell((0, 22)).unwrap().symbol(), "╰");
            assert_eq!(buffer.cell((width - 1, 22)).unwrap().symbol(), "╯");
            assert_eq!(buffer.cell((0, 23)).unwrap().symbol(), " ");
            // Default key hints are transparent: no filled background color.
            for y in top_y..23 {
                for x in [0, width / 2, width - 1] {
                    let cell = buffer.cell((x, y)).unwrap();
                    assert_eq!(
                        cell.bg,
                        ratatui::style::Color::Reset,
                        "keyhint panel must stay transparent at ({x},{y})"
                    );
                }
            }
        }

        let tiny = Rect::new(0, 0, 8, 3);
        let mut small = RenderBuffer::empty(tiny);
        render_hints_test(&mut small, tiny, &hints, &ui.keyhints, &palette);
        // Tiny terminals degrade safely instead of panicking.
        let _ = buffer_text(&small);

        let mut disabled = UiConfig::default();
        disabled.keyhints.enabled = false;
        let disabled_palette = UiPalette::from_ui(&disabled);
        let mut hidden = RenderBuffer::empty(Rect::new(0, 0, 80, 24));
        render_hints_test(
            &mut hidden,
            Rect::new(0, 0, 80, 24),
            &hints,
            &disabled.keyhints,
            &disabled_palette,
        );
        assert!(!buffer_text(&hidden).contains("NORMAL"));
    }

    #[test]
    fn finder_popup_renders_two_columns_query_rows_preview_and_handles_empty_results() {
        let display = FinderDisplay {
            query: "oth".to_string(),
            cursor: 3,
            kind_label: "files".to_string(),
            result_count: 1,
            rows: vec![FinderRow {
                title: "other.txt".to_string(),
                subtitle: "/tmp/other.txt".to_string(),
                indices: vec![0, 1, 2],
                subtitle_indices: vec![0, 1, 2],
            }],
            selected: 0,
            loading: false,
            empty_text: None,
            preview_enabled: true,
            preview: Some(FinderPreview {
                title: "/tmp/other.txt".to_string(),
                first_line: 1,
                total_lines: 3,
                lines: vec![
                    FinderPreviewLine {
                        number: 1,
                        text: "fn other() {}".to_string(),
                        syntax: vec![FinderPreviewHighlight {
                            start: 0,
                            end: 2,
                            group: HighlightGroup::Keyword,
                        }],
                        matches: vec![(3, 6)],
                        is_focus: true,
                    },
                    FinderPreviewLine {
                        number: 2,
                        text: "// second".to_string(),
                        syntax: vec![],
                        matches: vec![],
                        is_focus: false,
                    },
                ],
                focused_line: Some(0),
                selected_match: Some((3, 6)),
                truncated: false,
                loading: false,
                message: None,
                scroll: 0,
            }),
        };
        let area = Rect::new(0, 0, 100, 30);
        let mut buffer = RenderBuffer::empty(area);
        let ui = UiConfig::default();
        let palette = UiPalette::from_ui(&ui);
        let mut manager = LayoutManager::new(area);
        let popup = manager
            .place_centered(
                SurfaceId::Finder,
                ui.finder.width_percent,
                ui.finder.height_percent,
                ui.finder.min_width,
                ui.finder.min_height,
                0,
            )
            .unwrap();
        render_finder(&mut buffer, area, popup, &display, &ui, &palette, true);
        let text = buffer_text(&buffer);
        assert!(text.contains("Find files"), "{text}");
        assert!(text.contains("> oth"), "{text}");
        assert!(text.contains("other.txt"), "{text}");
        assert!(text.contains("Preview"), "{text}");
        assert!(text.contains("fn other()"), "{text}");
        assert!(text.contains("second"), "{text}");
        assert!(text.contains('│'), "two columns missing divider: {text}");
        assert!(text.contains('▌'), "focus line marker missing: {text}");
        assert!(
            popup.width >= area.width * 8 / 10,
            "finder too narrow: {popup:?}"
        );
        assert!(
            popup.height >= area.height * 8 / 10,
            "finder too short: {popup:?}"
        );
        let mut highlighted_match = false;
        for y in area.top()..area.bottom() {
            for x in area.left()..area.right() {
                if let Some(cell) = buffer.cell((x, y)) {
                    if cell.symbol() == "o"
                        && cell.bg == palette.warning
                        && cell.fg == palette.selection_fg
                    {
                        highlighted_match = true;
                    }
                }
            }
        }
        assert!(
            highlighted_match,
            "selected preview match was not prominently highlighted"
        );

        let empty = FinderDisplay {
            query: String::new(),
            cursor: 0,
            kind_label: "buffers".to_string(),
            result_count: 0,
            rows: Vec::new(),
            selected: 0,
            loading: false,
            empty_text: Some("No matches".to_string()),
            preview: None,
            preview_enabled: true,
        };
        let small_area = Rect::new(0, 0, 40, 10);
        let mut small = RenderBuffer::empty(small_area);
        let mut small_manager = LayoutManager::new(small_area);
        let small_popup = small_manager
            .place_centered(SurfaceId::Finder, 88, 85, 20, 6, 0)
            .unwrap();
        render_finder(
            &mut small,
            small_area,
            small_popup,
            &empty,
            &ui,
            &palette,
            true,
        );
        let small_text = buffer_text(&small);
        assert!(small_text.contains("No matches"), "{small_text}");
        assert!(
            !small_text.contains("Preview"),
            "narrow layout hides preview: {small_text}"
        );
    }

    #[test]
    fn directory_buffer_renders_metadata_columns_and_narrow_fallback() {
        let dir = std::env::temp_dir().join(format!(
            "lugide-dir-render-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "hello").unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let mut editor = Editor::new(Options::default(), dir.clone());
        editor.open_files(std::slice::from_ref(&dir));
        let button = editor.current_buffer();
        assert!(button.is_directory());
        let opts = Options::default();
        let cursor = Cursor { line: 0, col: 0 };

        let area = Rect::new(0, 0, 100, 8);
        let mut buffer = RenderBuffer::empty(area);
        let mut cursor_out = None;
        render_directory_text(
            &mut buffer,
            editor.current_buffer(),
            area,
            &opts,
            true,
            0,
            cursor,
            &mut cursor_out,
        );
        let text = buffer_text(&buffer);
        assert!(text.contains("▸"), "{text}");
        assert!(text.contains("sub/"), "{text}");
        assert!(text.contains("·"), "{text}");
        assert!(text.contains("a.txt"), "{text}");
        assert!(text.contains("5 B"), "{text}");
        // Permission and modification columns are present on wide layouts.
        assert!(text.contains("r") && text.contains("-"), "{text}");
        assert!(text.contains("20"), "{text}");
        assert!(cursor_out.is_some());

        // Narrow layout hides lower-priority metadata columns without panicking.
        let narrow = Rect::new(0, 0, 24, 5);
        let mut small = RenderBuffer::empty(narrow);
        let mut small_cursor = None;
        render_directory_text(
            &mut small,
            editor.current_buffer(),
            narrow,
            &opts,
            true,
            0,
            cursor,
            &mut small_cursor,
        );
        let narrow_text = buffer_text(&small);
        assert!(narrow_text.contains("a.txt"), "{narrow_text}");
        assert!(!narrow_text.contains("20"), "{narrow_text}");
        assert!(small_cursor.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lugide-ui-test-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn press(editor: &mut Editor, key: lugide_input::KeyEvent) {
        editor.handle_key(key);
    }

    fn press_text(editor: &mut Editor, text: &str) {
        for ch in text.chars() {
            editor.handle_key(lugide_input::KeyEvent::char(ch));
        }
    }

    fn prompt_rect(area: Rect, editor: &Editor) -> Rect {
        FrameLayout::compute(area, editor, None, None, None)
            .prompt
            .expect("prompt layout rect")
    }

    #[test]
    fn command_and_search_prompts_use_shared_popup_layer_with_completion_and_feedback() {
        let dir = temp_dir("prompts");
        let file = dir.join("alpha.txt");
        std::fs::write(&file, "alpha one\nbeta two\nbeta three\n").unwrap();
        let mut editor = Editor::new(Options::default(), dir.clone());
        editor.open_files(std::slice::from_ref(&file));
        editor.set_view_sizes(&[(editor.active_window_id(), 80, 22)]);
        let ui = UiConfig::default();
        let palette = UiPalette::from_ui(&ui);

        press(&mut editor, lugide_input::KeyEvent::char(':'));
        press_text(&mut editor, "mes");
        let area = Rect::new(0, 0, 100, 30);
        let mut buffer = RenderBuffer::empty(area);
        let popup = prompt_rect(area, &editor);
        assert!(
            popup.y <= 2,
            "command popup must be top anchored: {popup:?}"
        );
        let cursor = render_prompt_popup(&mut buffer, area, popup, &editor, &palette);
        let text = buffer_text(&buffer);
        assert!(cursor.is_some());
        assert!(text.contains("Command"), "{text}");
        assert!(text.contains(":mes"), "{text}");
        assert!(text.contains("messages"), "{text}");
        assert!(text.contains("Tab complete"), "{text}");
        assert_eq!(
            buffer.cell((popup.x + 1, popup.y)).unwrap().bg,
            Color::Reset
        );

        // Long command lines scroll horizontally instead of losing the cursor.
        let mut long_editor = Editor::new(Options::default(), dir.clone());
        long_editor.open_files(std::slice::from_ref(&file));
        press(&mut long_editor, lugide_input::KeyEvent::char(':'));
        press_text(&mut long_editor, &"command".repeat(30));
        let narrow_area = Rect::new(0, 0, 40, 16);
        let mut narrow = RenderBuffer::empty(narrow_area);
        let narrow_rect = prompt_rect(narrow_area, &long_editor);
        assert!(render_prompt_popup(
            &mut narrow,
            narrow_area,
            narrow_rect,
            &long_editor,
            &palette
        )
        .is_some());
        let narrow_text = buffer_text(&narrow);
        assert!(narrow_text.contains("Command"));

        // Search popup shows query, count feedback, and incremental highlights.
        press(&mut editor, lugide_input::KeyEvent::plain(KeyCode::Esc));
        press(&mut editor, lugide_input::KeyEvent::char('/'));
        press_text(&mut editor, "beta");
        let mut search = RenderBuffer::empty(area);
        let search_rect = prompt_rect(area, &editor);
        assert!(search_rect.y <= 2, "search popup must be top anchored");
        assert!(render_prompt_popup(&mut search, area, search_rect, &editor, &palette).is_some());
        let search_text = buffer_text(&search);
        assert!(search_text.contains("Search · /"), "{search_text}");
        assert!(search_text.contains("/beta"), "{search_text}");
        assert!(search_text.contains("2 matches"), "{search_text}");
        assert_eq!(editor.current_window().cursor().line, 1);
        press(&mut editor, lugide_input::KeyEvent::plain(KeyCode::Esc));
        assert_eq!(editor.current_window().cursor().line, 0);
        assert!(editor.search_pattern().is_none());

        // Disabled popups remain top-anchored inline input (never the legacy
        // bottom command/message row).
        let mut disabled_ui = UiConfig::default();
        disabled_ui.cmdline.enabled = false;
        disabled_ui.search.enabled = false;
        editor.set_ui_config(disabled_ui.clone());
        let disabled_palette = UiPalette::from_ui(&disabled_ui);
        press(&mut editor, lugide_input::KeyEvent::char(':'));
        press_text(&mut editor, "mes");
        let mut disabled_buffer = RenderBuffer::empty(area);
        let disabled_rect = prompt_rect(area, &editor);
        assert_eq!(disabled_rect.y, 0);
        assert!(render_prompt_popup(
            &mut disabled_buffer,
            area,
            disabled_rect,
            &editor,
            &disabled_palette
        )
        .is_some());
        let disabled_text = buffer_text(&disabled_buffer);
        assert!(disabled_text.lines().next().unwrap_or("").contains(":mes"));
        assert!(!disabled_text.contains("Command"));
        press(&mut editor, lugide_input::KeyEvent::plain(KeyCode::Esc));
        press(&mut editor, lugide_input::KeyEvent::char('/'));
        let mut disabled_search = RenderBuffer::empty(area);
        let disabled_search_rect = prompt_rect(area, &editor);
        assert!(render_prompt_popup(
            &mut disabled_search,
            area,
            disabled_search_rect,
            &editor,
            &disabled_palette
        )
        .is_some());
        assert!(buffer_text(&disabled_search)
            .lines()
            .next()
            .unwrap_or("")
            .contains('/'));
        press(&mut editor, lugide_input::KeyEvent::plain(KeyCode::Esc));
        editor.set_ui_config(UiConfig::default());

        // Search backward uses the same prompt with its own title.
        press(&mut editor, lugide_input::KeyEvent::char('?'));
        press_text(&mut editor, "beta");
        let mut backward = RenderBuffer::empty(area);
        let backward_rect = prompt_rect(area, &editor);
        assert!(
            render_prompt_popup(&mut backward, area, backward_rect, &editor, &palette).is_some()
        );
        let backward_text = buffer_text(&backward);
        assert!(backward_text.contains("Search · ?"), "{backward_text}");
        assert!(backward_text.contains("?beta"), "{backward_text}");
        press(&mut editor, lugide_input::KeyEvent::plain(KeyCode::Esc));

        let mut custom = UiConfig::default();
        custom.search.position = "top".to_string();
        custom.search.border = "single".to_string();
        custom.search.show_count = false;
        custom.search.background = Some("#202030".to_string());
        custom.search.border_color = "magenta".to_string();
        editor.set_ui_config(custom.clone());
        press(&mut editor, lugide_input::KeyEvent::char('/'));
        press_text(&mut editor, "beta");
        let custom_palette = UiPalette::from_ui(&custom);
        let mut custom_buffer = RenderBuffer::empty(area);
        let custom_rect = prompt_rect(area, &editor);
        render_prompt_popup(
            &mut custom_buffer,
            area,
            custom_rect,
            &editor,
            &custom_palette,
        );
        let custom_text = buffer_text(&custom_buffer);
        assert!(custom_text.contains("┌"), "{custom_text}");
        assert!(custom_text.contains("Search · /"), "{custom_text}");
        assert!(!custom_text.contains("2 matches"), "{custom_text}");
        assert!(
            custom_text.lines().take(4).any(|line| line.contains('┌')),
            "top-positioned popup should start near the top: {custom_text}"
        );
        assert_eq!(
            custom_buffer
                .cell((custom_rect.x + 2, custom_rect.y + 2))
                .unwrap()
                .bg,
            Color::Rgb(0x20, 0x20, 0x30)
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn notifications_stack_by_level_render_full_text_and_respect_config() {
        let dir = temp_dir("notify");
        let mut editor = Editor::new(Options::default(), dir.clone());
        let ui = UiConfig::default();
        let palette = UiPalette::from_ui(&ui);
        press(&mut editor, lugide_input::KeyEvent::char('X')); // no-op, just keep normal
        editor.notify(MessageLevel::Info, "info message");
        editor.notify(MessageLevel::Success, "saved successfully");
        editor.notify(MessageLevel::Warning, "be careful");
        editor.notify(
            MessageLevel::Error,
            "E999: error with a long message that wraps across lines for readability",
        );
        let area = Rect::new(0, 0, 120, 30);
        let layout = FrameLayout::compute(area, &editor, None, None, None);
        let cards = layout.notifications;
        assert!(!cards.is_empty());
        let work = LayoutManager::new(area).work_area();
        let max_allowed = (u32::from(work.width) * 45 / 100) as u16;
        for card in &cards {
            assert!(
                card.rect.width <= max_allowed,
                "card too wide: {:?}",
                card.rect
            );
        }
        assert_eq!(cards[0].rect.y, 1, "default corner margin");
        // Compact short cards are narrower than long wrapped cards.
        let short = cards.iter().find(|c| c.title.contains("INFO")).unwrap();
        let long = cards.iter().find(|c| c.title.contains("ERROR")).unwrap();
        assert!(short.rect.width < long.rect.width);
        assert!(long.lines.len() > 1, "long text wraps instead of clipping");
        // Stacked cards do not overlap each other.
        for pair in cards.windows(2) {
            assert_eq!(pair[0].rect.bottom(), pair[1].rect.y, "compact spacing");
        }
        let mut buffer = RenderBuffer::empty(area);
        render_notifications(&mut buffer, area, &cards, &editor, &palette);
        let text = buffer_text(&buffer);
        for expected in [
            "INFO",
            "SUCCESS",
            "WARN",
            "ERROR",
            "saved successfully",
            "be careful",
        ] {
            assert!(text.contains(expected), "missing {expected}: {text}");
        }
        assert!(text.contains("E999: error"), "{text}");
        // Top-right default places notifications in the right half of the screen.
        let error_x = text
            .lines()
            .find(|line| line.contains("ERROR"))
            .and_then(|line| line.find("ERROR"))
            .unwrap_or(0);
        assert!(error_x > 50, "notifications should be top-right: {text}");

        // Narrow screens wrap within the width limit and keep the newest visible.
        let narrow = Rect::new(0, 0, 40, 12);
        let narrow_layout = FrameLayout::compute(narrow, &editor, None, None, None);
        let mut small = RenderBuffer::empty(narrow);
        render_notifications(
            &mut small,
            narrow,
            &narrow_layout.notifications,
            &editor,
            &palette,
        );
        let small_text = buffer_text(&small);
        assert!(small_text.contains("ERROR") || small_text.contains("WARN"));
        assert!(narrow_layout
            .notifications
            .iter()
            .all(|card| card.rect.right() <= 40));

        // Config: top-left positioning, max_visible, border, background, disabled.
        let mut custom = UiConfig::default();
        custom.notifications.position = "top_left".to_string();
        custom.notifications.max_visible = 1;
        custom.notifications.border = "double".to_string();
        custom.notifications.background = Some("#181820".to_string());
        editor.set_ui_config(custom.clone());
        let custom_palette = UiPalette::from_ui(&custom);
        let custom_layout = FrameLayout::compute(area, &editor, None, None, None);
        assert_eq!(custom_layout.notifications.len(), 1);
        assert_eq!(custom_layout.notifications[0].rect.x, 1);
        assert_eq!(custom_layout.notifications[0].rect.y, 1);
        let mut custom_buffer = RenderBuffer::empty(area);
        render_notifications(
            &mut custom_buffer,
            area,
            &custom_layout.notifications,
            &editor,
            &custom_palette,
        );
        let custom_text = buffer_text(&custom_buffer);
        assert!(custom_text.contains("ERROR"), "{custom_text}");
        assert!(
            !custom_text.contains("INFO"),
            "max_visible=1 shows newest only"
        );
        assert!(custom_text.contains('╔'));

        let mut disabled = UiConfig::default();
        disabled.notifications.enabled = false;
        editor.set_ui_config(disabled);
        let disabled_layout = FrameLayout::compute(area, &editor, None, None, None);
        assert!(disabled_layout.notifications.is_empty());
        let mut disabled_buffer = RenderBuffer::empty(area);
        render_notifications(
            &mut disabled_buffer,
            area,
            &disabled_layout.notifications,
            &editor,
            &palette,
        );
        assert!(!buffer_text(&disabled_buffer).contains("ERROR"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn overlay_and_confirm_use_shared_panel_config_and_wrap_long_messages() {
        let dir = temp_dir("overlay");
        let file = dir.join("alpha.txt");
        std::fs::write(&file, "alpha beta\n").unwrap();
        let mut editor = Editor::new(Options::default(), dir.clone());
        editor.open_files(std::slice::from_ref(&file));
        editor.set_view_sizes(&[(editor.active_window_id(), 80, 22)]);
        let mut ui = UiConfig::default();
        ui.popup.border = "double".to_string();
        editor.set_ui_config(ui.clone());
        let palette = UiPalette::from_ui(&ui);

        let long =
            "LONG_MESSAGE_PREFIX ".to_string() + &"detail ".repeat(35) + "LONG_MESSAGE_SUFFIX";
        let overlay = Overlay::new("Messages", long.clone());
        let area = Rect::new(0, 0, 100, 30);
        let mut buffer = RenderBuffer::empty(area);
        let layout = FrameLayout::compute(area, &editor, Some(&overlay), None, None);
        let overlay_rect = layout.overlay.expect("overlay rect");
        render_overlay(
            &mut buffer,
            area,
            overlay_rect,
            &overlay,
            &ui,
            &palette,
            true,
        );
        let text = buffer_text(&buffer);
        assert!(text.contains("Messages"));
        assert!(text.contains('╔'));
        assert!(text.contains("LONG_MESSAGE_PREFIX"));
        assert!(text.contains("j/k scroll"));
        let wrapped = overlay.wrapped_lines(80);
        assert!(wrapped.len() > 1);
        assert!(wrapped.join("").contains("LONG_MESSAGE_SUFFIX"));

        // Trigger a confirmation dialog via substitute confirm and verify shared chrome.
        press_text(&mut editor, ":s/alpha/omega/c");
        press(&mut editor, lugide_input::KeyEvent::plain(KeyCode::Enter));
        assert!(editor.confirm_prompt().is_some());
        let confirm_layout = FrameLayout::compute(area, &editor, None, None, None);
        let confirm_rect = confirm_layout.confirm.expect("confirm rect");
        let mut confirm = RenderBuffer::empty(area);
        render_confirm_popup(&mut confirm, area, confirm_rect, &editor, &palette, true);
        let confirm_text = buffer_text(&confirm);
        assert!(confirm_text.contains("Confirm"), "{confirm_text}");
        assert!(confirm_text.contains('╔'), "{confirm_text}");
        assert!(confirm_text.contains("replace with"), "{confirm_text}");
        press(&mut editor, lugide_input::KeyEvent::char('q'));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn matching_bracket_pair_finds_nested_pairs() {
        let path =
            std::env::temp_dir().join(format!("lugide-render-test-{}.txt", std::process::id()));
        std::fs::write(&path, "(a [b])").unwrap();
        let mut editor = Editor::new(Options::default(), std::env::temp_dir());
        editor.open_files(std::slice::from_ref(&path));
        let pair = matching_bracket_pair(editor.current_buffer(), Cursor { line: 0, col: 0 })
            .expect("matching bracket pair");
        assert_eq!(pair.0, Cursor { line: 0, col: 0 });
        assert_eq!(pair.1, Cursor { line: 0, col: 6 });
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn reusable_card_embeds_header_in_border_separates_body_and_footer_and_shows_focus() {
        let area = Rect::new(0, 0, 30, 8);
        let mut focused = RenderBuffer::empty(area);
        let spec = CardSpec::new(
            "Title",
            BorderKind::Rounded,
            Color::LightCyan,
            Color::Yellow,
            None,
        )
        .footer("hint text", Color::DarkGray)
        .padding(Padding::horizontal(1))
        .focus(FocusState::Focused);
        let layout = ui::render_card(&mut focused, area, area, &spec);
        assert_eq!(layout.outer, area);
        assert_eq!(layout.body.y, 1);
        assert_eq!(layout.body.height, 4);
        assert!(layout.footer.is_some());
        let text = buffer_text(&focused);
        assert!(text.contains("╭─ Title "));
        assert!(
            text.contains("—hint text") || text.contains("hint text"),
            "{text}"
        );
        assert_eq!(focused.cell((0, 0)).unwrap().symbol(), "╭");
        assert_eq!(focused.cell((0, 5)).unwrap().symbol(), "├");
        assert_eq!(focused.cell((29, 5)).unwrap().symbol(), "┤");
        assert_eq!(focused.cell((0, 7)).unwrap().symbol(), "╰");
        assert!(focused
            .cell((0, 0))
            .unwrap()
            .modifier
            .contains(Modifier::BOLD));

        // Unfocused cards keep a visible border with a plain subdued color,
        // never relying on SGR DIM (which can vanish on some terminals).
        let mut unfocused = RenderBuffer::empty(area);
        let mut unfocused_spec = spec.clone();
        unfocused_spec.focus = FocusState::Unfocused;
        unfocused_spec.inactive_border_color = Some(Color::Gray);
        unfocused_spec.inactive_title_color = Some(Color::Gray);
        ui::render_card(&mut unfocused, area, area, &unfocused_spec);
        let cell = unfocused.cell((0, 0)).unwrap();
        assert_eq!(cell.symbol(), "╭");
        assert!(!cell.modifier.contains(Modifier::DIM));
        assert!(!cell.modifier.contains(Modifier::BOLD));
        assert_eq!(cell.fg, Color::Gray);
        // With no explicit inactive color, the shared Card default remains a
        // visible gray border (not the focused color and not hidden).
        let mut default_unfocused = RenderBuffer::empty(area);
        let mut default_spec = spec.clone();
        default_spec.focus = FocusState::Unfocused;
        ui::render_card(&mut default_unfocused, area, area, &default_spec);
        let default_cell = default_unfocused.cell((0, 0)).unwrap();
        assert_eq!(default_cell.symbol(), "╭");
        assert_eq!(default_cell.fg, Color::Gray);
        assert!(!default_cell.modifier.contains(Modifier::DIM));
        assert!(!default_cell.modifier.contains(Modifier::BOLD));

        let mut plain = RenderBuffer::empty(Rect::new(0, 0, 12, 3));
        let no_chrome = CardSpec::new("", BorderKind::None, Color::Reset, Color::Reset, None);
        let plain_layout = ui::render_card(
            &mut plain,
            Rect::new(0, 0, 12, 3),
            Rect::new(0, 0, 12, 3),
            &no_chrome,
        );
        assert_eq!(plain_layout.body, Rect::new(0, 0, 12, 3));
    }

    #[test]
    fn layout_manager_reserves_statusline_resolves_collisions_and_releases_on_rebuild() {
        let screen = Rect::new(0, 0, 100, 30);
        let mut manager = LayoutManager::new(screen);
        assert_eq!(manager.statusline(), Rect::new(0, 29, 100, 1));
        assert_eq!(manager.work_area(), Rect::new(0, 0, 100, 29));
        let prompt = manager
            .place_top(SurfaceId::Prompt, 72, 5, UiPosition::Bottom, 1)
            .expect("top prompt");
        assert_eq!(prompt.y, 1, "legacy bottom position still anchors top");
        // Notification at top-right overlaps the prompt horizontally, so it
        // must be shifted down to the next collision-free row.
        let notification_x = 55;
        let notification = manager
            .place_avoiding_vertical(SurfaceId::Notifications, notification_x, 42, 3, 1)
            .expect("notification");
        assert!(notification.y >= prompt.bottom());
        assert!(!ui::rects_intersect(prompt, notification));
        assert!(notification.right() <= screen.right());
        let hints = manager
            .place_bottom_full_width(SurfaceId::KeyHints, 6)
            .expect("key hints");
        assert_eq!(hints.bottom(), manager.work_area().bottom());
        assert!(!ui::rects_intersect(hints, manager.statusline()));
        assert!(!ui::rects_intersect(hints, notification) || hints.y > notification.y);
        // A fresh manager after resize releases all previous reservations.
        let resized = Rect::new(0, 0, 80, 20);
        let mut next = LayoutManager::new(resized);
        assert!(next.placed_surfaces().is_empty());
        let terminal = next
            .place_centered(SurfaceId::FloatingTerminal, 80, 80, 32, 8, 0)
            .unwrap();
        assert!(terminal.y + terminal.height < resized.height);
        assert_eq!(next.statusline().y, 19);
    }

    #[test]
    fn frame_has_one_global_statusline_no_legacy_notification_row_and_no_modal_collisions() {
        let dir = temp_dir("frame-statusline");
        let file = dir.join("alpha.txt");
        std::fs::write(&file, "alpha one\nbeta two\n").unwrap();
        let mut editor = Editor::new(Options::default(), dir.clone());
        editor.open_files(std::slice::from_ref(&file));
        editor.set_view_sizes(&[(editor.active_window_id(), 100, 29)]);
        editor.notify(MessageLevel::Error, "E999: visible once");

        let area = Rect::new(0, 0, 100, 30);
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30))
            .expect("test terminal");
        let terminals = TerminalManager::new();
        let rects = editor.layout(100, 29);
        terminal
            .draw(|frame| {
                render_frame(
                    frame, &editor, &terminals, None, None, None, &rects, None, false,
                );
            })
            .expect("draw frame");
        let buffer = terminal.backend().buffer();
        let text = buffer_text(buffer);
        assert_eq!(text.matches("E999: visible once").count(), 1, "{text}");
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            !lines.last().unwrap_or(&"").contains("E999"),
            "statusline row must not duplicate notifications: {text}"
        );
        assert_eq!(
            text.matches("NORMAL").count(),
            1,
            "exactly one statusline mode block: {text}"
        );

        // Opening a command prompt and having a notification active must not
        // produce overlapping rectangles: the notification shifts below.
        press(&mut editor, lugide_input::KeyEvent::char(':'));
        press_text(&mut editor, "messages");
        let layout = FrameLayout::compute(area, &editor, None, None, None);
        let prompt = layout.prompt.expect("prompt");
        assert!(layout
            .notifications
            .iter()
            .all(|card| !ui::rects_intersect(prompt, card.rect)));

        // Floating terminal renders through the Card without an embedded
        // duplicate statusline; the single global statusline stays at bottom.
        editor.handle_key(lugide_input::KeyEvent::plain(KeyCode::Esc));
        editor.toggle_floating_terminal();
        let layout = FrameLayout::compute(area, &editor, None, None, None);
        let term_rect = layout.terminal.expect("terminal rect");
        assert!(
            term_rect.width >= 80,
            "terminal should be ~80% width: {term_rect:?}"
        );
        let rects = editor.layout(100, 29);
        terminal
            .draw(|frame| {
                render_frame(
                    frame, &editor, &terminals, None, None, None, &rects, None, false,
                );
            })
            .expect("draw terminal frame");
        let term_text = buffer_text(terminal.backend().buffer());
        assert_eq!(
            term_text.matches("TERMINAL").count(),
            1,
            "global-only statusline: {term_text}"
        );
        assert!(term_text.contains("Terminal 1"), "{term_text}");
        assert!(
            term_text.contains('╭'),
            "bordered card missing: {term_text}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn default_panels_have_visible_borders_and_focus_states_update() {
        let dir = temp_dir("borders");
        let file = dir.join("alpha.txt");
        std::fs::write(&file, "fn main() {}\n// second\n").unwrap();
        let mut editor = Editor::new(Options::default(), dir.clone());
        editor.open_files(std::slice::from_ref(&file));
        editor.set_view_sizes(&[(editor.active_window_id(), 100, 28)]);
        let ui = UiConfig::default();
        let palette = UiPalette::from_ui(&ui);
        let hints = KeyHintState {
            mode: MapMode::Normal,
            prefix: "(root)".to_string(),
            entries: vec![
                KeyHintEntry {
                    next_key: "g".to_string(),
                    remaining: "g".to_string(),
                    description: "g motions".to_string(),
                    group: true,
                },
                KeyHintEntry {
                    next_key: "v".to_string(),
                    remaining: "v".to_string(),
                    description: "Enter Visual mode".to_string(),
                    group: false,
                },
            ],
        };

        // Default Which-Key Card: visible border, focused bold cyan vs visible
        // unfocused gray border (never DIM-only).
        let area = Rect::new(0, 0, 100, 24);
        let mut manager = LayoutManager::new(area);
        let work_area = manager.work_area();
        let panel =
            layout_key_hints(&mut manager, work_area, &hints, &ui.keyhints).expect("keyhint panel");
        let mut focused = RenderBuffer::empty(area);
        render_key_hints(
            &mut focused,
            area,
            &panel,
            &hints,
            &ui.keyhints,
            &palette,
            true,
        );
        let cell = focused.cell((panel.rect.x, panel.rect.y)).unwrap();
        assert_eq!(cell.symbol(), "╭");
        assert_eq!(cell.fg, Color::LightCyan);
        assert!(cell.modifier.contains(Modifier::BOLD));
        let mut unfocused = RenderBuffer::empty(area);
        render_key_hints(
            &mut unfocused,
            area,
            &panel,
            &hints,
            &ui.keyhints,
            &palette,
            false,
        );
        let cell = unfocused.cell((panel.rect.x, panel.rect.y)).unwrap();
        assert_eq!(cell.symbol(), "╭");
        assert_eq!(cell.fg, Color::Gray);
        assert!(!cell.modifier.contains(Modifier::BOLD));
        assert!(!cell.modifier.contains(Modifier::DIM));

        // Default command and search panels have visible focused borders.
        for prefix in [":", "/"] {
            press_text(&mut editor, prefix);
            let rect = prompt_rect(area, &editor);
            let mut buffer = RenderBuffer::empty(area);
            let _ = render_prompt_popup(&mut buffer, area, rect, &editor, &palette);
            let cell = buffer.cell((rect.x, rect.y)).unwrap();
            assert_eq!(cell.symbol(), "╭", "prompt border missing for {prefix}");
            assert_eq!(cell.fg, Color::LightCyan);
            assert!(cell.modifier.contains(Modifier::BOLD));
            press(&mut editor, KeyEvent::plain(KeyCode::Esc));
        }

        // Default Finder outer Card + independently bordered preview sub-panel.
        let display = FinderDisplay {
            query: "a".to_string(),
            cursor: 1,
            kind_label: "files".to_string(),
            result_count: 1,
            rows: vec![FinderRow {
                title: "alpha.txt".to_string(),
                subtitle: "/tmp/alpha.txt".to_string(),
                indices: vec![0],
                subtitle_indices: vec![],
            }],
            selected: 0,
            loading: false,
            empty_text: None,
            preview_enabled: true,
            preview: Some(FinderPreview {
                title: "/tmp/alpha.txt".to_string(),
                first_line: 1,
                total_lines: 2,
                lines: vec![
                    FinderPreviewLine {
                        number: 1,
                        text: "fn main() {}".to_string(),
                        syntax: vec![],
                        matches: vec![],
                        is_focus: true,
                    },
                    FinderPreviewLine {
                        number: 2,
                        text: "// second".to_string(),
                        syntax: vec![],
                        matches: vec![],
                        is_focus: false,
                    },
                ],
                focused_line: Some(0),
                selected_match: None,
                truncated: false,
                loading: false,
                message: None,
                scroll: 0,
            }),
        };
        let finder_area = Rect::new(0, 0, 100, 30);
        let mut finder_manager = LayoutManager::new(finder_area);
        let popup = finder_manager
            .place_centered(
                SurfaceId::Finder,
                ui.finder.width_percent,
                ui.finder.height_percent,
                ui.finder.min_width,
                ui.finder.min_height,
                0,
            )
            .unwrap();
        let mut finder_buf = RenderBuffer::empty(finder_area);
        render_finder(
            &mut finder_buf,
            finder_area,
            popup,
            &display,
            &ui,
            &palette,
            true,
        );
        let outer = finder_buf.cell((popup.x, popup.y)).unwrap();
        assert_eq!(outer.symbol(), "╭");
        assert_eq!(outer.fg, Color::LightCyan);
        assert!(outer.modifier.contains(Modifier::BOLD));
        let inner_corners: Vec<_> = (0..finder_area.height)
            .flat_map(|y| (0..finder_area.width).map(move |x| (x, y)))
            .filter(|(x, y)| {
                finder_buf
                    .cell((*x, *y))
                    .is_some_and(|cell| cell.symbol() == "╭")
            })
            .collect();
        assert!(
            inner_corners.len() >= 2,
            "preview sub-panel border missing: {inner_corners:?}"
        );
        let preview_corner = inner_corners
            .iter()
            .find(|(x, y)| *x > popup.x && *y == popup.y + 1)
            .copied()
            .or_else(|| {
                inner_corners
                    .iter()
                    .copied()
                    .find(|(x, y)| (*x, *y) != (popup.x, popup.y))
            })
            .expect("preview border corner");
        let preview_cell = finder_buf.cell(preview_corner).unwrap();
        assert_eq!(preview_cell.fg, Color::Gray);
        assert!(!preview_cell.modifier.contains(Modifier::DIM));
        assert!(!preview_cell.modifier.contains(Modifier::BOLD));

        // Custom borders remain scoped and visible (finder single, overlay
        // double via popup config).
        let mut custom = UiConfig::default();
        custom.finder.border = "single".to_string();
        custom.finder.border_color = "magenta".to_string();
        custom.popup.border = "double".to_string();
        let custom_palette = UiPalette::from_ui(&custom);
        let mut custom_finder = RenderBuffer::empty(finder_area);
        render_finder(
            &mut custom_finder,
            finder_area,
            popup,
            &display,
            &custom,
            &custom_palette,
            true,
        );
        let custom_outer = custom_finder.cell((popup.x, popup.y)).unwrap();
        assert_eq!(custom_outer.symbol(), "┌");
        assert_eq!(custom_outer.fg, Color::Magenta);
        assert!(custom_outer.modifier.contains(Modifier::BOLD));

        // Notifications remain visible closed Cards even though they never
        // take keyboard focus.
        editor.notify(MessageLevel::Info, "border visibility notice");
        let notify_layout = FrameLayout::compute(finder_area, &editor, None, None, None);
        let notify_card = notify_layout
            .notifications
            .iter()
            .find(|card| card.title.contains("INFO"))
            .expect("notification card");
        let mut notify_buf = RenderBuffer::empty(finder_area);
        render_notifications(
            &mut notify_buf,
            finder_area,
            &notify_layout.notifications,
            &editor,
            &palette,
        );
        let notify_cell = notify_buf
            .cell((notify_card.rect.x, notify_card.rect.y))
            .unwrap();
        assert_eq!(notify_cell.symbol(), "╭");
        assert_eq!(notify_cell.fg, Color::LightCyan);
        assert!(!notify_cell.modifier.contains(Modifier::DIM));
        editor.dismiss_notifications();

        // Overlay and confirmation dialogs use visible focused/unfocused borders.
        let overlay = Overlay::new("Messages", "body line".to_string());
        let overlay_rect = Rect::new(5, 5, 40, 8);
        let mut ov_buf = RenderBuffer::empty(area);
        render_overlay(
            &mut ov_buf,
            area,
            overlay_rect,
            &overlay,
            &ui,
            &palette,
            true,
        );
        let ov = ov_buf.cell((overlay_rect.x, overlay_rect.y)).unwrap();
        assert_eq!(ov.symbol(), "╭");
        assert_eq!(ov.fg, Color::LightCyan);
        assert!(ov.modifier.contains(Modifier::BOLD));
        let mut ov_unfocused = RenderBuffer::empty(area);
        render_overlay(
            &mut ov_unfocused,
            area,
            overlay_rect,
            &overlay,
            &ui,
            &palette,
            false,
        );
        let ov = ov_unfocused.cell((overlay_rect.x, overlay_rect.y)).unwrap();
        assert_eq!(ov.symbol(), "╭");
        assert_eq!(ov.fg, Color::Gray);
        assert!(!ov.modifier.contains(Modifier::DIM));

        press_text(&mut editor, ":s/main/other/c");
        press(&mut editor, KeyEvent::plain(KeyCode::Enter));
        let confirm_layout = FrameLayout::compute(finder_area, &editor, None, None, None);
        let confirm_rect = confirm_layout.confirm.expect("confirm rect");
        let mut confirm_buf = RenderBuffer::empty(finder_area);
        render_confirm_popup(
            &mut confirm_buf,
            finder_area,
            confirm_rect,
            &editor,
            &palette,
            true,
        );
        let confirm_cell = confirm_buf.cell((confirm_rect.x, confirm_rect.y)).unwrap();
        assert_eq!(confirm_cell.symbol(), "╭");
        assert_eq!(confirm_cell.fg, Color::LightCyan);
        assert!(confirm_cell.modifier.contains(Modifier::BOLD));
        press(&mut editor, KeyEvent::char('n'));

        // Floating terminal Card: focused and unfocused borders are visible and
        // distinct; it is driven by actual focus passed from the layout.
        editor.toggle_floating_terminal();
        let terminal_layout = FrameLayout::compute(finder_area, &editor, None, None, None);
        let term_rect = terminal_layout.terminal.expect("terminal rect");
        let terminals = TerminalManager::new();
        let rects = editor.layout(100, 29);
        let mut frame_term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30))
            .expect("test terminal");
        frame_term
            .draw(|frame| {
                render_frame(
                    frame, &editor, &terminals, None, None, None, &rects, None, false,
                );
            })
            .expect("draw terminal");
        let term_cell = frame_term
            .backend()
            .buffer()
            .cell((term_rect.x, term_rect.y))
            .unwrap();
        assert_eq!(term_cell.symbol(), "╭");
        assert_eq!(term_cell.fg, Color::LightCyan);
        assert!(term_cell.modifier.contains(Modifier::BOLD));

        let mut unfocused_term = RenderBuffer::empty(finder_area);
        let mut cursor_out = None;
        let mut placements = Vec::new();
        render_floating_terminal(
            &mut unfocused_term,
            finder_area,
            term_rect,
            &editor,
            &terminals,
            None,
            false,
            false,
            &mut cursor_out,
            &mut placements,
        );
        let term_cell = unfocused_term.cell((term_rect.x, term_rect.y)).unwrap();
        assert_eq!(term_cell.symbol(), "╭");
        assert_eq!(term_cell.fg, Color::Gray);
        assert!(!term_cell.modifier.contains(Modifier::DIM));

        // Focus follows the actual active surface per frame: entering
        // command-line takes focus from Which-Key immediately, then returning
        // restores its focused border.
        let mut focus_editor = Editor::new(Options::default(), dir.clone());
        focus_editor.open_files(std::slice::from_ref(&file));
        focus_editor.set_view_sizes(&[(focus_editor.active_window_id(), 100, 28)]);
        let focus_area = Rect::new(0, 0, 100, 30);
        let draw_focus = |editor: &Editor,
                          hints: &KeyHintState|
         -> (RenderBuffer, Rect, Option<Rect>) {
            let layout = FrameLayout::compute(focus_area, editor, None, None, Some(hints));
            let kh = layout.keyhints.as_ref().map(|panel| panel.rect);
            let prompt = layout.prompt;
            let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30))
                .expect("test terminal");
            let rects = editor.layout(100, 29);
            let terminals = TerminalManager::new();
            terminal
                .draw(|frame| {
                    render_frame(
                        frame,
                        editor,
                        &terminals,
                        None,
                        None,
                        Some(hints),
                        &rects,
                        None,
                        false,
                    );
                })
                .expect("draw focus frame");
            let _ = &terminals;
            (
                terminal.backend().buffer().clone(),
                kh.expect("keyhint rect"),
                prompt,
            )
        };
        let (buf, kh_rect, _) = draw_focus(&focus_editor, &hints);
        let cell = buf.cell((kh_rect.x, kh_rect.y)).unwrap();
        assert_eq!(cell.symbol(), "╭");
        assert_eq!(cell.fg, Color::LightCyan);
        assert!(cell.modifier.contains(Modifier::BOLD));

        press(&mut focus_editor, KeyEvent::char(':'));
        let (buf, kh_rect, prompt_rect) = draw_focus(&focus_editor, &hints);
        let prompt_rect = prompt_rect.expect("prompt rect");
        let kh_cell = buf.cell((kh_rect.x, kh_rect.y)).unwrap();
        assert_eq!(kh_cell.symbol(), "╭");
        assert_eq!(kh_cell.fg, Color::Gray);
        assert!(!kh_cell.modifier.contains(Modifier::BOLD));
        assert!(!kh_cell.modifier.contains(Modifier::DIM));
        let prompt_cell = buf.cell((prompt_rect.x, prompt_rect.y)).unwrap();
        assert_eq!(prompt_cell.symbol(), "╭");
        assert_eq!(prompt_cell.fg, Color::LightCyan);
        assert!(prompt_cell.modifier.contains(Modifier::BOLD));

        press(&mut focus_editor, KeyEvent::plain(KeyCode::Esc));
        let (buf, kh_rect, _) = draw_focus(&focus_editor, &hints);
        let cell = buf.cell((kh_rect.x, kh_rect.y)).unwrap();
        assert_eq!(cell.symbol(), "╭");
        assert_eq!(cell.fg, Color::LightCyan);
        assert!(cell.modifier.contains(Modifier::BOLD));

        // Narrow terminal dimensions: borders stay intact and never corrupt
        // content/corners across finder, terminal, overlay.
        let narrow_area = Rect::new(0, 0, 24, 8);
        let mut narrow_manager = LayoutManager::new(narrow_area);
        let narrow_popup = narrow_manager
            .place_centered(SurfaceId::Finder, 88, 85, 24, 6, 0)
            .unwrap();
        let mut narrow_buf = RenderBuffer::empty(narrow_area);
        render_finder(
            &mut narrow_buf,
            narrow_area,
            narrow_popup,
            &FinderDisplay {
                query: String::new(),
                cursor: 0,
                kind_label: "files".to_string(),
                result_count: 0,
                rows: Vec::new(),
                selected: 0,
                loading: false,
                empty_text: Some("No matches".to_string()),
                preview_enabled: true,
                preview: None,
            },
            &ui,
            &palette,
            true,
        );
        assert_eq!(
            narrow_buf
                .cell((narrow_popup.x, narrow_popup.y))
                .unwrap()
                .symbol(),
            "╭"
        );
        assert_eq!(
            narrow_buf
                .cell((
                    narrow_popup.x + narrow_popup.width - 1,
                    narrow_popup.y + narrow_popup.height - 1
                ))
                .unwrap()
                .symbol(),
            "╯"
        );
        let mut narrow_term_editor = Editor::new(Options::default(), dir.clone());
        narrow_term_editor.toggle_floating_terminal();
        let narrow_layout =
            FrameLayout::compute(narrow_area, &narrow_term_editor, None, None, None);
        let narrow_term = narrow_layout.terminal.expect("narrow terminal rect");
        let mut narrow_term_buf = RenderBuffer::empty(narrow_area);
        let mut cursor_out = None;
        let mut placements = Vec::new();
        render_floating_terminal(
            &mut narrow_term_buf,
            narrow_area,
            narrow_term,
            &narrow_term_editor,
            &terminals,
            None,
            false,
            true,
            &mut cursor_out,
            &mut placements,
        );
        assert_eq!(
            narrow_term_buf
                .cell((narrow_term.x, narrow_term.y))
                .unwrap()
                .symbol(),
            "╭"
        );
        assert_eq!(
            narrow_term_buf
                .cell((
                    narrow_term.x + narrow_term.width - 1,
                    narrow_term.y + narrow_term.height - 1
                ))
                .unwrap()
                .symbol(),
            "╯"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn split_panes_render_visible_focus_aware_separators_and_survive_resize() {
        let dir = temp_dir("split-separators");
        let file = dir.join("split.txt");
        std::fs::write(&file, "split pane content\nsecond line\n").unwrap();
        let mut editor = Editor::new(Options::default(), dir.clone());
        editor.open_files(std::slice::from_ref(&file));
        editor.set_view_sizes(&[(editor.active_window_id(), 100, 29)]);

        editor.execute_ex_text("vsplit");
        let rects = editor.layout(100, 29);
        assert_eq!(rects.len(), 2);
        assert!(
            rects[0].x.saturating_add(rects[0].width).saturating_add(1) == rects[1].x
                || rects[1].x.saturating_add(rects[1].width).saturating_add(1) == rects[0].x,
            "vertical split must reserve one separator column: {rects:?}"
        );
        let gap_x = rects
            .iter()
            .map(|r| r.x.saturating_add(r.width))
            .find(|x| *x < 100)
            .unwrap();

        let draw = |editor: &mut Editor, w: u16, h: u16| -> (RenderBuffer, Vec<WindowRect>) {
            let area_h = h.saturating_sub(1).max(1);
            let rects = editor.layout(w, area_h);
            let sizes: Vec<_> = rects
                .iter()
                .map(|r| (r.window, r.width, r.height))
                .collect();
            editor.set_view_sizes(&sizes);
            let rects = editor.layout(w, area_h);
            let terminals = TerminalManager::new();
            let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h))
                .expect("test terminal");
            let rects_ref = &rects;
            terminal
                .draw(|frame| {
                    render_frame(
                        frame, editor, &terminals, None, None, None, rects_ref, None, false,
                    );
                })
                .expect("draw split frame");
            (terminal.backend().buffer().clone(), rects)
        };

        let (buf, _) = draw(&mut editor, 100, 30);
        let sep = buf.cell((gap_x, 2)).unwrap();
        assert_eq!(sep.symbol(), "│", "vertical split border missing");
        assert_eq!(sep.fg, Color::LightCyan);
        assert!(sep.modifier.contains(Modifier::BOLD));
        assert_eq!(
            buffer_text(&buf).matches("split pane content").count(),
            2,
            "both panes must still render their content"
        );

        // Split the active pane horizontally to create focused and unfocused
        // segments plus a junction between split panes.
        editor.execute_ex_text("split");
        let (buf, rects) = draw(&mut editor, 100, 30);
        assert_eq!(rects.len(), 3);
        let active = editor.active_window_id();
        let active_rect = rects.iter().find(|r| r.window == active).copied().unwrap();
        let other_rects: Vec<_> = rects
            .iter()
            .filter(|r| r.window != active)
            .copied()
            .collect();
        assert_eq!(other_rects.len(), 2);
        // The horizontal separator lies in the gap row within the split subtree.
        let horizontal_y = rects
            .iter()
            .find_map(|r| {
                let y = r.y.saturating_add(r.height);
                let has_below = rects.iter().any(|other| other.y == y.saturating_add(1));
                has_below.then_some(y)
            })
            .expect("horizontal split gap row");
        let horizontal = buf.cell((active_rect.x + 1, horizontal_y)).unwrap();
        assert_eq!(horizontal.symbol(), "─", "horizontal split border missing");
        assert_eq!(horizontal.fg, Color::LightCyan);
        assert!(horizontal.modifier.contains(Modifier::BOLD));

        // A vertical segment not touching the active pane is visible but
        // unfocused (gray, not bold, not DIM).
        let unfocused_y = other_rects
            .iter()
            .find(|r| {
                !ranges_touch_vertical(**r, active_rect)
                    && r.x > 0
                    && r.y >= horizontal_y.saturating_add(1)
            })
            .map(|r| r.y + 1)
            .or_else(|| {
                other_rects
                    .iter()
                    .filter(|r| !rects_touch(**r, active_rect))
                    .map(|r| r.y + 1)
                    .next()
            });
        if let Some(y) = unfocused_y {
            let cell = buf.cell((gap_x, y)).unwrap();
            assert_eq!(cell.symbol(), "│");
            assert_eq!(cell.fg, Color::Gray);
            assert!(!cell.modifier.contains(Modifier::BOLD));
            assert!(!cell.modifier.contains(Modifier::DIM));
        }

        // Junction cells connect the separator lines.
        let junction = buf
            .cell((gap_x, horizontal_y))
            .or_else(|| {
                buf.cell((
                    active_rect.x.saturating_add(active_rect.width),
                    horizontal_y,
                ))
            })
            .unwrap();
        assert!(
            matches!(junction.symbol(), "├" | "┤" | "┬" | "┴" | "┼" | "│" | "─"),
            "split junction border missing: {}",
            junction.symbol()
        );

        // Move focus down to the bottom pane: split segment focus styling
        // updates immediately based on actual active window.
        let before_focus = editor.active_window_id();
        editor.handle_key(KeyEvent::ctrl('w'));
        editor.handle_key(KeyEvent::char('j'));
        assert_ne!(
            before_focus,
            editor.active_window_id(),
            "Ctrl-W j should move active focus to a lower window"
        );
        let (buf, rects) = draw(&mut editor, 100, 30);
        let active = editor.active_window_id();
        let active_rect = rects.iter().find(|r| r.window == active).copied().unwrap();
        let active_sep_y = active_rect.y.saturating_add(1).min(
            active_rect
                .y
                .saturating_add(active_rect.height.saturating_sub(1)),
        );
        let active_sep = buf.cell((gap_x, active_sep_y)).unwrap();
        assert_eq!(active_sep.symbol(), "│");
        assert_eq!(active_sep.fg, Color::LightCyan);
        assert!(active_sep.modifier.contains(Modifier::BOLD));
        // A segment between two now-inactive panes switches to visible gray.
        if let Some(top_inactive) = rects
            .iter()
            .find(|r| r.window != active && r.y < active_rect.y)
            .copied()
        {
            let inactive_sep = buf.cell((gap_x, top_inactive.y + 1)).unwrap();
            assert_eq!(inactive_sep.symbol(), "│");
            assert_eq!(inactive_sep.fg, Color::Gray);
            assert!(!inactive_sep.modifier.contains(Modifier::BOLD));
        }

        // Narrow resize remains safe: panes do not overlap, gaps/borders remain.
        let (narrow_buf, narrow_rects) = draw(&mut editor, 40, 12);
        assert_eq!(narrow_rects.len(), 3);
        for a in &narrow_rects {
            assert!(a.x.saturating_add(a.width) <= 40);
            assert!(a.y.saturating_add(a.height) <= 11);
            for b in &narrow_rects {
                if a.window == b.window {
                    continue;
                }
                let overlaps = a.x < b.x.saturating_add(b.width)
                    && b.x < a.x.saturating_add(a.width)
                    && a.y < b.y.saturating_add(b.height)
                    && b.y < a.y.saturating_add(a.height);
                assert!(
                    !overlaps,
                    "split panes overlap after narrow resize: {a:?} {b:?}"
                );
            }
        }
        assert!(
            buffer_text(&narrow_buf).contains('│') || buffer_text(&narrow_buf).contains('─'),
            "split borders disappeared on narrow resize"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    fn ranges_touch_vertical(rect: WindowRect, active: WindowRect) -> bool {
        rect.x <= active.x.saturating_add(active.width)
            && active.x <= rect.x.saturating_add(rect.width)
    }

    fn rects_touch(a: WindowRect, b: WindowRect) -> bool {
        a.x < b.x.saturating_add(b.width)
            && b.x < a.x.saturating_add(a.width)
            && a.y < b.y.saturating_add(b.height)
            && b.y < a.y.saturating_add(a.height)
    }
    #[test]
    fn folded_lines_render_distinct_indicator_summary_and_never_unfold_when_scrolled() {
        let dir = std::env::temp_dir().join(format!(
            "lugide-tui-fold-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("fold_demo.rs");
        let source = "fn main() {\n    let hidden_one = 1;\n    let hidden_two = 2;\n    let hidden_three = 3;\n}\nlet after = 4;\n";
        std::fs::write(&path, source).unwrap();
        let mut editor = Editor::new(lugide_config::Options::default(), dir.clone());
        editor.open_files(std::slice::from_ref(&path));
        editor.set_view_sizes(&[(editor.active_window_id(), 80, 17)]);
        editor.handle_key(KeyEvent::char('z'));
        editor.handle_key(KeyEvent::char('c'));
        assert!(editor.current_buffer().closed_fold_at(0).is_some());

        let draw = |editor: &mut Editor| -> RenderBuffer {
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 20)).unwrap();
            let terminals = TerminalManager::new();
            let rects = editor.layout(80, 19);
            let sizes: Vec<_> = rects
                .iter()
                .map(|r| (r.window, r.width, content_height(r.height)))
                .collect();
            editor.set_view_sizes(&sizes);
            let editor_ref: &Editor = &*editor;
            terminal
                .draw(|frame| {
                    let _ = render_frame(
                        frame, editor_ref, &terminals, None, None, None, &rects, None, false,
                    );
                })
                .unwrap();
            terminal.backend().buffer().clone()
        };

        let buf = draw(&mut editor);
        let text = buffer_text(&buf);
        assert!(
            text.contains("fn main() {"),
            "fold header must stay visible: {text}"
        );
        assert!(
            text.contains("▸ [folded: 4 lines]"),
            "fold placeholder must show indicator and count: {text}"
        );
        assert!(
            text.contains("fn main() {"),
            "folded placeholder should include a concise summary of the header"
        );
        assert!(!text.contains("hidden_one"));
        // The fold marker is visually distinct: bright bold, not dim gray.
        let mut marker_cell = None;
        for y in 0..20u16 {
            for x in 0..80u16 {
                if buf.cell((x, y)).map(|c| c.symbol()) == Some("▸") {
                    marker_cell = Some(buf.cell((x, y)).unwrap().clone());
                }
            }
        }
        let marker = marker_cell.expect("fold marker cell");
        assert_eq!(marker.fg, Color::LightCyan);
        assert!(marker.modifier.contains(Modifier::BOLD));
        assert!(!marker.modifier.contains(Modifier::DIM));

        // Scrolling the viewport top into the hidden body must never render the
        // hidden lines or change fold state.
        let wid = editor.active_window_id();
        editor.set_window_scroll(wid, 2, 0);
        assert!(editor.current_buffer().closed_fold_at(0).is_some());
        let scrolled = draw(&mut editor);
        let scrolled_text = buffer_text(&scrolled);
        assert!(scrolled_text.contains("▸ [folded: 4 lines]"));
        assert!(!scrolled_text.contains("hidden_one"));
        assert!(!scrolled_text.contains("hidden_two"));
        assert!(editor.current_buffer().closed_fold_at(0).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn long_preview_line_scrolls_selected_match_into_view_with_highlight() {
        let config = UiConfig::default();
        let palette = UiPalette::from_ui(&config);
        let mut text = "x".repeat(200);
        text.push_str("needle");
        let line = crate::FinderPreviewLine {
            number: 1,
            text,
            syntax: Vec::new(),
            matches: vec![(200, 206)],
            is_focus: true,
        };
        let area = Rect::new(0, 0, 20, 1);
        let mut buffer = RenderBuffer::empty(area);
        render_preview_text(
            &mut buffer,
            area,
            0,
            0,
            20,
            &line,
            Some((200, 206)),
            &palette,
            Color::Reset,
        );
        let rendered = buffer_text(&buffer);
        assert!(
            rendered.contains('…'),
            "scrolled preview needs ellipsis: {rendered}"
        );
        assert!(
            rendered.contains("needle"),
            "selected match must be visible: {rendered}"
        );
        let mut selected_cell = None;
        for x in 0..20u16 {
            if buffer.cell((x, 0)).map(|c| c.symbol()) == Some("n") {
                selected_cell = Some(buffer.cell((x, 0)).unwrap().clone());
            }
        }
        let cell = selected_cell.expect("visible match cell");
        assert_eq!(cell.bg, palette.warning);
        assert_eq!(cell.fg, palette.selection_fg);
        assert!(cell.modifier.contains(Modifier::BOLD));
    }
}
