//! VT emulation state, scrollback handling, query responses, and snapshot conversion.

use crate::graphics::{FilterPiece, GraphicsFilter, GraphicsState, ResponseSink};
use crate::{
    GraphicsCapabilities, GraphicsImage, SessionId, TermCell, TermColor, TerminalGeometry,
    TerminalSnapshot, DEFAULT_SCROLLBACK,
};
use std::num::NonZeroU16;

const MAX_TITLE_BYTES: usize = 256;
const MAX_RESPONSES_PER_CALL: usize = 128;
const INPUT_CHUNK_BYTES: usize = 32 * 1024;

#[derive(Debug, Default)]
pub(crate) struct TerminalCallbacks {
    title: Option<String>,
    title_dirty: bool,
}

impl TerminalCallbacks {
    pub(crate) fn title(&self) -> Option<String> {
        self.title.clone()
    }

    pub(crate) fn take_title_event(&mut self) -> Option<String> {
        if self.title_dirty {
            self.title_dirty = false;
            self.title.clone()
        } else {
            None
        }
    }
}

impl vt100::Callbacks for TerminalCallbacks {
    fn set_window_title(&mut self, _screen: &mut vt100::Screen, title: &[u8]) {
        let decoded = String::from_utf8_lossy(title);
        let title = truncate_utf8(&decoded, MAX_TITLE_BYTES).to_string();
        if self.title.as_deref() != Some(title.as_str()) {
            self.title = Some(title);
            self.title_dirty = true;
        }
    }
}

fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

pub(crate) struct TerminalScreen {
    parser: vt100::Parser<TerminalCallbacks>,
    filter: GraphicsFilter,
    graphics: GraphicsState,
    geometry: TerminalGeometry,
}

impl TerminalScreen {
    pub(crate) fn new(rows: u16, cols: u16) -> Self {
        let rows_nz = NonZeroU16::new(rows.max(1)).unwrap_or(NonZeroU16::MIN);
        let cols_nz = NonZeroU16::new(cols.max(1)).unwrap_or(NonZeroU16::MIN);
        let parser = vt100::Parser::new_with_callbacks(
            rows_nz,
            cols_nz,
            DEFAULT_SCROLLBACK,
            TerminalCallbacks::default(),
        );
        let geometry = TerminalGeometry {
            rows: rows_nz.get(),
            cols: cols_nz.get(),
            pixel_width: 0,
            pixel_height: 0,
            cell_pixel_width: 0,
            cell_pixel_height: 0,
        };
        Self {
            parser,
            filter: GraphicsFilter::default(),
            graphics: GraphicsState::new(),
            geometry,
        }
    }

    pub(crate) fn set_capabilities(&mut self, caps: GraphicsCapabilities) {
        self.graphics.set_capabilities(caps);
    }

    pub(crate) fn set_geometry(&mut self, geometry: TerminalGeometry) {
        let rows = NonZeroU16::new(geometry.rows.max(1)).unwrap_or(NonZeroU16::MIN);
        let cols = NonZeroU16::new(geometry.cols.max(1)).unwrap_or(NonZeroU16::MIN);
        self.parser.set_size(rows, cols);
        self.geometry = geometry;
        self.geometry.rows = rows.get();
        self.geometry.cols = cols.get();
    }

    pub(crate) fn process_output(&mut self, bytes: &[u8], responses: &mut Vec<Vec<u8>>) {
        let mut sink = ResponseSink::new(responses, MAX_RESPONSES_PER_CALL);
        for chunk in bytes.chunks(INPUT_CHUNK_BYTES) {
            self.filter.push(chunk);
            while let Some(piece) = self.filter.next_piece() {
                match piece {
                    FilterPiece::Text(data) => {
                        self.parser.process(&data);
                        self.graphics
                            .set_alternate_screen(self.parser.screen().alternate_screen());
                    }
                    FilterPiece::Csi(sequence) => {
                        self.handle_csi(&sequence, &mut sink);
                        self.graphics
                            .set_alternate_screen(self.parser.screen().alternate_screen());
                    }
                    FilterPiece::Kitty(content) => {
                        let (row, col, alternate) = {
                            let screen = self.parser.screen();
                            let (row, col) = screen.cursor_position();
                            (row, col, screen.alternate_screen())
                        };
                        self.graphics
                            .handle_kitty(&content, row, col, alternate, &mut sink);
                    }
                    FilterPiece::Iterm2(content) => {
                        if self.graphics.iterm2_enabled() {
                            let (row, col, alternate) = {
                                let screen = self.parser.screen();
                                let (row, col) = screen.cursor_position();
                                (row, col, screen.alternate_screen())
                            };
                            self.graphics.handle_iterm(&content, row, col, alternate);
                        }
                    }
                }
            }
        }
    }

    fn handle_csi(&mut self, sequence: &[u8], sink: &mut ResponseSink) {
        if sequence.len() < 3 {
            self.parser.process(sequence);
            return;
        }
        let final_byte = sequence[sequence.len() - 1];
        let params = &sequence[2..sequence.len() - 1];
        match final_byte {
            b'c' if params.is_empty() || params == b"0" => {
                sink.push(b"\x1b[?1;2c".to_vec());
            }
            b'c' if params == b">" || params == b">0" => {
                sink.push(b"\x1b[>0;0;0c".to_vec());
            }
            b'n' if params == b"6" => {
                let (row, col) = self.parser.screen().cursor_position();
                sink.push(
                    format!("\x1b[{};{}R", row.saturating_add(1), col.saturating_add(1))
                        .into_bytes(),
                );
            }
            b'n' if params == b"?6" => {
                let (row, col) = self.parser.screen().cursor_position();
                sink.push(
                    format!(
                        "\x1b[?{};{};1R",
                        row.saturating_add(1),
                        col.saturating_add(1)
                    )
                    .into_bytes(),
                );
            }
            b't' if params == b"14" => {
                let height = self.geometry.pixel_height;
                let width = self.geometry.pixel_width;
                sink.push(format!("\x1b[4;{height};{width}t").into_bytes());
            }
            b't' if params == b"16" => {
                let height = self.cell_pixel_height();
                let width = self.cell_pixel_width();
                sink.push(format!("\x1b[6;{height};{width}t").into_bytes());
            }
            b't' if params == b"18" => {
                let (rows, cols) = self.viewport_size();
                sink.push(format!("\x1b[8;{rows};{cols}t").into_bytes());
            }
            _ => self.parser.process(sequence),
        }
    }

    fn viewport_size(&self) -> (u16, u16) {
        let (rows_nz, cols_nz) = self.parser.screen().size();
        let rows = if self.geometry.rows > 0 {
            self.geometry.rows
        } else {
            rows_nz.get()
        };
        let cols = if self.geometry.cols > 0 {
            self.geometry.cols
        } else {
            cols_nz.get()
        };
        (rows, cols)
    }

    fn cell_pixel_width(&self) -> u16 {
        if self.geometry.cell_pixel_width > 0 {
            return self.geometry.cell_pixel_width;
        }
        let (_, cols) = self.viewport_size();
        if self.geometry.pixel_width > 0 && cols > 0 {
            let value = u32::from(self.geometry.pixel_width) / u32::from(cols);
            u16::try_from(value).unwrap_or(u16::MAX)
        } else {
            0
        }
    }

    fn cell_pixel_height(&self) -> u16 {
        if self.geometry.cell_pixel_height > 0 {
            return self.geometry.cell_pixel_height;
        }
        let (rows, _) = self.viewport_size();
        if self.geometry.pixel_height > 0 && rows > 0 {
            let value = u32::from(self.geometry.pixel_height) / u32::from(rows);
            u16::try_from(value).unwrap_or(u16::MAX)
        } else {
            0
        }
    }

    pub(crate) fn application_cursor(&self) -> bool {
        self.parser.screen().application_cursor()
    }

    pub(crate) fn take_title_event(&mut self) -> Option<String> {
        self.parser.callbacks_mut().take_title_event()
    }

    pub(crate) fn scroll(&mut self, delta: isize) {
        let screen = self.parser.screen_mut();
        let len = screen.scrollback_len();
        let current = screen.scrollback();
        let target = if delta >= 0 {
            current.saturating_add(delta as usize).min(len)
        } else {
            current.saturating_sub(delta.unsigned_abs())
        };
        screen.set_scrollback(target);
    }

    pub(crate) fn scroll_to_bottom(&mut self) {
        self.parser.screen_mut().set_scrollback(0);
    }

    pub(crate) fn snapshot(&self, id: SessionId) -> TerminalSnapshot {
        let screen = self.parser.screen();
        let (rows_nz, cols_nz) = screen.size();
        let rows = rows_nz.get();
        let cols = cols_nz.get();

        let mut cells = Vec::with_capacity(usize::from(rows));
        for row in 0..rows {
            let mut output_row = Vec::with_capacity(usize::from(cols));
            for col in 0..cols {
                let cell = match screen.cell(row, col) {
                    Some(cell) => convert_cell(cell),
                    None => TermCell::default(),
                };
                output_row.push(cell);
            }
            cells.push(output_row);
        }

        let scrollback_offset = screen.scrollback();
        let scrollback_len = screen.scrollback_len();
        let cursor = if scrollback_offset == 0 && !screen.hide_cursor() {
            Some(screen.cursor_position())
        } else {
            None
        };
        let alternate_screen = screen.alternate_screen();

        TerminalSnapshot {
            id,
            rows,
            cols,
            cells,
            cursor,
            title: self.parser.callbacks().title(),
            alternate_screen,
            scrollback_len,
            scrollback_offset,
            bracketed_paste: screen.bracketed_paste(),
            application_cursor: screen.application_cursor(),
            graphics: self
                .graphics
                .placements(scrollback_offset, rows, cols, alternate_screen),
        }
    }

    pub(crate) fn image(&self, image_id: u32) -> Option<&GraphicsImage> {
        self.graphics.image(image_id)
    }
}

fn convert_cell(cell: &vt100::Cell) -> TermCell {
    let raw = cell.contents();
    TermCell {
        contents: if raw.is_empty() {
            " ".to_string()
        } else {
            raw.to_string()
        },
        fg: convert_color(cell.fgcolor()),
        bg: convert_color(cell.bgcolor()),
        bold: cell.bold(),
        dim: cell.dim(),
        italic: cell.italic(),
        underline: cell.underline(),
        inverse: cell.inverse(),
        wide: cell.is_wide(),
        wide_continuation: cell.is_wide_continuation(),
    }
}

fn convert_color(color: vt100::Color) -> TermColor {
    match color {
        vt100::Color::Default => TermColor::Default,
        vt100::Color::Idx(index) => TermColor::Indexed(index),
        vt100::Color::Rgb(red, green, blue) => TermColor::Rgb(red, green, blue),
    }
}
