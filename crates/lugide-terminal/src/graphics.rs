//! Child graphics capture: streaming escape-sequence filter plus Kitty Graphics
//! Protocol and iTerm2 inline image stores.

use crate::{GraphicsCapabilities, GraphicsImage, GraphicsPlacement};
use base64::Engine as _;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::PathBuf;

/// Upper bound for a single intercepted APC/OSC sequence or partial CSI kept in
/// the filter. Unterminated APC/OSC sequences larger than this are discarded
/// until their terminator rather than being forwarded to `vt100`.
const MAX_PENDING_SEQUENCE_BYTES: usize = 1024 * 1024;
/// Upper bound for a single CSI sequence held by the filter.
const MAX_CSI_BYTES: usize = 64;
/// Upper bound for one encoded Kitty transfer payload (all chunks combined).
const MAX_ENCODED_KITTY_BYTES: usize = 8 * 1024 * 1024;
/// Upper bound for decoded/stored bytes of one image.
const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_TOTAL_IMAGE_BYTES: usize = 32 * 1024 * 1024;
const MAX_IMAGES: usize = 64;
const MAX_PLACEMENTS: usize = 4096;
const MAX_FILE_PATH_BYTES: usize = 4096;

/// Bounded response sink: prevents response amplification from query floods.
pub(crate) struct ResponseSink<'a> {
    responses: &'a mut Vec<Vec<u8>>,
    remaining: usize,
}

impl<'a> ResponseSink<'a> {
    pub(crate) fn new(responses: &'a mut Vec<Vec<u8>>, limit: usize) -> Self {
        Self {
            responses,
            remaining: limit,
        }
    }

    pub(crate) fn push(&mut self, response: Vec<u8>) {
        if self.remaining == 0 {
            return;
        }
        self.remaining -= 1;
        self.responses.push(response);
    }
}

/// A piece produced by the streaming filter.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum FilterPiece {
    /// Plain text/escape data to feed to the VT parser.
    Text(Vec<u8>),
    /// Complete CSI sequence (starting with `ESC [` and ending with its final byte).
    Csi(Vec<u8>),
    /// Kitty Graphics APC payload (everything after `ESC _ G`).
    Kitty(Vec<u8>),
    /// iTerm2 OSC 1337 `File=` payload (everything after `1337;File=`).
    Iterm2(Vec<u8>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SequenceKind {
    Apc,
    Osc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FilterState {
    Ground,
    Esc,
    Csi,
    Sequence(SequenceKind),
    Discard,
}

/// Streaming filter that strips graphics escape sequences out of the child
/// byte stream while preserving everything else for `vt100`.
///
/// Scanning is incremental: each byte is examined once; `scanned` tracks the
/// next unexamined offset in the active buffer and `head` avoids repeated
/// front-draining.
pub(crate) struct GraphicsFilter {
    buffer: Vec<u8>,
    head: usize,
    state: FilterState,
    scanned: usize,
}

impl Default for GraphicsFilter {
    fn default() -> Self {
        Self {
            buffer: Vec::new(),
            head: 0,
            state: FilterState::Ground,
            scanned: 0,
        }
    }
}

impl GraphicsFilter {
    pub(crate) fn push(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if self.head >= self.buffer.len() {
            self.buffer.clear();
            self.head = 0;
        } else if self.head >= 8192 && self.head * 2 >= self.buffer.len() {
            self.buffer.drain(..self.head);
            self.head = 0;
        }
        self.buffer.extend_from_slice(bytes);
    }

    fn active(&self) -> &[u8] {
        &self.buffer[self.head..]
    }

    fn active_len(&self) -> usize {
        self.buffer.len() - self.head
    }

    fn consume(&mut self, n: usize) {
        self.head += n;
        if self.head >= self.buffer.len() {
            self.buffer.clear();
            self.head = 0;
        } else if self.head >= 8192 && self.head * 2 >= self.buffer.len() {
            self.buffer.drain(..self.head);
            self.head = 0;
        }
    }

    fn take_active(&mut self) -> Vec<u8> {
        let out = self.active().to_vec();
        let len = self.active_len();
        self.consume(len);
        out
    }

    pub(crate) fn next_piece(&mut self) -> Option<FilterPiece> {
        loop {
            match self.state {
                FilterState::Ground => {
                    if self.active_len() == 0 {
                        return None;
                    }
                    let esc_pos = self.active().iter().position(|&b| b == 0x1b);
                    match esc_pos {
                        Some(0) => {
                            self.state = FilterState::Esc;
                            self.scanned = 1;
                        }
                        Some(pos) => {
                            let text = self.active()[..pos].to_vec();
                            self.consume(pos);
                            return Some(FilterPiece::Text(text));
                        }
                        None => {
                            let text = self.take_active();
                            return Some(FilterPiece::Text(text));
                        }
                    }
                }
                FilterState::Esc => {
                    if self.active_len() < 2 {
                        return None;
                    }
                    let second = self.active()[1];
                    match second {
                        b'_' => {
                            self.state = FilterState::Sequence(SequenceKind::Apc);
                            self.scanned = 2;
                        }
                        b']' => {
                            self.state = FilterState::Sequence(SequenceKind::Osc);
                            self.scanned = 2;
                        }
                        b'[' => {
                            self.state = FilterState::Csi;
                            self.scanned = 2;
                        }
                        _ => {
                            self.consume(1);
                            self.state = FilterState::Ground;
                            self.scanned = 0;
                            return Some(FilterPiece::Text(vec![0x1b]));
                        }
                    }
                }
                FilterState::Csi => {
                    let len = self.active_len();
                    if len < 3 {
                        return None;
                    }
                    let mut i = self.scanned.max(2).min(len);
                    let mut result: Option<Result<usize, usize>> = None;
                    while i < len {
                        let b = self.active()[i];
                        if (0x40..=0x7e).contains(&b) {
                            result = Some(Ok(i + 1));
                            break;
                        }
                        if !(0x20..=0x3f).contains(&b) {
                            result = Some(Err(i + 1));
                            break;
                        }
                        i += 1;
                    }
                    match result {
                        Some(Ok(end)) => {
                            let seq = self.active()[..end].to_vec();
                            self.consume(end);
                            self.state = FilterState::Ground;
                            self.scanned = 0;
                            return Some(FilterPiece::Csi(seq));
                        }
                        Some(Err(end)) => {
                            let bytes = self.active()[..end].to_vec();
                            self.consume(end);
                            self.state = FilterState::Ground;
                            self.scanned = 0;
                            return Some(FilterPiece::Text(bytes));
                        }
                        None => {
                            self.scanned = i;
                            if len.saturating_sub(2) > MAX_CSI_BYTES {
                                let bytes = self.take_active();
                                self.state = FilterState::Ground;
                                self.scanned = 0;
                                return Some(FilterPiece::Text(bytes));
                            }
                            return None;
                        }
                    }
                }
                FilterState::Sequence(kind) => {
                    let len = self.active_len();
                    let mut i = self.scanned.max(2).min(len);
                    let mut end: Option<(usize, usize)> = None;
                    while i < len {
                        let b = self.active()[i];
                        if b == 0x07 || b == 0x9c {
                            end = Some((i, i + 1));
                            break;
                        }
                        if b == 0x1b {
                            if i + 1 >= len {
                                break;
                            }
                            if self.active()[i + 1] == b'\\' {
                                end = Some((i, i + 2));
                                break;
                            }
                            i += 1;
                            continue;
                        }
                        i += 1;
                    }
                    if let Some((content_end, consume_end)) = end {
                        let piece = {
                            let active = &self.buffer[self.head..];
                            let content = &active[2..content_end];
                            match kind {
                                SequenceKind::Apc if content.first() == Some(&b'G') => {
                                    FilterPiece::Kitty(content[1..].to_vec())
                                }
                                SequenceKind::Osc if content.starts_with(b"1337;File=") => {
                                    FilterPiece::Iterm2(content[10..].to_vec())
                                }
                                _ => FilterPiece::Text(active[..consume_end].to_vec()),
                            }
                        };
                        self.consume(consume_end);
                        self.state = FilterState::Ground;
                        self.scanned = 0;
                        return Some(piece);
                    }
                    self.scanned = i;
                    if len > MAX_PENDING_SEQUENCE_BYTES {
                        self.take_active();
                        self.state = FilterState::Discard;
                        self.scanned = 0;
                        continue;
                    }
                    return None;
                }
                FilterState::Discard => {
                    let len = self.active_len();
                    if len == 0 {
                        return None;
                    }
                    let mut i = 0;
                    let mut end = None;
                    while i < len {
                        let b = self.active()[i];
                        if b == 0x07 || b == 0x9c {
                            end = Some(i + 1);
                            break;
                        }
                        if b == 0x1b && i + 1 < len && self.active()[i + 1] == b'\\' {
                            end = Some(i + 2);
                            break;
                        }
                        i += 1;
                    }
                    if let Some(end) = end {
                        self.consume(end);
                        self.state = FilterState::Ground;
                        self.scanned = 0;
                        continue;
                    }
                    let trailing_esc = self.active().last() == Some(&0x1b);
                    if trailing_esc {
                        self.consume(len - 1);
                    } else {
                        self.consume(len);
                    }
                    self.scanned = 0;
                    return None;
                }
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
    /// Kitty `s`/`v`: source image dimensions for raw formats.
    width_px: Option<u32>,
    height_px: Option<u32>,
    /// Kitty `x`/`y`: source rectangle origin in pixels.
    source_x: Option<i32>,
    source_y: Option<i32>,
    /// Kitty `w`/`h`: source rectangle size in pixels.
    source_width: Option<u32>,
    source_height: Option<u32>,
    cols: Option<u32>,
    rows: Option<u32>,
    /// Kitty `X`/`Y`: pixel offset within the anchor cell. These are stored in
    /// the legacy-named `x_offset_cells`/`y_offset_cells` placement fields.
    x_offset_cells: Option<i32>,
    y_offset_cells: Option<i32>,
    z_index: Option<i32>,
    compression: Option<char>,
    delete: Option<char>,
    unicode_placeholder: bool,
    requested_encoding: Option<String>,
    requested_chunked: bool,
    has_transmission_fields: bool,
}

struct PendingKitty {
    control: KittyControl,
    payload: Vec<u8>,
}

struct PlacementRecord {
    placement: GraphicsPlacement,
    alternate: bool,
}

pub(crate) struct GraphicsState {
    images: HashMap<u32, GraphicsImage>,
    placements: Vec<PlacementRecord>,
    total_image_bytes: usize,
    next_image_id: u32,
    next_placement_serial: u64,
    next_generation: u64,
    pending_kitty: Option<PendingKitty>,
    rejected_kitty_transfer: bool,
    discard_kitty_transfer: bool,
    capabilities: GraphicsCapabilities,
    alternate_screen: bool,
}

impl GraphicsState {
    pub(crate) fn new() -> Self {
        Self {
            images: HashMap::new(),
            placements: Vec::new(),
            total_image_bytes: 0,
            next_image_id: 1,
            next_placement_serial: 0,
            next_generation: 0,
            pending_kitty: None,
            rejected_kitty_transfer: false,
            discard_kitty_transfer: false,
            capabilities: GraphicsCapabilities {
                kitty: false,
                kitty_unicode_placeholders: false,
                kitty_cursor_policy: false,
                iterm2: false,
            },
            alternate_screen: false,
        }
    }

    pub(crate) fn set_capabilities(&mut self, caps: GraphicsCapabilities) {
        if !caps.kitty {
            self.pending_kitty = None;
            self.rejected_kitty_transfer = false;
            self.discard_kitty_transfer = false;
        }
        self.capabilities = caps;
    }

    pub(crate) fn iterm2_enabled(&self) -> bool {
        self.capabilities.iterm2
    }

    pub(crate) fn image(&self, image_id: u32) -> Option<&GraphicsImage> {
        self.images.get(&image_id)
    }

    pub(crate) fn placements(
        &self,
        scrollback_offset: usize,
        rows: u16,
        cols: u16,
        alternate_screen: bool,
    ) -> Vec<GraphicsPlacement> {
        if scrollback_offset != 0 {
            return Vec::new();
        }
        self.placements
            .iter()
            .filter(|record| {
                record.alternate == alternate_screen
                    && record.placement.row < rows
                    && record.placement.col < cols
            })
            .map(|record| record.placement.clone())
            .collect()
    }

    pub(crate) fn set_alternate_screen(&mut self, alternate: bool) {
        if self.alternate_screen && !alternate {
            self.placements.retain(|record| !record.alternate);
        }
        self.alternate_screen = alternate;
    }

    pub(crate) fn handle_kitty(
        &mut self,
        content: &[u8],
        anchor_row: u16,
        anchor_col: u16,
        alternate_screen: bool,
        sink: &mut ResponseSink,
    ) {
        let split = content.iter().position(|&b| b == b';');
        let (control_bytes, payload) = match split {
            Some(index) => (&content[..index], &content[index + 1..]),
            None => (content, &[][..]),
        };
        let control = parse_kitty_control(control_bytes);
        let action = control.action.unwrap_or('t');

        // Query actions never touch an in-progress chunked transfer and are
        // answered/validated independently of pending transmission state.
        if action == 'q' {
            self.handle_query(&control, payload, sink);
            return;
        }

        if !self.capabilities.kitty {
            if self.rejected_kitty_transfer {
                if !control.more {
                    self.rejected_kitty_transfer = false;
                }
                return;
            }
            self.respond_error(&control, "ENOTSUPPORTED", sink);
            if control.more {
                self.rejected_kitty_transfer = true;
            }
            return;
        }

        if self.discard_kitty_transfer {
            if !control.has_transmission_fields {
                if !control.more {
                    self.discard_kitty_transfer = false;
                }
                return;
            }
            self.discard_kitty_transfer = false;
        }

        if self.pending_kitty.is_some() {
            if !control.has_transmission_fields {
                let too_large = self
                    .pending_kitty
                    .as_ref()
                    .map(|pending| {
                        pending.payload.len().saturating_add(payload.len())
                            > MAX_ENCODED_KITTY_BYTES
                    })
                    .unwrap_or(false);
                if too_large {
                    if let Some(pending) = self.pending_kitty.take() {
                        self.respond_error(&pending.control, "E2BIG", sink);
                    }
                    self.discard_kitty_transfer = true;
                    return;
                }
                let finished = !control.more;
                if let Some(pending) = self.pending_kitty.as_mut() {
                    pending.payload.extend_from_slice(payload);
                    if finished {
                        pending.control.more = false;
                    }
                }
                if finished {
                    if let Some(pending) = self.pending_kitty.take() {
                        let PendingKitty {
                            control,
                            payload: pending_payload,
                        } = pending;
                        self.finalize_kitty(
                            control,
                            &pending_payload,
                            anchor_row,
                            anchor_col,
                            alternate_screen,
                            sink,
                        );
                    }
                }
                return;
            }
            if let Some(pending) = self.pending_kitty.take() {
                self.respond_error(&pending.control, "EINVAL", sink);
            }
        }

        if payload.len() > MAX_ENCODED_KITTY_BYTES {
            self.respond_error(&control, "E2BIG", sink);
            if control.more {
                self.discard_kitty_transfer = true;
            }
            return;
        }
        if control.more {
            self.pending_kitty = Some(PendingKitty {
                control,
                payload: payload.to_vec(),
            });
            return;
        }

        self.finalize_kitty(
            control,
            payload,
            anchor_row,
            anchor_col,
            alternate_screen,
            sink,
        );
    }

    fn handle_query(&mut self, control: &KittyControl, payload: &[u8], sink: &mut ResponseSink) {
        if !self.capabilities.kitty {
            self.respond_error(control, "ENOTSUPPORTED", sink);
            return;
        }
        if let Some(requested) = control.requested_encoding.as_deref() {
            // Feature query: echo `e=<action>` only for actions actually
            // supported, and only echo feature keys Lugide can forward.
            let mut extra: Vec<&str> = Vec::new();
            if requested == "T" && self.capabilities.kitty {
                extra.push("e=T");
                if control.requested_chunked && self.capabilities.kitty_cursor_policy {
                    extra.push("C=1");
                }
                if control.unicode_placeholder && self.capabilities.kitty_unicode_placeholders {
                    extra.push("U=1");
                }
            }
            let mut part = image_id_control_part(control.image_id);
            if !part.is_empty() {
                if !extra.is_empty() {
                    part.push(',');
                    part.push_str(&extra.join(","));
                }
                self.respond_ok_part(control, &part, sink);
            }
            return;
        }
        let medium = control.medium.unwrap_or('d');
        if !matches!(medium, 'd' | 'f' | 't') {
            self.respond_error(control, "ENOTSUPPORTED", sink);
            return;
        }
        let format = control.format.unwrap_or(32);
        if !matches!(format, 8 | 16 | 24 | 32 | 100) {
            self.respond_error(control, "EINVAL", sink);
            return;
        }
        let data = match medium {
            'd' => decode_base64(payload),
            _ => read_payload_file(payload),
        };
        let Some(data) = data else {
            self.respond_error(control, "EINVAL", sink);
            return;
        };
        if data.len() > MAX_IMAGE_BYTES {
            self.respond_error(control, "E2BIG", sink);
            return;
        }
        if format != 100 {
            let width = control.width_px.unwrap_or(0);
            let height = control.height_px.unwrap_or(0);
            if width == 0 || height == 0 {
                self.respond_error(control, "EINVAL", sink);
                return;
            }
            let bytes_per_pixel = match format {
                8 => 1u64,
                16 => 2u64,
                24 => 3u64,
                32 => 4u64,
                _ => 0,
            };
            let expected = u64::from(width)
                .saturating_mul(u64::from(height))
                .saturating_mul(bytes_per_pixel);
            if data.len() as u64 != expected {
                self.respond_error(control, "EINVAL", sink);
                return;
            }
        }
        let part = image_id_control_part(control.image_id);
        self.respond_ok_part(control, &part, sink);
    }

    fn finalize_kitty(
        &mut self,
        control: KittyControl,
        payload: &[u8],
        anchor_row: u16,
        anchor_col: u16,
        alternate_screen: bool,
        sink: &mut ResponseSink,
    ) {
        let action = control.action.unwrap_or('t');
        match action {
            'q' => self.handle_query(&control, payload, sink),
            't' | 'T' => {
                if control.unicode_placeholder {
                    // Kitty U=1 Unicode placeholders require decoding U+10EEEE
                    // placeholder cells, combining diacritics and foreground-colour
                    // image ids in the renderer. That is not implemented here, so
                    // reject instead of creating a mispositioned direct placement.
                    self.respond_error(&control, "ENOTSUPPORTED", sink);
                    return;
                }
                let Some(data) = decode_kitty_payload(&control, payload) else {
                    self.respond_error(&control, "EINVAL", sink);
                    return;
                };
                let explicit_id = control.image_id.filter(|id| *id != 0);
                let id = explicit_id.unwrap_or_else(|| self.allocate_id());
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
                    generation: 0,
                }) {
                    self.respond_error(&control, "E2BIG", sink);
                    return;
                }
                if action == 'T' {
                    self.add_placement(id, anchor_row, anchor_col, alternate_screen, &control);
                }
                if explicit_id.is_some() {
                    let part = if action == 'T' {
                        placement_control_part(&control, id)
                    } else {
                        format!("i={id}")
                    };
                    self.respond_ok_part(&control, &part, sink);
                }
            }
            'p' => {
                if control.unicode_placeholder {
                    self.respond_error(&control, "ENOTSUPPORTED", sink);
                    return;
                }
                let Some(image_id) = control.image_id.filter(|id| *id != 0) else {
                    self.respond_error(&control, "EINVAL", sink);
                    return;
                };
                if !self.images.contains_key(&image_id) {
                    self.respond_error(&control, "ENOENT", sink);
                    return;
                }
                self.add_placement(image_id, anchor_row, anchor_col, alternate_screen, &control);
                let part = placement_control_part(&control, image_id);
                self.respond_ok_part(&control, &part, sink);
            }
            'd' => match control.delete {
                Some(delete) => match self.handle_delete(delete, &control, alternate_screen) {
                    Ok(()) => {
                        let part = delete_control_part(&control);
                        self.respond_ok_part(&control, &part, sink);
                    }
                    Err(code) => self.respond_error(&control, code, sink),
                },
                None => {
                    self.delete_visible(alternate_screen, false);
                    let part = delete_control_part(&control);
                    self.respond_ok_part(&control, &part, sink);
                }
            },
            // Animation and other unsupported actions receive an explicit error
            // rather than a misleading acknowledgement.
            _ => self.respond_error(&control, "ENOTSUPPORTED", sink),
        }
    }

    fn handle_delete(
        &mut self,
        delete: char,
        control: &KittyControl,
        alternate_screen: bool,
    ) -> Result<(), &'static str> {
        match delete {
            'a' => {
                self.delete_visible(alternate_screen, false);
                Ok(())
            }
            'A' => {
                self.delete_visible(alternate_screen, true);
                Ok(())
            }
            'i' | 'I' => {
                let image_id = control.image_id.filter(|id| *id != 0).ok_or("EINVAL")?;
                let uppercase = delete == 'I';
                if let Some(placement_id) = control.placement_id.filter(|p| *p != 0) {
                    self.placements.retain(|record| {
                        !(record.placement.image_id == image_id
                            && record.placement.placement_id == placement_id)
                    });
                    if uppercase
                        && !self
                            .placements
                            .iter()
                            .any(|record| record.placement.image_id == image_id)
                    {
                        self.remove_image_data(image_id);
                    }
                } else {
                    self.placements
                        .retain(|record| record.placement.image_id != image_id);
                    if uppercase {
                        self.remove_image_data(image_id);
                    }
                }
                Ok(())
            }
            _ => Err("ENOTSUPPORTED"),
        }
    }

    fn delete_visible(&mut self, alternate_screen: bool, free_data: bool) {
        self.placements
            .retain(|record| record.alternate != alternate_screen);
        if free_data {
            let referenced: HashSet<u32> = self
                .placements
                .iter()
                .map(|record| record.placement.image_id)
                .collect();
            self.images.retain(|id, _| referenced.contains(id));
            self.total_image_bytes = self.images.values().map(|image| image.data.len()).sum();
        }
    }

    fn add_placement(
        &mut self,
        image_id: u32,
        row: u16,
        col: u16,
        alternate_screen: bool,
        control: &KittyControl,
    ) {
        let placement_id = control.placement_id.unwrap_or(0);
        self.next_placement_serial = self.next_placement_serial.wrapping_add(1).max(1);
        let serial = self.next_placement_serial;
        // Explicit placement ids replace previous placements with the same
        // (image, placement) pair. placement_id 0 is anonymous: every
        // occurrence is a distinct placement (including repeated p=0).
        if placement_id != 0 {
            self.placements.retain(|record| {
                !(record.placement.image_id == image_id
                    && record.placement.placement_id == placement_id)
            });
        }
        let placement = GraphicsPlacement {
            image_id,
            placement_id,
            row,
            col,
            cols: control.cols.unwrap_or(0),
            rows: control.rows.unwrap_or(0),
            x_pixel: control.source_x.unwrap_or(0),
            y_pixel: control.source_y.unwrap_or(0),
            x_offset_cells: control.x_offset_cells.unwrap_or(0),
            y_offset_cells: control.y_offset_cells.unwrap_or(0),
            z_index: control.z_index.unwrap_or(0),
            serial,
            unicode_placeholder: false,
            source_width: control.source_width.unwrap_or(0),
            source_height: control.source_height.unwrap_or(0),
        };
        if self.placements.len() >= MAX_PLACEMENTS {
            let excess = self.placements.len() + 1 - MAX_PLACEMENTS;
            self.placements.drain(..excess);
        }
        self.placements.push(PlacementRecord {
            placement,
            alternate: alternate_screen,
        });
    }

    pub(crate) fn handle_iterm(
        &mut self,
        content: &[u8],
        anchor_row: u16,
        anchor_col: u16,
        alternate_screen: bool,
    ) {
        if !self.capabilities.iterm2 {
            return;
        }
        let Some(colon) = content.iter().position(|&b| b == b':') else {
            return;
        };
        let args = &content[..colon];
        let data_b64 = &content[colon + 1..];
        if data_b64.len() > MAX_ENCODED_KITTY_BYTES {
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
            generation: 0,
        }) {
            return;
        }
        let control = KittyControl {
            cols: Some(cols),
            rows: Some(rows),
            ..KittyControl::default()
        };
        self.add_placement(id, anchor_row, anchor_col, alternate_screen, &control);
    }

    fn store_image(&mut self, mut image: GraphicsImage) -> bool {
        if image.data.len() > MAX_IMAGE_BYTES {
            return false;
        }
        if let Some(old) = self.images.remove(&image.id) {
            self.total_image_bytes = self.total_image_bytes.saturating_sub(old.data.len());
            self.placements
                .retain(|record| record.placement.image_id != image.id);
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
                    .retain(|record| record.placement.image_id != key);
            }
        }
        if self.total_image_bytes.saturating_add(image.data.len()) > MAX_TOTAL_IMAGE_BYTES {
            return false;
        }
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        image.generation = self.next_generation;
        self.total_image_bytes = self.total_image_bytes.saturating_add(image.data.len());
        self.images.insert(image.id, image);
        true
    }

    fn remove_image_data(&mut self, image_id: u32) {
        if let Some(removed) = self.images.remove(&image_id) {
            self.total_image_bytes = self.total_image_bytes.saturating_sub(removed.data.len());
        }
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

    fn respond_ok_part(&self, control: &KittyControl, control_part: &str, sink: &mut ResponseSink) {
        // q=0/default: OK and errors; q=1: errors only; q=2: no responses.
        // Responses without an image id are not emitted (the protocol only
        // requires replies when the client supplied an id).
        if matches!(control.quiet, Some(1) | Some(2)) || control_part.is_empty() {
            return;
        }
        sink.push(kitty_response(control_part, "OK"));
    }

    fn respond_error(&self, control: &KittyControl, message: &str, sink: &mut ResponseSink) {
        if control.quiet == Some(2) {
            return;
        }
        let part = image_id_control_part(control.image_id);
        if part.is_empty() {
            return;
        }
        sink.push(kitty_response(&part, message));
    }
}

fn image_id_control_part(image_id: Option<u32>) -> String {
    match image_id {
        Some(id) if id != 0 => format!("i={id}"),
        _ => String::new(),
    }
}

fn placement_control_part(control: &KittyControl, image_id: u32) -> String {
    let mut part = format!("i={image_id}");
    if let Some(placement_id) = control.placement_id.filter(|id| *id != 0) {
        part.push_str(&format!(",p={placement_id}"));
    }
    part
}

fn delete_control_part(control: &KittyControl) -> String {
    let mut part = image_id_control_part(control.image_id);
    if let Some(placement_id) = control.placement_id.filter(|id| *id != 0) {
        if !part.is_empty() {
            part.push_str(&format!(",p={placement_id}"));
        }
    }
    part
}

fn kitty_response(control_part: &str, message: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + control_part.len() + message.len());
    out.extend_from_slice(b"\x1b_G");
    out.extend_from_slice(control_part.as_bytes());
    out.push(b';');
    out.extend_from_slice(message.as_bytes());
    out.extend_from_slice(b"\x1b\\");
    out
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
            'w' => control.source_width = value_str.parse::<u32>().ok(),
            'h' => control.source_height = value_str.parse::<u32>().ok(),
            'c' => control.cols = value_str.parse::<u32>().ok(),
            'r' => control.rows = value_str.parse::<u32>().ok(),
            'x' => control.source_x = value_str.parse::<i32>().ok(),
            'y' => control.source_y = value_str.parse::<i32>().ok(),
            'X' => control.x_offset_cells = value_str.parse::<i32>().ok(),
            'Y' => control.y_offset_cells = value_str.parse::<i32>().ok(),
            'z' => control.z_index = value_str.parse::<i32>().ok(),
            'o' => control.compression = value_str.chars().next(),
            'd' => control.delete = value_str.chars().next(),
            'U' => {
                control.unicode_placeholder = value_str
                    .trim()
                    .parse::<u32>()
                    .map(|v| v != 0)
                    .unwrap_or(false)
            }
            'e' => control.requested_encoding = Some(value_str.to_string()),
            'C' => {
                control.requested_chunked = value_str
                    .trim()
                    .parse::<u32>()
                    .map(|v| v != 0)
                    .unwrap_or(false)
            }
            _ => {}
        }
    }
    control
}

fn decode_kitty_payload(control: &KittyControl, payload: &[u8]) -> Option<Vec<u8>> {
    match control.medium.unwrap_or('d') {
        'd' => {
            if payload.len() > MAX_ENCODED_KITTY_BYTES {
                return None;
            }
            let data = decode_base64(payload)?;
            if data.len() > MAX_IMAGE_BYTES {
                return None;
            }
            Some(data)
        }
        // t=f (file) and t=t (temporary file) are both read as bounded regular
        // files. Symlinks and non-regular files are rejected.
        'f' | 't' => read_payload_file(payload),
        // Shared-memory transmissions are not supported.
        _ => None,
    }
}

fn read_payload_file(payload: &[u8]) -> Option<Vec<u8>> {
    let raw = std::str::from_utf8(payload).ok()?.trim();
    if raw.is_empty() || raw.len() > MAX_FILE_PATH_BYTES {
        return None;
    }
    let mut path = PathBuf::from(raw);
    if std::fs::symlink_metadata(&path).is_err() {
        if let Some(decoded) = decode_base64(raw.as_bytes()) {
            if decoded.len() <= MAX_FILE_PATH_BYTES {
                if let Ok(name) = String::from_utf8(decoded) {
                    if !name.is_empty() {
                        let candidate = PathBuf::from(name);
                        if std::fs::symlink_metadata(&candidate).is_ok() {
                            path = candidate;
                        }
                    }
                }
            }
        }
    }
    let metadata = std::fs::symlink_metadata(&path).ok()?;
    if !metadata.file_type().is_file() || metadata.len() > MAX_IMAGE_BYTES as u64 {
        return None;
    }
    let file = std::fs::File::open(&path).ok()?;
    let mut data = Vec::with_capacity(metadata.len() as usize);
    file.take((MAX_IMAGE_BYTES as u64).saturating_add(1))
        .read_to_end(&mut data)
        .ok()?;
    if data.len() > MAX_IMAGE_BYTES {
        return None;
    }
    Some(data)
}

fn decode_base64(input: &[u8]) -> Option<Vec<u8>> {
    if input.iter().any(|byte| byte.is_ascii_whitespace()) {
        let filtered: Vec<u8> = input
            .iter()
            .copied()
            .filter(|byte| !byte.is_ascii_whitespace())
            .collect();
        base64::engine::general_purpose::STANDARD
            .decode(&filtered)
            .ok()
    } else {
        base64::engine::general_purpose::STANDARD.decode(input).ok()
    }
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
