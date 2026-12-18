//! Shared native UI primitives inspired by component/layout libraries such as
//! Nui: placement, popup geometry, borders, titles, padding, wrapping text and
//! reusable color palettes. All prompts, popups, notifications, message views,
//! lists, key hints and the floating terminal render through this layer.

use lugide_config::{StatuslineColor, UiConfig};
use ratatui::buffer::Buffer as RenderBuffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiPosition {
    Center,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl UiPosition {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "top" => Self::Top,
            "bottom" => Self::Bottom,
            "top_left" | "topleft" => Self::TopLeft,
            "top_right" | "topright" => Self::TopRight,
            "bottom_left" | "bottomleft" => Self::BottomLeft,
            "bottom_right" | "bottomright" => Self::BottomRight,
            _ => Self::Center,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderKind {
    None,
    Single,
    Rounded,
    Double,
}

impl BorderKind {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "none" => Self::None,
            "single" => Self::Single,
            "double" => Self::Double,
            _ => Self::Rounded,
        }
    }

    fn chars(self) -> Option<BorderChars> {
        match self {
            Self::None => None,
            Self::Single => Some(BorderChars {
                top_left: '┌',
                top_right: '┐',
                bottom_left: '└',
                bottom_right: '┘',
                horizontal: '─',
                vertical: '│',
            }),
            Self::Rounded => Some(BorderChars {
                top_left: '╭',
                top_right: '╮',
                bottom_left: '╰',
                bottom_right: '╯',
                horizontal: '─',
                vertical: '│',
            }),
            Self::Double => Some(BorderChars {
                top_left: '╔',
                top_right: '╗',
                bottom_left: '╚',
                bottom_right: '╝',
                horizontal: '═',
                vertical: '║',
            }),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct BorderChars {
    top_left: char,
    top_right: char,
    bottom_left: char,
    bottom_right: char,
    horizontal: char,
    vertical: char,
}

pub(crate) fn color_from_spec(spec: &str) -> Color {
    StatuslineColor::parse(spec)
        .map(color_from_config)
        .unwrap_or(Color::Reset)
}

pub(crate) fn color_from_config(color: StatuslineColor) -> Color {
    match color {
        StatuslineColor::Reset => Color::Reset,
        StatuslineColor::Black => Color::Black,
        StatuslineColor::Red => Color::Red,
        StatuslineColor::Green => Color::Green,
        StatuslineColor::Yellow => Color::Yellow,
        StatuslineColor::Blue => Color::Blue,
        StatuslineColor::Magenta => Color::Magenta,
        StatuslineColor::Cyan => Color::Cyan,
        StatuslineColor::Gray => Color::Gray,
        StatuslineColor::DarkGray => Color::DarkGray,
        StatuslineColor::LightRed => Color::LightRed,
        StatuslineColor::LightGreen => Color::LightGreen,
        StatuslineColor::LightYellow => Color::LightYellow,
        StatuslineColor::LightBlue => Color::LightBlue,
        StatuslineColor::LightMagenta => Color::LightMagenta,
        StatuslineColor::LightCyan => Color::LightCyan,
        StatuslineColor::White => Color::White,
        StatuslineColor::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}

pub(crate) fn option_color(spec: &Option<String>) -> Option<Color> {
    spec.as_deref().map(color_from_spec)
}

/// Palette shared by all native UI surfaces, derived from `.rs` configuration.
#[derive(Clone, Copy, Debug)]
pub(crate) struct UiPalette {
    pub muted: Color,
    pub border: Color,
    pub title: Color,
    pub selection_fg: Color,
    pub selection_bg: Color,
    pub info: Color,
    pub success: Color,
    pub warning: Color,
    pub error: Color,
    pub popup_background: Option<Color>,
}

impl UiPalette {
    pub fn from_ui(ui: &UiConfig) -> Self {
        Self {
            muted: color_from_spec("darkgray"),
            border: color_from_spec(&ui.popup.border_color),
            title: color_from_spec(&ui.popup.title_color),
            selection_fg: color_from_spec(&ui.popup.selection_foreground),
            selection_bg: color_from_spec(&ui.popup.selection_background),
            info: color_from_spec(&ui.notifications.info_color),
            success: color_from_spec(&ui.notifications.success_color),
            warning: color_from_spec(&ui.notifications.warning_color),
            error: color_from_spec(&ui.notifications.error_color),
            popup_background: option_color(&ui.popup.background),
        }
    }
}

/// Area available to floating components: excludes the statusline and the
/// bottom command/message row so popups never cover either permanently.
pub fn popup_area(area: Rect) -> Rect {
    let height = area.height.saturating_sub(2).max(1);
    Rect::new(area.x, area.y, area.width, height)
}

/// Compute a popup rectangle from configured placement and dimensions.
pub fn popup_rect(
    area: Rect,
    position: UiPosition,
    width_percent: u8,
    min_width: u16,
    max_width: u16,
    height: u16,
    margin: u16,
) -> Rect {
    let usable = popup_area(area);
    let avail_w = usable.width.saturating_sub(margin.saturating_mul(2)).max(1);
    let avail_h = usable
        .height
        .saturating_sub(margin.saturating_mul(2))
        .max(1);
    let percent_w = ((u32::from(usable.width) * u32::from(width_percent)) / 100) as u16;
    let width = percent_w.max(min_width).min(max_width).min(avail_w).max(1);
    let height = height.min(avail_h).max(1);
    let x = match position {
        UiPosition::Center | UiPosition::Top | UiPosition::Bottom => {
            usable.x + usable.width.saturating_sub(width) / 2
        }
        UiPosition::TopLeft | UiPosition::BottomLeft => usable.x.saturating_add(margin),
        UiPosition::TopRight | UiPosition::BottomRight => usable
            .x
            .saturating_add(usable.width.saturating_sub(width).saturating_sub(margin)),
    };
    let y = match position {
        UiPosition::Center => usable.y + usable.height.saturating_sub(height) / 2,
        UiPosition::Top | UiPosition::TopLeft | UiPosition::TopRight => {
            usable.y.saturating_add(margin)
        }
        UiPosition::Bottom | UiPosition::BottomLeft | UiPosition::BottomRight => usable
            .y
            .saturating_add(usable.height.saturating_sub(height).saturating_sub(margin)),
    };
    Rect::new(x.max(usable.x), y.max(usable.y), width, height)
}

pub(crate) fn clear_rect(
    buf: &mut RenderBuffer,
    area: Rect,
    rect: Rect,
    background: Option<Color>,
    foreground: Color,
) {
    let x0 = rect.x.max(area.x);
    let y0 = rect.y.max(area.y);
    let x1 = rect.x.saturating_add(rect.width).min(area.right());
    let y1 = rect.y.saturating_add(rect.height).min(area.bottom());
    let style = match background {
        Some(bg) => Style::default().fg(foreground).bg(bg),
        None => Style::default(),
    };
    for y in y0..y1 {
        for x in x0..x1 {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.reset();
                cell.set_symbol(" ");
                cell.set_style(style);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_chrome(
    buf: &mut RenderBuffer,
    area: Rect,
    rect: Rect,
    border_kind: BorderKind,
    border_color: Color,
    title: &str,
    title_color: Color,
    footer: &str,
    footer_color: Color,
    background: Option<Color>,
    foreground: Color,
) -> Rect {
    clear_rect(buf, area, rect, background, foreground);
    if rect.width == 0 || rect.height == 0 {
        return rect;
    }
    let Some(chars) = border_kind.chars() else {
        return rect;
    };
    if rect.width < 2 || rect.height < 2 {
        return rect;
    }
    let bg = background.unwrap_or(Color::Reset);
    let border_style = Style::default()
        .fg(border_color)
        .bg(bg)
        .add_modifier(Modifier::BOLD);
    let title_style = Style::default()
        .fg(title_color)
        .bg(bg)
        .add_modifier(Modifier::BOLD);
    let footer_style = Style::default().fg(footer_color).bg(bg);

    let left = rect.x;
    let right = rect.x + rect.width - 1;
    let top = rect.y;
    let bottom = rect.y + rect.height - 1;
    put_cell(buf, area, left, top, chars.top_left, border_style);
    put_cell(buf, area, right, top, chars.top_right, border_style);
    put_cell(buf, area, left, bottom, chars.bottom_left, border_style);
    put_cell(buf, area, right, bottom, chars.bottom_right, border_style);
    for x in (left + 1)..right {
        put_cell(buf, area, x, top, chars.horizontal, border_style);
        put_cell(buf, area, x, bottom, chars.horizontal, border_style);
    }
    for y in (top + 1)..bottom {
        put_cell(buf, area, left, y, chars.vertical, border_style);
        put_cell(buf, area, right, y, chars.vertical, border_style);
    }
    if !title.is_empty() && rect.width > 4 {
        let limit = rect.width.saturating_sub(3) as usize;
        let text = truncate_text(title, limit);
        put_text(buf, area, left + 2, top, limit, &text, title_style);
    }
    if !footer.is_empty() && rect.width > 4 {
        let limit = rect.width.saturating_sub(3) as usize;
        let text = truncate_text(footer, limit);
        put_text(buf, area, left + 2, bottom, limit, &text, footer_style);
    }
    Rect::new(
        rect.x.saturating_add(1),
        rect.y.saturating_add(1),
        rect.width.saturating_sub(2),
        rect.height.saturating_sub(2),
    )
}

pub(crate) fn inner_padded(rect: Rect, horizontal: u16, vertical: u16) -> Rect {
    let dx = horizontal.saturating_mul(2).min(rect.width);
    let dy = vertical.saturating_mul(2).min(rect.height);
    Rect::new(
        rect.x.saturating_add(horizontal),
        rect.y.saturating_add(vertical),
        rect.width.saturating_sub(dx),
        rect.height.saturating_sub(dy),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn put_cell(
    buf: &mut RenderBuffer,
    area: Rect,
    x: u16,
    y: u16,
    symbol: char,
    style: Style,
) {
    if x < area.left() || x >= area.right() || y < area.top() || y >= area.bottom() {
        return;
    }
    if let Some(cell) = buf.cell_mut((x, y)) {
        cell.reset();
        cell.set_symbol(&symbol.to_string());
        cell.set_style(style);
    }
}

pub(crate) fn put_text(
    buf: &mut RenderBuffer,
    area: Rect,
    x: u16,
    y: u16,
    max_width: usize,
    text: &str,
    style: Style,
) -> usize {
    if y < area.top() || y >= area.bottom() || x >= area.right() || max_width == 0 {
        return 0;
    }
    let mut used = 0usize;
    for ch in text.chars() {
        let width = UnicodeWidthChar::width(ch).unwrap_or(0);
        if width == 0 {
            continue;
        }
        if used + width > max_width {
            break;
        }
        let cell_x = x.saturating_add(used as u16);
        if cell_x >= area.right() {
            break;
        }
        if let Some(cell) = buf.cell_mut((cell_x, y)) {
            cell.reset();
            cell.set_symbol(&ch.to_string());
            cell.set_style(style);
        }
        if width > 1 {
            for offset in 1..width {
                if let Some(cell) = buf.cell_mut((cell_x.saturating_add(offset as u16), y)) {
                    cell.reset();
                    cell.set_style(style);
                }
            }
        }
        used += width;
    }
    used
}

pub(crate) fn truncate_text(text: &str, max_width: usize) -> String {
    if UnicodeWidthStr::width(text) <= max_width {
        return text.to_string();
    }
    if max_width == 0 {
        return String::new();
    }
    if max_width == 1 {
        return "…".to_string();
    }
    let mut out = String::new();
    let mut used = 0usize;
    for ch in text.chars() {
        let width = UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + width > max_width - 1 {
            break;
        }
        out.push(ch);
        used += width;
    }
    out.push('…');
    out
}

/// Wrap text into lines no wider than `width`, preserving explicit newlines.
pub fn wrap_text(text: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return vec![String::new()];
    }
    let mut lines = Vec::new();
    for raw_line in text.split('\n') {
        let mut current = String::new();
        let mut used = 0usize;
        for ch in raw_line.chars() {
            let ch_width = UnicodeWidthChar::width(ch).unwrap_or(0);
            if used > 0 && used + ch_width > width {
                lines.push(std::mem::take(&mut current));
                used = 0;
            }
            if ch_width > width {
                continue;
            }
            current.push(ch);
            used += ch_width;
        }
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Render a horizontal text input with selection highlight and cursor cell.
pub(crate) struct InputStyle {
    pub prefix_style: Style,
    pub text_style: Style,
    pub cursor_style: Style,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_input_line(
    buf: &mut RenderBuffer,
    area: Rect,
    x: u16,
    y: u16,
    max_width: usize,
    prefix: &str,
    text: &str,
    cursor: usize,
    styles: &InputStyle,
) -> Option<(u16, u16)> {
    if max_width == 0 || y < area.top() || y >= area.bottom() {
        return None;
    }
    let prefix_width = UnicodeWidthStr::width(prefix);
    let prefix_cells = prefix_width.min(max_width);
    put_text(buf, area, x, y, prefix_cells, prefix, styles.prefix_style);
    if max_width <= prefix_width {
        return None;
    }
    let text_area_x = x.saturating_add(prefix_width as u16);
    let text_width = max_width.saturating_sub(prefix_width);
    let chars: Vec<char> = text.chars().collect();
    let cursor = cursor.min(chars.len());
    let mut cursor_cell = 0usize;
    for ch in chars.iter().take(cursor) {
        cursor_cell = cursor_cell.saturating_add(UnicodeWidthChar::width(*ch).unwrap_or(0));
    }
    let window_start = if text_width == 0 {
        0
    } else if cursor_cell >= text_width {
        cursor_cell.saturating_add(1).saturating_sub(text_width)
    } else {
        0
    };
    let mut cell = 0usize;
    for ch in &chars {
        let width = UnicodeWidthChar::width(*ch).unwrap_or(0);
        if width == 0 {
            continue;
        }
        let start = cell;
        cell += width;
        if start < window_start {
            continue;
        }
        let target = start - window_start;
        if target >= text_width {
            break;
        }
        let mut s = [0u8; 4];
        put_text(
            buf,
            area,
            text_area_x.saturating_add(target as u16),
            y,
            width.min(text_width - target),
            ch.encode_utf8(&mut s),
            styles.text_style,
        );
    }
    let cursor_x = text_area_x.saturating_add(
        cursor_cell
            .saturating_sub(window_start)
            .min(text_width.saturating_sub(1)) as u16,
    );
    if let Some(cell) = buf.cell_mut((cursor_x.min(area.right().saturating_sub(1)), y)) {
        cell.set_style(styles.cursor_style);
    }
    Some((cursor_x.min(area.right().saturating_sub(1)), y))
}
