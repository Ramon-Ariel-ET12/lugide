use lugide_config::{StatuslineColor, StatuslineConfig, StatuslineSection};
use lugide_core::{Mode, StatuslineBufferKind, StatuslineModel};
use ratatui::buffer::Buffer as RenderBuffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

fn color_from_config(color: StatuslineColor) -> Color {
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

fn accent_color(config: &StatuslineConfig) -> Color {
    StatuslineColor::parse(&config.theme.accent)
        .map(color_from_config)
        .unwrap_or(Color::Cyan)
}

fn muted_color(config: &StatuslineConfig) -> Color {
    StatuslineColor::parse(&config.theme.muted)
        .map(color_from_config)
        .unwrap_or(Color::DarkGray)
}

fn mode_block_style(mode: Mode, config: &StatuslineConfig, active: bool) -> Style {
    let mut style = if config.theme.mode_colors {
        let bg = match mode {
            Mode::Normal => Color::Blue,
            Mode::Insert => Color::Green,
            Mode::Replace => Color::Red,
            Mode::Visual(_) => Color::Magenta,
            Mode::CommandLine => Color::Yellow,
            Mode::Terminal => Color::Cyan,
        };
        let fg = match mode {
            Mode::Insert | Mode::CommandLine | Mode::Terminal => Color::Black,
            _ => Color::White,
        };
        Style::default().fg(fg).bg(bg).add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(accent_color(config))
            .add_modifier(Modifier::BOLD)
    };
    if !active && config.theme.inactive_dim {
        style = style.add_modifier(Modifier::DIM);
    }
    style
}

fn component_priority(id: &str) -> u8 {
    match id {
        "mode" => 100,
        "filename" => 90,
        "position" => 85,
        "modified" => 80,
        "readonly" => 80,
        "filetype" => 70,
        "search" => 65,
        "selection" => 65,
        "directory" => 60,
        "terminal" => 60,
        "progress" => 45,
        "custom" => 40,
        "encoding" => 35,
        "line_ending" => 30,
        "path" => 25,
        _ => 40,
    }
}

pub(crate) fn truncate_to_width(text: &str, max_width: usize) -> String {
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

#[derive(Clone)]
struct Piece {
    id: String,
    text: String,
    style: Style,
}

fn component_value(
    id: &str,
    model: &StatuslineModel,
    terminal_context: Option<&str>,
) -> Option<String> {
    match id {
        "mode" => Some(model.mode_label.clone()),
        "filename" => Some(model.filename.clone()),
        "path" => (!model.path.is_empty()).then(|| model.path.clone()),
        "modified" => model.modified.then(|| "[+]".to_string()),
        "readonly" => model.readonly.then(|| "[RO]".to_string()),
        "directory" => {
            if model.buffer_kind == StatuslineBufferKind::Directory {
                model.context.clone().or_else(|| Some("[dir]".to_string()))
            } else {
                None
            }
        }
        "terminal" => {
            if model.buffer_kind == StatuslineBufferKind::Terminal {
                Some(
                    terminal_context
                        .map(str::to_string)
                        .or_else(|| model.context.clone())
                        .unwrap_or_else(|| "[Terminal]".to_string()),
                )
            } else {
                None
            }
        }
        "search" => model
            .search_pattern
            .as_ref()
            .map(|pattern| format!("/{pattern} [{}]", model.search_count)),
        "selection" => model.selection.clone(),
        "filetype" => Some(model.filetype.clone()),
        "position" => Some(format!("{}:{}", model.line, model.col)),
        "progress" => Some(format!("{}%", model.progress)),
        "encoding" => Some(model.encoding.clone()),
        "line_ending" => Some(model.line_ending.clone()),
        _ => None,
    }
}

fn max_component_width(id: &str) -> usize {
    match id {
        "filename" => 44,
        "path" => 40,
        "directory" => 48,
        "terminal" => 28,
        "search" => 30,
        "selection" => 24,
        "filetype" => 18,
        "position" => 16,
        "progress" => 6,
        "encoding" => 10,
        "line_ending" => 6,
        "mode" => 22,
        _ => 32,
    }
}

fn build_pieces(
    model: &StatuslineModel,
    config: &StatuslineConfig,
    terminal_context: Option<&str>,
    active: bool,
    dropped: &[String],
) -> [Vec<Piece>; 3] {
    let mut sections: [Vec<Piece>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    let muted = muted_color(config);
    let accent = accent_color(config);
    for component in &config.components {
        if !component.enabled || dropped.iter().any(|id| id == &component.id) {
            continue;
        }
        if !component.condition.matches(
            model.mode_slug,
            model.buffer_kind.as_str(),
            model.modified,
            model.readonly,
            model.search_active(),
            model.selection_active(),
        ) {
            continue;
        }
        let Some(mut text) = component_value(&component.id, model, terminal_context)
            .or_else(|| component.custom_text.clone())
        else {
            continue;
        };
        if text.is_empty() {
            continue;
        }
        let max_width = component
            .icon
            .as_ref()
            .map(|icon| icon.chars().count() + 1)
            .unwrap_or(0);
        let budget = max_component_width(&component.id).saturating_sub(max_width);
        text = truncate_to_width(&text, budget.max(1));
        if let Some(icon) = component.icon.as_ref().filter(|icon| !icon.is_empty()) {
            text = format!("{icon} {text}");
        }
        let style = match component.id.as_str() {
            "mode" => mode_block_style(model.mode, config, active),
            "filename" => Style::default().add_modifier(Modifier::BOLD),
            "path" => Style::default().fg(muted),
            "modified" => Style::default().fg(Color::Yellow),
            "readonly" => Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            "directory" => Style::default().fg(Color::Cyan),
            "terminal" => Style::default().fg(Color::Cyan),
            "search" => Style::default().fg(Color::Yellow),
            "selection" => Style::default().fg(Color::Magenta),
            "filetype" => Style::default().fg(accent),
            "position" => Style::default().fg(accent),
            "progress" => Style::default().fg(muted),
            "encoding" | "line_ending" => Style::default().fg(muted),
            _ => Style::default().fg(accent),
        };
        let style = if !active && config.theme.inactive_dim {
            style.add_modifier(Modifier::DIM)
        } else {
            style
        };
        let section = match component.section {
            StatuslineSection::Left => 0,
            StatuslineSection::Center => 1,
            StatuslineSection::Right => 2,
        };
        sections[section].push(Piece {
            id: component.id.clone(),
            text,
            style,
        });
    }
    sections
}

fn section_width(pieces: &[Piece], separator_width: usize) -> usize {
    if pieces.is_empty() {
        return 0;
    }
    pieces
        .iter()
        .map(|piece| UnicodeWidthStr::width(piece.text.as_str()))
        .sum::<usize>()
        + separator_width * pieces.len().saturating_sub(1)
}

fn total_width(sections: &[Vec<Piece>; 3], component_sep: usize, section_gap: usize) -> usize {
    let left = section_width(&sections[0], component_sep);
    let center = section_width(&sections[1], component_sep);
    let right = section_width(&sections[2], component_sep);
    let total = left + center + right;
    let present = usize::from(left > 0) + usize::from(center > 0) + usize::from(right > 0);
    if present > 1 {
        total + section_gap * (present - 1)
    } else {
        total
    }
}

fn draw_piece(
    buf: &mut RenderBuffer,
    area: Rect,
    y: u16,
    x: &mut u16,
    max_width: usize,
    text: &str,
    style: Style,
) -> usize {
    if max_width == 0 || *x >= area.right() || y < area.top() || y >= area.bottom() {
        return 0;
    }
    let available = (area.right().saturating_sub(*x)) as usize;
    let limit = max_width.min(available);
    if limit == 0 {
        return 0;
    }
    let clipped = truncate_to_width(text, limit);
    let width = UnicodeWidthStr::width(clipped.as_str());
    if width == 0 {
        return 0;
    }
    for ch in clipped.chars() {
        let ch_width = UnicodeWidthChar::width(ch).unwrap_or(0);
        if ch_width == 0 {
            continue;
        }
        if *x >= area.right() {
            break;
        }
        if let Some(cell) = buf.cell_mut((*x, y)) {
            cell.reset();
            cell.set_symbol(&ch.to_string());
            cell.set_style(style);
        }
        // Wide characters: clear the following cell so stale content is not shown.
        if ch_width > 1 {
            for offset in 1..ch_width {
                if let Some(cell) = buf.cell_mut((*x + offset as u16, y)) {
                    cell.reset();
                    cell.set_style(style);
                }
            }
        }
        *x = x.saturating_add(ch_width as u16);
    }
    width
}

#[allow(clippy::too_many_arguments)]
fn render_section(
    buf: &mut RenderBuffer,
    area: Rect,
    y: u16,
    start_x: u16,
    max_width: usize,
    pieces: &[Piece],
    separator: &str,
    separator_style: Style,
) -> usize {
    let mut x = start_x;
    let mut used_cells = 0usize;
    for (index, piece) in pieces.iter().enumerate() {
        if index > 0 {
            let sep_w = UnicodeWidthStr::width(separator);
            if used_cells + sep_w > max_width {
                break;
            }
            used_cells += draw_piece(
                buf,
                area,
                y,
                &mut x,
                max_width - used_cells,
                separator,
                separator_style,
            );
        }
        let remaining = max_width.saturating_sub(used_cells);
        used_cells += draw_piece(buf, area, y, &mut x, remaining, &piece.text, piece.style);
        if used_cells >= max_width {
            break;
        }
    }
    used_cells
}

/// Render the default segmented statusline for one window.
pub(crate) fn render_statusline(
    buf: &mut RenderBuffer,
    area: Rect,
    status: Rect,
    model: &StatuslineModel,
    config: &StatuslineConfig,
    active: bool,
    terminal_context: Option<&str>,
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
    let width = (right_edge - left_edge) as usize;
    let base_style = Style::default();
    for xx in left_edge..right_edge {
        if let Some(cell) = buf.cell_mut((xx, y)) {
            cell.reset();
            cell.set_symbol(" ");
            cell.set_style(base_style);
        }
    }
    if !config.enabled || width == 0 {
        return;
    }
    let separator = config.component_separator.as_str();
    let component_sep = UnicodeWidthStr::width(separator);
    let section_gap = config.section_gap.as_str();
    let section_gap_w = UnicodeWidthStr::width(section_gap);
    let muted = muted_color(config);
    let separator_style = Style::default().fg(muted);
    let mut dropped: Vec<String> = Vec::new();
    let mut sections = build_pieces(model, config, terminal_context, active, &dropped);
    while total_width(&sections, component_sep, section_gap_w) > width {
        // Drop the visible component with the lowest priority. Tie-break by
        // dropping from the right/center first, then rightmost.
        let mut candidate: Option<(u8, usize, usize)> = None;
        for (sec_idx, pieces) in sections.iter().enumerate() {
            for (piece_idx, piece) in pieces.iter().enumerate() {
                let priority = component_priority(&piece.id);
                let replace = match candidate {
                    None => true,
                    Some((best_priority, best_sec, best_idx)) => {
                        priority < best_priority
                            || (priority == best_priority
                                && (sec_idx > best_sec
                                    || (sec_idx == best_sec && piece_idx > best_idx)))
                    }
                };
                if replace {
                    candidate = Some((priority, sec_idx, piece_idx));
                }
            }
        }
        let Some((_, sec_idx, piece_idx)) = candidate else {
            break;
        };
        dropped.push(sections[sec_idx][piece_idx].id.clone());
        sections = build_pieces(model, config, terminal_context, active, &dropped);
    }
    let left_w = section_width(&sections[0], component_sep);
    let right_w = section_width(&sections[2], component_sep);
    let center_w = section_width(&sections[1], component_sep);

    // Left section.
    if left_w > 0 {
        render_section(
            buf,
            area,
            y,
            left_edge,
            width,
            &sections[0],
            separator,
            separator_style,
        );
    }
    // Right section.
    if right_w > 0 && right_w <= width {
        let right_start = left_edge.saturating_add((width - right_w) as u16);
        render_section(
            buf,
            area,
            y,
            right_start,
            right_w,
            &sections[2],
            separator,
            separator_style,
        );
    }
    // Center section only when it fits between left and right without overlap.
    if center_w > 0 {
        let left_end = left_w;
        let right_start = width.saturating_sub(right_w);
        let gap = section_gap_w.max(1);
        let enough_space = left_end + gap + center_w + gap <= right_start;
        if enough_space {
            let available = right_start.saturating_sub(left_end);
            let center_start = left_end + (available.saturating_sub(center_w)) / 2;
            render_section(
                buf,
                area,
                y,
                left_edge.saturating_add(center_start as u16),
                center_w,
                &sections[1],
                separator,
                separator_style,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lugide_config::{
        default_statusline_components, StatuslineComponentConfig, StatuslineCondition,
    };

    fn model() -> StatuslineModel {
        StatuslineModel {
            mode: Mode::Normal,
            mode_slug: "normal",
            mode_label: "NORMAL".to_string(),
            buffer_kind: StatuslineBufferKind::File,
            filename: "main.rs".to_string(),
            path: "src".to_string(),
            filetype: "rust".to_string(),
            modified: false,
            readonly: false,
            line: 1,
            col: 1,
            line_count: 10,
            progress: 10,
            search_pattern: None,
            search_count: 0,
            selection: None,
            encoding: "UTF-8".to_string(),
            line_ending: "LF".to_string(),
            context: None,
        }
    }

    fn render(model: &StatuslineModel, config: &StatuslineConfig, width: u16) -> String {
        let area = Rect::new(0, 0, width, 2);
        let status = Rect::new(0, 1, width, 1);
        let mut buffer = RenderBuffer::empty(area);
        render_statusline(&mut buffer, area, status, model, config, true, None);
        let mut out = String::new();
        for x in 0..width {
            if let Some(cell) = buffer.cell((x, 1)) {
                out.push_str(cell.symbol());
            }
        }
        out
    }

    #[test]
    fn default_statusline_renders_segmented_components_and_contexts() {
        let config = StatuslineConfig::default();
        let text = render(&model(), &config, 120);
        assert!(text.contains("NORMAL"), "{text:?}");
        assert!(text.contains("main.rs"));
        assert!(text.contains("src"));
        assert!(text.contains("rust"));
        assert!(text.contains("1:1"));
        assert!(text.contains("10%"));
        assert!(text.contains("UTF-8"));
        assert!(text.contains("LF"));
        assert!(text.contains("│"));

        let mut modified = model();
        modified.modified = true;
        modified.readonly = true;
        modified.search_pattern = Some("foo".to_string());
        modified.search_count = 3;
        modified.line = 5;
        modified.col = 4;
        modified.progress = 50;
        modified.selection = Some("VISUAL 2L".to_string());
        let text = render(&modified, &config, 140);
        assert!(text.contains("[+]"), "{text:?}");
        assert!(text.contains("[RO]"));
        assert!(text.contains("/foo [3]"));
        assert!(text.contains("VISUAL 2L"));
        assert!(text.contains("5:4"));
        assert!(text.contains("50%"));

        let mut directory = model();
        directory.buffer_kind = StatuslineBufferKind::Directory;
        directory.filename = "project".to_string();
        directory.path = "/tmp".to_string();
        directory.filetype = "directory".to_string();
        directory.context = Some("[dir] file src/main.rs 1.2 KiB rw-r--r--".to_string());
        let text = render(&directory, &config, 140);
        assert!(text.contains("[dir]"), "{text:?}");
        assert!(text.contains("1.2 KiB"));
        assert!(text.contains("directory"));

        let mut terminal = model();
        terminal.mode = Mode::Terminal;
        terminal.mode_slug = "terminal";
        terminal.mode_label = "TERMINAL".to_string();
        terminal.buffer_kind = StatuslineBufferKind::Terminal;
        terminal.filename = "term://tmp//1:$SHELL".to_string();
        terminal.filetype = "terminal".to_string();
        terminal.context = Some("[Terminal]".to_string());
        let area = Rect::new(0, 0, 100, 2);
        let status = Rect::new(0, 1, 100, 1);
        let mut buffer = RenderBuffer::empty(area);
        render_statusline(
            &mut buffer,
            area,
            status,
            &terminal,
            &config,
            true,
            Some("[Terminal SCROLL]"),
        );
        let mut out = String::new();
        for x in 0..100 {
            out.push_str(buffer.cell((x, 1)).unwrap().symbol());
        }
        assert!(out.contains("TERMINAL"), "{out:?}");
        assert!(out.contains("[Terminal SCROLL]"));
    }

    #[test]
    fn statusline_adapts_to_narrow_widths_and_resize() {
        let config = StatuslineConfig::default();
        let wide = render(&model(), &config, 120);
        assert!(wide.contains("UTF-8"));
        let narrow = render(&model(), &config, 28);
        assert!(narrow.contains("NORMAL"), "{narrow:?}");
        assert!(narrow.contains("main.rs"), "{narrow:?}");
        assert!(narrow.contains("1:1"), "{narrow:?}");
        assert!(!narrow.contains("UTF-8"));
        assert!(UnicodeWidthStr::width(narrow.as_str()) <= 28);
        let tiny = render(&model(), &config, 10);
        assert!(UnicodeWidthStr::width(tiny.as_str()) <= 10);
        assert!(tiny.contains("NORM") || tiny.contains("NORMAL"));
        let zero = render(&model(), &config, 0);
        assert!(zero.is_empty());
        let disabled = StatuslineConfig {
            enabled: false,
            ..StatuslineConfig::default()
        };
        assert_eq!(render(&model(), &disabled, 40).trim(), "");
    }

    #[test]
    fn statusline_respects_configuration_components_style_and_conditions() {
        let mut config = StatuslineConfig {
            component_separator: " | ".to_string(),
            theme: lugide_config::StatuslineTheme {
                accent: "magenta".to_string(),
                ..lugide_config::StatuslineTheme::default()
            },
            components: default_statusline_components(),
            ..StatuslineConfig::default()
        };
        for component in &mut config.components {
            if component.id == "path" {
                component.enabled = false;
            }
            if component.id == "mode" {
                component.icon = Some("◆".to_string());
            }
        }
        config
            .components
            .retain(|component| component.id != "encoding");
        config.components.insert(
            0,
            StatuslineComponentConfig {
                id: "filename".to_string(),
                enabled: true,
                section: StatuslineSection::Left,
                icon: None,
                condition: StatuslineCondition::default(),
                custom_text: None,
            },
        );
        // Remove duplicated default filename definition.
        let mut seen = std::collections::HashSet::new();
        config
            .components
            .retain(|component| seen.insert(component.id.clone()));
        config.components.push(StatuslineComponentConfig {
            id: "custom".to_string(),
            enabled: true,
            section: StatuslineSection::Right,
            icon: None,
            condition: StatuslineCondition {
                modes: vec!["normal".to_string()],
                buffer_kinds: vec!["file".to_string()],
                only_if_modified: true,
                ..StatuslineCondition::default()
            },
            custom_text: Some("WORK".to_string()),
        });
        let text = render(&model(), &config, 150);
        assert!(text.contains(" | "), "{text:?}");
        assert!(!text.contains("src"));
        assert!(!text.contains("UTF-8"));
        assert!(!text.contains("WORK")); // modified condition false
        assert!(text.contains("◆ NORMAL"));
        let mut modified = model();
        modified.modified = true;
        let text = render(&modified, &config, 150);
        assert!(text.contains("WORK"), "{text:?}");
        let mut insert = modified.clone();
        insert.mode = Mode::Insert;
        insert.mode_slug = "insert";
        insert.mode_label = "INSERT".to_string();
        let text = render(&insert, &config, 150);
        assert!(!text.contains("WORK"));
    }
}
