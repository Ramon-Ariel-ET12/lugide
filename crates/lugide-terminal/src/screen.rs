//! VT emulation state, scrollback handling, and snapshot conversion.

use crate::graphics::{FilterPiece, GraphicsFilter, GraphicsState};
use crate::{GraphicsImage, SessionId, TermCell, TermColor, TerminalSnapshot, DEFAULT_SCROLLBACK};
use std::num::NonZeroU16;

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
        let title = String::from_utf8_lossy(title).into_owned();
        if self.title.as_deref() != Some(title.as_str()) {
            self.title = Some(title);
            self.title_dirty = true;
        }
    }
}

pub(crate) struct TerminalScreen {
    parser: vt100::Parser<TerminalCallbacks>,
    filter: GraphicsFilter,
    graphics: GraphicsState,
    query_buffer: Vec<u8>,
}

impl TerminalScreen {
    pub(crate) fn new(rows: u16, cols: u16) -> Self {
        let rows = match NonZeroU16::new(rows.max(1)) {
            Some(value) => value,
            None => NonZeroU16::MIN,
        };
        let cols = match NonZeroU16::new(cols.max(1)) {
            Some(value) => value,
            None => NonZeroU16::MIN,
        };
        let parser = vt100::Parser::new_with_callbacks(
            rows,
            cols,
            DEFAULT_SCROLLBACK,
            TerminalCallbacks::default(),
        );
        Self {
            parser,
            filter: GraphicsFilter::default(),
            graphics: GraphicsState::new(),
            query_buffer: Vec::new(),
        }
    }

    pub(crate) fn process_output(&mut self, bytes: &[u8], responses: &mut Vec<Vec<u8>>) {
        self.query_buffer.extend_from_slice(bytes);
        self.filter.push(bytes);
        while let Some(piece) = self.filter.next_piece() {
            match piece {
                FilterPiece::Text(data) => self.parser.process(&data),
                FilterPiece::Kitty(content) => {
                    let (row, col) = self.parser.screen().cursor_position();
                    self.graphics.handle_kitty(&content, row, col, responses);
                }
                FilterPiece::Iterm2(content) => {
                    let (row, col) = self.parser.screen().cursor_position();
                    self.graphics.handle_iterm(&content, row, col);
                }
            }
        }
        self.respond_to_queries(responses);
    }

    fn respond_to_queries(&mut self, responses: &mut Vec<Vec<u8>>) {
        if self.query_buffer.len() > 128 * 1024 {
            let cutoff = self.query_buffer.len() - 16;
            self.query_buffer.drain(..cutoff);
        }
        let buf = std::mem::take(&mut self.query_buffer);
        let mut i = 0usize;
        let mut keep_from = None;
        while i < buf.len() {
            if buf[i] != 0x1b {
                i += 1;
                continue;
            }
            if i + 1 >= buf.len() {
                keep_from = Some(i);
                break;
            }
            match buf[i + 1] {
                b'_' | b']' => {
                    let mut j = i + 2;
                    let mut end = None;
                    while j < buf.len() {
                        if buf[j] == 0x07 || buf[j] == 0x9c {
                            end = Some(j + 1);
                            break;
                        }
                        if buf[j] == 0x1b {
                            if j + 1 >= buf.len() {
                                break;
                            }
                            if buf[j + 1] == b'\\' {
                                end = Some(j + 2);
                                break;
                            }
                        }
                        j += 1;
                    }
                    match end {
                        Some(next) => i = next,
                        None => {
                            keep_from = Some(i);
                            break;
                        }
                    }
                }
                b'[' => {
                    let mut j = i + 2;
                    let mut final_byte = None;
                    while j < buf.len() {
                        let b = buf[j];
                        if (0x40..=0x7e).contains(&b) {
                            final_byte = Some((b, j));
                            break;
                        }
                        if b == 0x1b {
                            break;
                        }
                        j += 1;
                    }
                    let Some((fb, end_pos)) = final_byte else {
                        if j >= buf.len() {
                            keep_from = Some(i);
                            break;
                        }
                        i = j;
                        continue;
                    };
                    let params = &buf[i + 2..end_pos];
                    if fb == b'c' && matches!(params, b"" | b"0") {
                        responses.push(b"\x1b[?1;2c".to_vec());
                    } else if fb == b'c' && matches!(params, b">" | b">0") {
                        responses.push(b"\x1b[>0;0;0c".to_vec());
                    } else if fb == b'n' && params == b"6" {
                        let (row, col) = self.parser.screen().cursor_position();
                        responses.push(
                            format!("\x1b[{};{}R", row.saturating_add(1), col.saturating_add(1))
                                .into_bytes(),
                        );
                    }
                    i = end_pos + 1;
                }
                _ => {
                    i += 1;
                }
            }
        }
        if let Some(start) = keep_from {
            if start < buf.len() {
                self.query_buffer = buf[start..].to_vec();
            }
        }
    }

    pub(crate) fn set_size(&mut self, cols: u16, rows: u16) {
        let Some(rows) = NonZeroU16::new(rows.max(1)) else {
            return;
        };
        let Some(cols) = NonZeroU16::new(cols.max(1)) else {
            return;
        };
        self.parser.set_size(rows, cols);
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

        TerminalSnapshot {
            id,
            rows,
            cols,
            cells,
            cursor,
            title: self.parser.callbacks().title(),
            alternate_screen: screen.alternate_screen(),
            scrollback_len,
            scrollback_offset,
            bracketed_paste: screen.bracketed_paste(),
            application_cursor: screen.application_cursor(),
            graphics: self.graphics.placements(scrollback_offset, rows, cols),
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
