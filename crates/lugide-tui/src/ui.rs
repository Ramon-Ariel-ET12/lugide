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
                left_tee: '├',
                right_tee: '┤',
            }),
            Self::Rounded => Some(BorderChars {
                top_left: '╭',
                top_right: '╮',
                bottom_left: '╰',
                bottom_right: '╯',
                horizontal: '─',
                vertical: '│',
                left_tee: '├',
                right_tee: '┤',
            }),
            Self::Double => Some(BorderChars {
                top_left: '╔',
                top_right: '╗',
                bottom_left: '╚',
                bottom_right: '╝',
                horizontal: '═',
                vertical: '║',
                left_tee: '╠',
                right_tee: '╣',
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
    left_tee: char,
    right_tee: char,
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
    pub inactive: Color,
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
            // Visible, background-independent subdued border/title color for
            // unfocused panels (ANSI gray, not DarkGray + DIM).
            inactive: Color::Gray,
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

/// Padding inside a Card body. Kept explicit so headers, bodies, and footers
/// share the same spacing model across every floating surface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Padding {
    pub left: u16,
    pub right: u16,
    pub top: u16,
    pub bottom: u16,
}

impl Padding {
    pub const fn none() -> Self {
        Self {
            left: 0,
            right: 0,
            top: 0,
            bottom: 0,
        }
    }

    pub const fn horizontal(amount: u16) -> Self {
        Self {
            left: amount,
            right: amount,
            top: 0,
            bottom: 0,
        }
    }

    pub const fn vertical(amount: u16) -> Self {
        Self {
            left: 0,
            right: 0,
            top: amount,
            bottom: amount,
        }
    }

    pub const fn symmetric(horizontal: u16, vertical: u16) -> Self {
        Self {
            left: horizontal,
            right: horizontal,
            top: vertical,
            bottom: vertical,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusState {
    Focused,
    Unfocused,
}

/// Reusable floating Card: title integrated into the top border, a padded body,
/// and an optional distinct footer region separated by a rule. The same
/// structure renders prompts, notifications, finder/preview, pagers, key hints,
/// buttons/confirmations, and the floating terminal.
#[derive(Clone, Debug)]
pub struct CardSpec<'a> {
    pub title: &'a str,
    pub footer: &'a str,
    pub border: BorderKind,
    pub border_color: Color,
    pub title_color: Color,
    pub footer_color: Color,
    pub background: Option<Color>,
    pub foreground: Color,
    pub padding: Padding,
    pub focus: FocusState,
    pub inactive_border_color: Option<Color>,
    pub inactive_title_color: Option<Color>,
}

impl<'a> CardSpec<'a> {
    pub fn new(
        title: &'a str,
        border: BorderKind,
        border_color: Color,
        title_color: Color,
        background: Option<Color>,
    ) -> Self {
        Self {
            title,
            footer: "",
            border,
            border_color,
            title_color,
            footer_color: border_color,
            background,
            foreground: Color::Reset,
            padding: Padding::none(),
            focus: FocusState::Focused,
            inactive_border_color: None,
            inactive_title_color: None,
        }
    }

    pub fn footer(mut self, footer: &'a str, color: Color) -> Self {
        self.footer = footer;
        self.footer_color = color;
        self
    }

    pub fn padding(mut self, padding: Padding) -> Self {
        self.padding = padding;
        self
    }

    pub fn focus(mut self, focus: FocusState) -> Self {
        self.focus = focus;
        self
    }

    pub fn inactive_colors(mut self, border: Color, title: Color) -> Self {
        self.inactive_border_color = Some(border);
        self.inactive_title_color = Some(title);
        self
    }

    pub fn foreground(mut self, color: Color) -> Self {
        self.foreground = color;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardLayout {
    pub outer: Rect,
    /// Interior below the top border, above the footer rule. Unpadded.
    pub inner: Rect,
    /// Body content area after padding.
    pub body: Rect,
    pub footer: Option<Rect>,
}

/// Compute the geometry of a Card without touching the render buffer. Shared by
/// rendering and terminal PTY sizing so both always agree.
pub fn card_layout(
    outer: Rect,
    border: BorderKind,
    footer_present: bool,
    padding: Padding,
) -> CardLayout {
    if outer.width == 0 || outer.height == 0 {
        return CardLayout {
            outer,
            inner: Rect::new(outer.x, outer.y, 0, 0),
            body: Rect::new(outer.x, outer.y, 0, 0),
            footer: None,
        };
    }
    let has_border = border != BorderKind::None && outer.width >= 2 && outer.height >= 2;
    let (inner_x, inner_y, inner_w, inner_h) = if has_border {
        (
            outer.x.saturating_add(1),
            outer.y.saturating_add(1),
            outer.width.saturating_sub(2),
            outer.height.saturating_sub(2),
        )
    } else {
        (outer.x, outer.y, outer.width, outer.height)
    };
    let show_footer = footer_present && has_border && inner_h >= 3;
    let (inner, footer) = if show_footer {
        let body_h = inner_h.saturating_sub(2);
        let inner_rect = Rect::new(inner_x, inner_y, inner_w, body_h);
        let footer_y = inner_y.saturating_add(body_h).saturating_add(1);
        let footer_rect = Rect::new(inner_x, footer_y, inner_w, 1);
        (inner_rect, Some(footer_rect))
    } else {
        (Rect::new(inner_x, inner_y, inner_w, inner_h), None)
    };
    let pad_h = padding.left.saturating_add(padding.right);
    let pad_v = padding.top.saturating_add(padding.bottom);
    let body = Rect::new(
        inner.x.saturating_add(padding.left.min(inner.width)),
        inner.y.saturating_add(padding.top.min(inner.height)),
        inner.width.saturating_sub(pad_h.min(inner.width)),
        inner.height.saturating_sub(pad_v.min(inner.height)),
    );
    CardLayout {
        outer,
        inner,
        body,
        footer,
    }
}

/// Render a Card and return its computed layout so callers draw body content in
/// the exact rect reserved for it.
pub fn render_card(
    buf: &mut RenderBuffer,
    area: Rect,
    rect: Rect,
    spec: &CardSpec<'_>,
) -> CardLayout {
    clear_rect(buf, area, rect, spec.background, spec.foreground);
    let layout = card_layout(rect, spec.border, !spec.footer.is_empty(), spec.padding);
    if rect.width == 0 || rect.height == 0 {
        return layout;
    }
    let bg = spec.background.unwrap_or(Color::Reset);
    let focused = spec.focus == FocusState::Focused;
    // Focused panels use a bold, configured border/title color; unfocused
    // panels stay clearly visible with a plain (never DIM/faded) subdued color.
    // Unfocused visibility must not depend on the terminal background or on
    // terminals honoring SGR DIM.
    let border_color = if focused {
        spec.border_color
    } else {
        spec.inactive_border_color.unwrap_or(Color::Gray)
    };
    let title_color = if focused {
        spec.title_color
    } else {
        spec.inactive_title_color.unwrap_or(Color::Gray)
    };
    let mut border_style = Style::default().fg(border_color).bg(bg);
    let mut title_style = Style::default().fg(title_color).bg(bg);
    if focused {
        border_style = border_style.add_modifier(Modifier::BOLD);
        title_style = title_style.add_modifier(Modifier::BOLD);
    }
    let footer_style = Style::default().fg(spec.footer_color).bg(bg);

    let Some(chars) = spec.border.chars() else {
        if !spec.title.is_empty() && rect.width > 0 && rect.height > 1 {
            let text = truncate_text(spec.title.trim(), rect.width as usize);
            put_text(
                buf,
                area,
                rect.x,
                rect.y,
                rect.width as usize,
                &text,
                title_style,
            );
        }
        return layout;
    };
    if rect.width < 2 || rect.height < 2 {
        return layout;
    }
    let left = rect.x;
    let right = rect.right().saturating_sub(1);
    let top = rect.y;
    let bottom = rect.bottom().saturating_sub(1);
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
    if !spec.title.is_empty() && rect.width > 4 {
        let limit = rect.width.saturating_sub(3) as usize;
        let text = format!(" {} ", spec.title.trim());
        let text = truncate_text(&text, limit);
        put_text(buf, area, left + 2, top, limit, &text, title_style);
    }
    if let Some(footer_rect) = layout.footer {
        // Draw a horizontal separator between body and footer, preserving the
        // side borders with proper tee glyphs.
        let divider_y = footer_rect.y.saturating_sub(1);
        put_cell(buf, area, left, divider_y, chars.left_tee, border_style);
        put_cell(buf, area, right, divider_y, chars.right_tee, border_style);
        for x in (left + 1)..right {
            put_cell(buf, area, x, divider_y, chars.horizontal, border_style);
        }
        let footer_width = rect.width.saturating_sub(4).max(1) as usize;
        let footer_text = truncate_text(spec.footer.trim(), footer_width);
        put_text(
            buf,
            area,
            left + 2,
            footer_rect.y,
            footer_width,
            &footer_text,
            footer_style,
        );
    }
    layout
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

/// Word-aware wrapping for notifications and prose. Explicit newlines are
/// preserved; long unbroken words fall back to character wrapping.
pub fn wrap_text_natural(text: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return vec![String::new()];
    }
    let mut lines = Vec::new();
    for raw_line in text.split('\n') {
        if raw_line.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        let mut used = 0usize;
        for word in raw_line.split(' ') {
            if word.is_empty() {
                if !current.is_empty() && used < width {
                    current.push(' ');
                    used += 1;
                }
                continue;
            }
            let word_width = UnicodeWidthStr::width(word);
            if current.is_empty() {
                if word_width <= width {
                    current.push_str(word);
                    used = word_width;
                } else {
                    for ch in word.chars() {
                        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
                        if used > 0 && used + cw > width {
                            lines.push(std::mem::take(&mut current));
                            used = 0;
                        }
                        if cw <= width {
                            current.push(ch);
                            used += cw;
                        }
                    }
                }
            } else if used + 1 + word_width <= width {
                current.push(' ');
                current.push_str(word);
                used += 1 + word_width;
            } else {
                lines.push(std::mem::take(&mut current));
                used = 0;
                if word_width <= width {
                    current.push_str(word);
                    used = word_width;
                } else {
                    for ch in word.chars() {
                        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
                        if used > 0 && used + cw > width {
                            lines.push(std::mem::take(&mut current));
                            used = 0;
                        }
                        if cw <= width {
                            current.push(ch);
                            used += cw;
                        }
                    }
                }
            }
        }
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Centralised per-frame layout manager. It owns the global statusline band,
/// the usable work area, reserved surface rectangles, collision-free placement,
/// and resize recalculation (a fresh manager is built each frame so closed
/// surfaces release their reservations automatically).
pub const GLOBAL_STATUSLINE_HEIGHT: u16 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SurfaceId {
    KeyHints,
    Prompt,
    Completion,
    Notifications,
    Finder,
    Confirm,
    Overlay,
    FloatingTerminal,
    Preview,
}

#[derive(Clone, Debug)]
pub struct LayoutManager {
    screen: Rect,
    statusline: Rect,
    work_area: Rect,
    placed: Vec<(SurfaceId, Rect)>,
}

impl LayoutManager {
    pub fn new(screen: Rect) -> Self {
        let has_row = screen.width > 0 && screen.height > 0;
        let status_height = if has_row {
            GLOBAL_STATUSLINE_HEIGHT.min(screen.height)
        } else {
            0
        };
        let statusline = Rect::new(
            screen.x,
            screen
                .y
                .saturating_add(screen.height.saturating_sub(status_height)),
            screen.width,
            status_height,
        );
        let work_area = Rect::new(
            screen.x,
            screen.y,
            screen.width,
            screen.height.saturating_sub(status_height),
        );
        Self {
            screen,
            statusline,
            work_area,
            placed: Vec::new(),
        }
    }

    pub fn screen(&self) -> Rect {
        self.screen
    }

    pub fn statusline(&self) -> Rect {
        self.statusline
    }

    pub fn work_area(&self) -> Rect {
        self.work_area
    }

    pub fn placed_surfaces(&self) -> &[(SurfaceId, Rect)] {
        &self.placed
    }

    pub fn placed(&self, id: SurfaceId) -> Option<Rect> {
        self.placed
            .iter()
            .find(|(surface, _)| *surface == id)
            .map(|(_, rect)| *rect)
    }

    pub fn clamp_to_work_area(&self, rect: Rect) -> Rect {
        let width = rect.width.min(self.work_area.width);
        let height = rect.height.min(self.work_area.height);
        let max_x = self
            .work_area
            .x
            .saturating_add(self.work_area.width.saturating_sub(width));
        let max_y = self
            .work_area
            .y
            .saturating_add(self.work_area.height.saturating_sub(height));
        Rect::new(
            rect.x.clamp(self.work_area.x, max_x),
            rect.y.clamp(self.work_area.y, max_y),
            width,
            height,
        )
    }

    pub fn register(&mut self, id: SurfaceId, rect: Rect) -> Rect {
        let rect = self.clamp_to_work_area(rect);
        self.placed.push((id, rect));
        rect
    }

    pub fn overlaps_existing(&self, rect: Rect, ignore: &[SurfaceId]) -> bool {
        self.placed
            .iter()
            .any(|(id, existing)| !ignore.contains(id) && rects_intersect(rect, *existing))
    }

    /// Dock a surface at the top of the work area (or the next free vertical
    /// position below already-docked top surfaces). Legacy bottom/center
    /// positions map to top alignment for transient command/search surfaces.
    pub fn place_top(
        &mut self,
        id: SurfaceId,
        width: u16,
        height: u16,
        position: UiPosition,
        margin: u16,
    ) -> Option<Rect> {
        if self.work_area.width == 0 || self.work_area.height == 0 {
            return None;
        }
        let width = width.min(self.work_area.width).max(1);
        let height = height.min(self.work_area.height).max(1);
        let align = top_anchor(position);
        let margin = margin.min(self.work_area.width.saturating_sub(width));
        let x = match align {
            UiPosition::TopLeft => self.work_area.x.saturating_add(margin),
            UiPosition::TopRight => self.work_area.x.saturating_add(
                self.work_area
                    .width
                    .saturating_sub(width)
                    .saturating_sub(margin),
            ),
            _ => self
                .work_area
                .x
                .saturating_add(self.work_area.width.saturating_sub(width) / 2),
        };
        let min_y = self.work_area.y;
        let max_y = self.work_area.bottom().saturating_sub(height);
        let start_y =
            min_y.saturating_add(margin.min(self.work_area.height.saturating_sub(height)));
        for y in start_y..=max_y {
            let rect = Rect::new(x, y, width, height);
            if !self.overlaps_existing(rect, &[]) {
                self.placed.push((id, rect));
                return Some(rect);
            }
        }
        // If the screen is too small, allow the top surface to occupy its
        // preferred slot; modal layers still keep the statusline reserved.
        let rect = Rect::new(x, start_y.min(max_y), width, height);
        self.placed.push((id, rect));
        Some(rect)
    }

    /// Dock a full-width surface at the bottom of the work area (above the
    /// global statusline). Used by the Which-Key panel.
    pub fn place_bottom_full_width(&mut self, id: SurfaceId, height: u16) -> Option<Rect> {
        if self.work_area.width == 0 || self.work_area.height == 0 {
            return None;
        }
        let height = height.min(self.work_area.height).max(1);
        let y = self.work_area.bottom().saturating_sub(height);
        let rect = Rect::new(self.work_area.x, y, self.work_area.width, height);
        self.placed.push((id, rect));
        Some(rect)
    }

    /// Place a surface at a chosen x, scanning downward from `start_y` for the
    /// first non-overlapping rectangle. Used by compact notification stacking.
    pub fn place_avoiding_vertical(
        &mut self,
        id: SurfaceId,
        x: u16,
        width: u16,
        height: u16,
        start_y: u16,
    ) -> Option<Rect> {
        if self.work_area.width == 0 || self.work_area.height == 0 {
            return None;
        }
        let width = width.min(self.work_area.width).max(1);
        let height = height.min(self.work_area.height).max(1);
        let x = x.clamp(
            self.work_area.x,
            self.work_area
                .x
                .saturating_add(self.work_area.width.saturating_sub(width)),
        );
        let min_y = self.work_area.y;
        let max_y = self.work_area.bottom().saturating_sub(height);
        let start_y = start_y.max(min_y);
        for y in start_y..=max_y {
            let rect = Rect::new(x, y, width, height);
            if !self.overlaps_existing(rect, &[]) {
                self.placed.push((id, rect));
                return Some(rect);
            }
        }
        None
    }

    /// Available area for centered modal surfaces: excludes the statusline and
    /// bottom-docked reservations such as Which-Key.
    pub fn modal_area(&self) -> Rect {
        let mut area = self.work_area;
        if let Some(hints) = self.placed(SurfaceId::KeyHints) {
            if hints.y > area.y {
                area.height = hints.y.saturating_sub(area.y);
            }
        }
        area
    }

    /// Center a surface with percentage dimensions/minimums inside the modal
    /// work area and reserve it. The terminal/finder sizing helpers call this.
    #[allow(clippy::too_many_arguments)]
    pub fn place_centered(
        &mut self,
        id: SurfaceId,
        width_percent: u8,
        height_percent: u8,
        min_width: u16,
        min_height: u16,
        margin: u16,
    ) -> Option<Rect> {
        let area = self.modal_area();
        if area.width == 0 || area.height == 0 {
            return None;
        }
        let avail_w = area.width.saturating_sub(margin.saturating_mul(2)).max(1);
        let avail_h = area.height.saturating_sub(margin.saturating_mul(2)).max(1);
        let proportional_w = ((u32::from(area.width) * u32::from(width_percent)) / 100) as u16;
        let proportional_h = ((u32::from(area.height) * u32::from(height_percent)) / 100) as u16;
        let width = proportional_w.max(min_width).min(avail_w).max(1);
        let height = proportional_h.max(min_height).min(avail_h).max(1);
        let x = area.x.saturating_add(area.width.saturating_sub(width) / 2);
        let y = area
            .y
            .saturating_add(area.height.saturating_sub(height) / 2);
        let rect = Rect::new(x, y, width, height);
        self.placed.push((id, rect));
        Some(rect)
    }

    pub fn place_centered_size(
        &mut self,
        id: SurfaceId,
        width: u16,
        height: u16,
        margin: u16,
    ) -> Option<Rect> {
        let area = self.modal_area();
        if area.width == 0 || area.height == 0 {
            return None;
        }
        let max_w = area.width.saturating_sub(margin.saturating_mul(2)).max(1);
        let max_h = area.height.saturating_sub(margin.saturating_mul(2)).max(1);
        let width = width.min(max_w).max(1);
        let height = height.min(max_h).max(1);
        let x = area.x.saturating_add(area.width.saturating_sub(width) / 2);
        let y = area
            .y
            .saturating_add(area.height.saturating_sub(height) / 2);
        let rect = Rect::new(x, y, width, height);
        self.placed.push((id, rect));
        Some(rect)
    }
}

pub fn rects_intersect(a: Rect, b: Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

/// Top-anchored surfaces always stay in the upper region. Legacy bottom/center
/// configuration values are mapped to their top equivalents for compatibility.
pub fn top_anchor(position: UiPosition) -> UiPosition {
    match position {
        UiPosition::TopLeft | UiPosition::BottomLeft => UiPosition::TopLeft,
        UiPosition::TopRight | UiPosition::BottomRight => UiPosition::TopRight,
        UiPosition::Top | UiPosition::Center | UiPosition::Bottom => UiPosition::Top,
    }
}
