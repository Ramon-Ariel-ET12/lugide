//! Child graphics capture: streaming escape-sequence filter plus Kitty Graphics
//! Protocol and iTerm2 inline image stores.

use crate::{GraphicsImage, GraphicsPlacement};
use base64::Engine as _;
use std::collections::HashMap;
use std::path::PathBuf;

/// Upper bound for a single intercepted escape sequence; longer unterminated
/// sequences are passed through instead of buffered forever.
const MAX_SEQUENCE_BYTES: usize = 16 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;
const MAX_TOTAL_IMAGE_BYTES: usize = 128 * 1024 * 1024;
const MAX_IMAGES: usize = 64;
const MAX_PLACEMENTS: usize = 4096;
const MAX_BASE64_BYTES: usize = MAX_IMAGE_BYTES * 2;

/// A piece produced by the streaming filter.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum FilterPiece {
    /// Plain text/escape data to feed to the VT parser.
    Text(Vec<u8>),
    /// Kitty Graphics APC payload (everything after `ESC _ G`).
    Kitty(Vec<u8>),
    /// iTerm2 OSC 1337 `File=` payload (everything after `1337;File=`).
    Iterm2(Vec<u8>),
}

/// Streaming filter that strips graphics escape sequences out of the child
/// byte stream while preserving everything else for `vt100`.
#[derive(Debug, Default)]
pub(crate) struct GraphicsFilter {
    pending: Vec<u8>,
}

impl GraphicsFilter {
    pub(crate) fn push(&mut self, bytes: &[u8]) {
        self.pending.extend_from_slice(bytes);
    }

    pub(crate) fn next_piece(&mut self) -> Option<FilterPiece> {
        if self.pending.is_empty() {
            return None;
        }

        let Some(esc_pos) = self.pending.iter().position(|&b| b == 0x1b) else {
            return Some(FilterPiece::Text(std::mem::take(&mut self.pending)));
        };

        if esc_pos > 0 {
            let text: Vec<u8> = self.pending.drain(..esc_pos).collect();
            return Some(FilterPiece::Text(text));
        }

        // pending[0] is ESC.
        if self.pending.len() < 2 {
            return None;
        }

        match self.pending[1] {
            b'_' | b']' => {
                let kind = self.pending[1];
                let mut term: Option<(usize, usize)> = None;
                let mut i = 2;
                while i < self.pending.len() {
                    let b = self.pending[i];
                    if b == 0x07 || b == 0x9c {
                        term = Some((i, i + 1));
                        break;
                    }
                    if b == 0x1b {
                        if i + 1 >= self.pending.len() {
                            // Might be the start of ST split across chunks.
                            return None;
                        }
                        if self.pending[i + 1] == b'\\' {
                            term = Some((i, i + 2));
                            break;
                        }
                    }
                    i += 1;
                }

                let Some((content_end, consume_end)) = term else {
                    if self.pending.len() > MAX_SEQUENCE_BYTES {
                        return Some(FilterPiece::Text(std::mem::take(&mut self.pending)));
                    }
                    return None;
                };

                let content = self.pending[2..content_end].to_vec();
                let full: Vec<u8> = self.pending[..consume_end].to_vec();
                self.pending.drain(..consume_end);

                if kind == b'_' {
                    if content.first() == Some(&b'G') {
                        return Some(FilterPiece::Kitty(content[1..].to_vec()));
                    }
                } else if content.starts_with(b"1337;File=") {
                    if let Some(rest) = content.get(10..) {
                        return Some(FilterPiece::Iterm2(rest.to_vec()));
                    }
                }
                Some(FilterPiece::Text(full))
            }
            _ => {
                // Not APC/OSC: hand the ESC to vt100 and continue scanning.
                let esc: Vec<u8> = self.pending.drain(..1).collect();
                Some(FilterPiece::Text(esc))
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
struct KittyControl {
    action: Option<char>,
    format: Option<u32>,
    medium: Option<char>,
    image_id: Option<u32>,
    placement_id: Option<u32>,
    more: bool,
    quiet: Option<u32>,
    width_px: Option<u32>,
    height_px: Option<u32>,
    cols: Option<u32>,
    rows: Option<u32>,
    x_pixel: Option<i32>,
    y_pixel: Option<i32>,
    x_cells: Option<i32>,
    y_cells: Option<i32>,
    z_index: Option<i32>,
    compression: Option<char>,
    delete: Option<char>,
    has_transmission_fields: bool,
}

#[derive(Debug)]
struct PendingKitty {
    control: KittyControl,
    payload: Vec<u8>,
}

#[derive(Debug, Default)]
pub(crate) struct GraphicsState {
    images: HashMap<u32, GraphicsImage>,
    placements: Vec<GraphicsPlacement>,
    total_image_bytes: usize,
    next_image_id: u32,
    pending_kitty: Option<PendingKitty>,
}

impl GraphicsState {
    pub(crate) fn new() -> Self {
        Self {
            next_image_id: 1,
            ..Self::default()
        }
    }

    pub(crate) fn image(&self, image_id: u32) -> Option<&GraphicsImage> {
        self.images.get(&image_id)
    }

    pub(crate) fn placements(
        &self,
        scrollback_offset: usize,
        rows: u16,
        cols: u16,
    ) -> Vec<GraphicsPlacement> {
        if scrollback_offset != 0 {
            return Vec::new();
        }
        self.placements
            .iter()
            .filter(|placement| placement.row < rows && placement.col < cols)
            .cloned()
            .collect()
    }

    pub(crate) fn handle_kitty(
        &mut self,
        content: &[u8],
        anchor_row: u16,
        anchor_col: u16,
        responses: &mut Vec<Vec<u8>>,
    ) {
        let split = content.iter().position(|&b| b == b';');
        let (control_bytes, payload) = match split {
            Some(index) => (&content[..index], &content[index + 1..]),
            None => (content, &[][..]),
        };
        let control = parse_kitty_control(control_bytes);

        if self.pending_kitty.is_some() {
            if !control.has_transmission_fields {
                let too_large = match self.pending_kitty.as_ref() {
                    Some(pending) => {
                        pending.payload.len().saturating_add(payload.len()) > MAX_BASE64_BYTES
                    }
                    None => false,
                };
                if too_large {
                    self.pending_kitty = None;
                    return;
                }
                if let Some(pending) = self.pending_kitty.as_mut() {
                    pending.payload.extend_from_slice(payload);
                }
                if !control.more {
                    if let Some(pending) = self.pending_kitty.take() {
                        self.finalize_kitty(pending, anchor_row, anchor_col, responses);
                    }
                }
                return;
            }
            // A new transmission starts before the previous one completed.
            self.pending_kitty = None;
        }

        if control.more {
            if payload.len() <= MAX_BASE64_BYTES {
                self.pending_kitty = Some(PendingKitty {
                    control,
                    payload: payload.to_vec(),
                });
            }
            return;
        }

        self.finalize_kitty(
            PendingKitty {
                control,
                payload: payload.to_vec(),
            },
            anchor_row,
            anchor_col,
            responses,
        );
    }

    fn finalize_kitty(
        &mut self,
        pending: PendingKitty,
        anchor_row: u16,
        anchor_col: u16,
        responses: &mut Vec<Vec<u8>>,
    ) {
        let PendingKitty { control, payload } = pending;
        let action = control.action.unwrap_or('t');

        match action {
            'q' => {
                if control.quiet != Some(1) {
                    let response = match control.image_id {
                        Some(id) => format!("\x1b_Gi={id};OK\x1b\\").into_bytes(),
                        None => b"\x1b_G;OK\x1b\\".to_vec(),
                    };
                    responses.push(response);
                }
            }
            't' | 'T' => {
                let Some(data) = decode_kitty_payload(&control, &payload) else {
                    return;
                };
                let id = match control.image_id {
                    Some(id) if id != 0 => id,
                    _ => self.allocate_id(),
                };
                let format = control.format.unwrap_or(32);
                let (width_px, height_px) = image_dimensions(format, &data, &control);
                let compressed = control.compression == Some('z');
                if !self.store_image(GraphicsImage {
                    id,
                    format,
                    width_px,
                    height_px,
                    data,
                    compressed,
                }) {
                    return;
                }
                if action == 'T' {
                    self.add_placement(id, anchor_row, anchor_col, &control);
                }
            }
            'p' => {
                if let Some(image_id) = control.image_id {
                    if self.images.contains_key(&image_id) {
                        self.add_placement(image_id, anchor_row, anchor_col, &control);
                    }
                }
            }
            'd' => match control.delete {
                Some('i') => {
                    if let Some(image_id) = control.image_id {
                        self.remove_image(image_id);
                    }
                }
                Some('I') => {
                    let placement_id = control.placement_id.unwrap_or(0);
                    match control.image_id {
                        Some(image_id) => self.placements.retain(|placement| {
                            !(placement.placement_id == placement_id
                                && placement.image_id == image_id)
                        }),
                        None => self
                            .placements
                            .retain(|placement| placement.placement_id != placement_id),
                    }
                }
                Some('a') => {
                    self.images.clear();
                    self.placements.clear();
                    self.total_image_bytes = 0;
                }
                Some('A') => {
                    self.placements.clear();
                }
                _ => {}
            },
            // Frame animation and unsupported actions are ignored gracefully.
            _ => {}
        }
    }

    fn add_placement(&mut self, image_id: u32, row: u16, col: u16, control: &KittyControl) {
        let placement = GraphicsPlacement {
            image_id,
            placement_id: control.placement_id.unwrap_or(0),
            row,
            col,
            cols: control.cols.unwrap_or(0),
            rows: control.rows.unwrap_or(0),
            x_pixel: control.x_pixel.unwrap_or(0),
            y_pixel: control.y_pixel.unwrap_or(0),
            x_offset_cells: control.x_cells.unwrap_or(0),
            y_offset_cells: control.y_cells.unwrap_or(0),
            z_index: control.z_index.unwrap_or(0),
        };
        self.placements.retain(|existing| {
            !(existing.image_id == placement.image_id
                && existing.placement_id == placement.placement_id)
        });
        if self.placements.len() >= MAX_PLACEMENTS {
            let excess = self.placements.len() + 1 - MAX_PLACEMENTS;
            self.placements.drain(..excess);
        }
        self.placements.push(placement);
    }

    pub(crate) fn handle_iterm(&mut self, content: &[u8], anchor_row: u16, anchor_col: u16) {
        let Some(colon) = content.iter().position(|&b| b == b':') else {
            return;
        };
        let args = &content[..colon];
        let data_b64 = &content[colon + 1..];
        if data_b64.len() > MAX_BASE64_BYTES {
            return;
        }
        let Some(data) = decode_base64(data_b64) else {
            return;
        };
        if data.len() > MAX_IMAGE_BYTES {
            return;
        }

        let mut cols = 0u32;
        let mut rows = 0u32;
        for part in args.split(|&b| b == b';') {
            let Some(eq) = part.iter().position(|&b| b == b'=') else {
                continue;
            };
            let key = &part[..eq];
            let value = &part[eq + 1..];
            let Ok(value) = std::str::from_utf8(value) else {
                continue;
            };
            match key {
                b"width" => {
                    if let Some(count) = parse_cell_extent(value) {
                        cols = count;
                    }
                }
                b"height" => {
                    if let Some(count) = parse_cell_extent(value) {
                        rows = count;
                    }
                }
                _ => {}
            }
        }

        let (width_px, height_px) = png_dimensions(&data).unwrap_or((0, 0));
        let id = self.allocate_id();
        if !self.store_image(GraphicsImage {
            id,
            format: 100,
            width_px,
            height_px,
            data,
            compressed: false,
        }) {
            return;
        }
        let control = KittyControl {
            cols: Some(cols),
            rows: Some(rows),
            ..KittyControl::default()
        };
        self.add_placement(id, anchor_row, anchor_col, &control);
    }

    fn store_image(&mut self, image: GraphicsImage) -> bool {
        if image.data.len() > MAX_IMAGE_BYTES {
            return false;
        }
        if let Some(old) = self.images.remove(&image.id) {
            self.total_image_bytes = self.total_image_bytes.saturating_sub(old.data.len());
        }
        while self.images.len() >= MAX_IMAGES
            || (!self.images.is_empty()
                && self.total_image_bytes.saturating_add(image.data.len()) > MAX_TOTAL_IMAGE_BYTES)
        {
            let Some(key) = self.images.keys().next().copied() else {
                break;
            };
            if let Some(removed) = self.images.remove(&key) {
                self.total_image_bytes = self.total_image_bytes.saturating_sub(removed.data.len());
                self.placements
                    .retain(|placement| placement.image_id != key);
            }
        }
        if self.total_image_bytes.saturating_add(image.data.len()) > MAX_TOTAL_IMAGE_BYTES {
            return false;
        }
        self.total_image_bytes = self.total_image_bytes.saturating_add(image.data.len());
        self.images.insert(image.id, image);
        true
    }

    fn remove_image(&mut self, image_id: u32) {
        if let Some(removed) = self.images.remove(&image_id) {
            self.total_image_bytes = self.total_image_bytes.saturating_sub(removed.data.len());
        }
        self.placements
            .retain(|placement| placement.image_id != image_id);
    }

    fn allocate_id(&mut self) -> u32 {
        let start = if self.next_image_id == 0 {
            1
        } else {
            self.next_image_id
        };
        let mut id = start;
        loop {
            if !self.images.contains_key(&id) {
                self.next_image_id = id.wrapping_add(1).max(1);
                return id;
            }
            id = id.wrapping_add(1).max(1);
            if id == start {
                self.next_image_id = id.wrapping_add(1).max(1);
                return id;
            }
        }
    }
}

fn parse_kitty_control(bytes: &[u8]) -> KittyControl {
    let mut control = KittyControl::default();
    for part in bytes.split(|&b| b == b',') {
        if part.is_empty() {
            continue;
        }
        let Some(eq) = part.iter().position(|&b| b == b'=') else {
            continue;
        };
        let key = &part[..eq];
        let value = &part[eq + 1..];
        let Ok(key_str) = std::str::from_utf8(key) else {
            continue;
        };
        let Ok(value_str) = std::str::from_utf8(value) else {
            continue;
        };
        let Some(key_char) = key_str.chars().next() else {
            continue;
        };
        if key_char != 'm' && key_char != 'q' {
            control.has_transmission_fields = true;
        }
        match key_char {
            'a' => control.action = value_str.chars().next(),
            'f' => control.format = value_str.parse::<u32>().ok(),
            't' => control.medium = value_str.chars().next(),
            'i' => control.image_id = value_str.parse::<u32>().ok(),
            'p' => control.placement_id = value_str.parse::<u32>().ok(),
            'm' => control.more = value_str.trim() == "1",
            'q' => control.quiet = value_str.parse::<u32>().ok(),
            's' => control.width_px = value_str.parse::<u32>().ok(),
            'v' => control.height_px = value_str.parse::<u32>().ok(),
            'c' => control.cols = value_str.parse::<u32>().ok(),
            'r' => control.rows = value_str.parse::<u32>().ok(),
            'x' => control.x_pixel = value_str.parse::<i32>().ok(),
            'y' => control.y_pixel = value_str.parse::<i32>().ok(),
            'X' => control.x_cells = value_str.parse::<i32>().ok(),
            'Y' => control.y_cells = value_str.parse::<i32>().ok(),
            'z' => control.z_index = value_str.parse::<i32>().ok(),
            'o' => control.compression = value_str.chars().next(),
            'd' => control.delete = value_str.chars().next(),
            _ => {}
        }
    }
    control
}

fn decode_kitty_payload(control: &KittyControl, payload: &[u8]) -> Option<Vec<u8>> {
    match control.medium.unwrap_or('d') {
        'd' => {
            if payload.len() > MAX_BASE64_BYTES {
                return None;
            }
            let data = decode_base64(payload)?;
            if data.len() > MAX_IMAGE_BYTES {
                return None;
            }
            Some(data)
        }
        'f' | 't' => read_payload_file(payload),
        // Shared-memory transmissions are not supported.
        _ => None,
    }
}

fn read_payload_file(payload: &[u8]) -> Option<Vec<u8>> {
    let raw = std::str::from_utf8(payload).ok()?.trim();
    if raw.is_empty() {
        return None;
    }
    let mut path = PathBuf::from(raw);
    if !path.exists() {
        if let Some(decoded) = decode_base64(raw.as_bytes()) {
            if let Ok(name) = String::from_utf8(decoded) {
                let candidate = PathBuf::from(name);
                if candidate.exists() {
                    path = candidate;
                }
            }
        }
    }
    let metadata = std::fs::metadata(&path).ok()?;
    if metadata.len() > MAX_IMAGE_BYTES as u64 {
        return None;
    }
    std::fs::read(&path).ok()
}

fn decode_base64(input: &[u8]) -> Option<Vec<u8>> {
    let filtered: Vec<u8> = input
        .iter()
        .copied()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    base64::engine::general_purpose::STANDARD
        .decode(&filtered)
        .ok()
}

fn image_dimensions(format: u32, data: &[u8], control: &KittyControl) -> (u32, u32) {
    if format == 100 {
        if let Some(dimensions) = png_dimensions(data) {
            return dimensions;
        }
    }
    (
        control.width_px.unwrap_or(0),
        control.height_px.unwrap_or(0),
    )
}

fn png_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if data.len() < 24 || &data[..8] != PNG_SIGNATURE || &data[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([data[16], data[17], data[18], data[19]]);
    let height = u32::from_be_bytes([data[20], data[21], data[22], data[23]]);
    Some((width, height))
}

fn parse_cell_extent(value: &str) -> Option<u32> {
    value.trim().parse::<u32>().ok()
}
