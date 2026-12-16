//! Host-terminal capability detection and reply filtering.
//!
//! Lugide never guesses graphics support from terminal brand names. It sends the
//! documented Kitty query actions together with a primary device attributes
//! request, parses the replies with a bounded deadline, and caches the result for
//! the lifetime of the host-terminal session. Any bytes read while waiting that
//! are not terminal replies are preserved for the editor's input pipeline.

use std::time::Duration;

/// Metadata parsed from a host-terminal capability exchange.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReplyInfo {
    pub kitty_query_ok: bool,
    pub kitty_feature_ok: bool,
    pub unicode_placeholders: bool,
    pub cursor_policy: bool,
    pub da1: bool,
    /// Outer terminal window size in pixels: `(width, height)`.
    pub window_pixels: Option<(u32, u32)>,
    /// Cell size in pixels: `(cell_width, cell_height)`.
    pub cell_pixels: Option<(u32, u32)>,
}

#[derive(Debug, Default)]
pub(crate) struct ReplyParser {
    buffer: Vec<u8>,
    pub info: ReplyInfo,
    pub leftovers: Vec<u8>,
}

const MAX_PENDING_REPLY_BYTES: usize = 16 * 1024;

impl ReplyParser {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn push(&mut self, chunk: &[u8]) {
        self.buffer.extend_from_slice(chunk);
        self.parse(false);
        if self.buffer.len() > MAX_PENDING_REPLY_BYTES {
            let overflow = self.buffer.len() - MAX_PENDING_REPLY_BYTES;
            self.leftovers.extend(self.buffer.drain(..overflow));
        }
    }

    /// Finish parsing once the deadline has elapsed. Incomplete reply prefixes
    /// are discarded instead of being replayed as keyboard input; other bytes
    /// are preserved for the editor.
    pub(crate) fn finish(&mut self) {
        self.parse(true);
        if !self.buffer.is_empty() {
            let pending = std::mem::take(&mut self.buffer);
            if !looks_like_reply_prefix(&pending) {
                self.leftovers.extend(pending);
            }
        }
    }

    fn parse(&mut self, final_flush: bool) {
        loop {
            if self.buffer.is_empty() {
                return;
            }
            let esc = match self.buffer.iter().position(|b| *b == 0x1b) {
                Some(pos) => pos,
                None => {
                    self.leftovers.append(&mut self.buffer);
                    return;
                }
            };
            if esc > 0 {
                self.leftovers.extend(self.buffer.drain(..esc));
                continue;
            }
            if self.buffer.len() < 2 {
                if final_flush {
                    // A lone ESC may be a real key press.
                    let pending = std::mem::take(&mut self.buffer);
                    if !looks_like_reply_prefix(&pending) {
                        self.leftovers.extend(pending);
                    }
                }
                return;
            }
            match self.buffer[1] {
                b'_' => {
                    // APC: ESC _ G <control>;<payload> (ST or BEL terminated).
                    let mut end = None;
                    let mut i = 2usize;
                    while i < self.buffer.len() {
                        if self.buffer[i] == 0x07 || self.buffer[i] == 0x9c {
                            end = Some((i, i + 1));
                            break;
                        }
                        if self.buffer[i] == 0x1b {
                            if i + 1 >= self.buffer.len() {
                                break;
                            }
                            if self.buffer[i + 1] == b'\\' {
                                end = Some((i, i + 2));
                                break;
                            }
                        }
                        i += 1;
                    }
                    let Some((content_end, consume_end)) = end else {
                        if final_flush {
                            let pending = std::mem::take(&mut self.buffer);
                            if !looks_like_reply_prefix(&pending) {
                                self.leftovers.extend(pending);
                            }
                        }
                        return;
                    };
                    let content = self.buffer[2..content_end].to_vec();
                    let full = self.buffer[..consume_end].to_vec();
                    self.buffer.drain(..consume_end);
                    if content.first() == Some(&b'G') {
                        if self.parse_kitty_reply(&content[1..]) {
                            continue;
                        }
                        // Unknown Kitty APC replies still look like protocol
                        // replies (control;result), not user input.
                        if content[1..].contains(&b';') {
                            continue;
                        }
                    }
                    self.leftovers.extend(full);
                }
                b'[' => {
                    // CSI: find the final byte.
                    let mut j = 2usize;
                    let mut final_pos = None;
                    while j < self.buffer.len() {
                        let b = self.buffer[j];
                        if (0x40..=0x7e).contains(&b) {
                            final_pos = Some((j, b));
                            break;
                        }
                        if b == 0x1b {
                            break;
                        }
                        j += 1;
                    }
                    let Some((end_pos, final_byte)) = final_pos else {
                        if j >= self.buffer.len() {
                            if final_flush {
                                let pending = std::mem::take(&mut self.buffer);
                                if !looks_like_reply_prefix(&pending) {
                                    self.leftovers.extend(pending);
                                }
                            }
                            return;
                        }
                        // Malformed CSI without terminator before a new ESC:
                        // preserve it for the input layer.
                        let chunk: Vec<u8> = self.buffer.drain(..j).collect();
                        self.leftovers.extend(chunk);
                        continue;
                    };
                    let seq = self.buffer[..=end_pos].to_vec();
                    let params = self.buffer[2..end_pos].to_vec();
                    self.buffer.drain(..=end_pos);
                    if self.parse_csi_reply(final_byte, &params) {
                        continue;
                    }
                    self.leftovers.extend(seq);
                }
                b']' => {
                    // OSC: preserve non-reply sequences. (Lugide queries no OSC
                    // capabilities at startup.)
                    let mut i = 2usize;
                    let mut end = None;
                    while i < self.buffer.len() {
                        if self.buffer[i] == 0x07 || self.buffer[i] == 0x9c {
                            end = Some(i + 1);
                            break;
                        }
                        if self.buffer[i] == 0x1b {
                            if i + 1 >= self.buffer.len() {
                                break;
                            }
                            if self.buffer[i + 1] == b'\\' {
                                end = Some(i + 2);
                                break;
                            }
                        }
                        i += 1;
                    }
                    let Some(consume_end) = end else {
                        if final_flush {
                            let pending = std::mem::take(&mut self.buffer);
                            self.leftovers.extend(pending);
                        }
                        return;
                    };
                    let full: Vec<u8> = self.buffer.drain(..consume_end).collect();
                    self.leftovers.extend(full);
                }
                _ => {
                    // Unknown escape sequence: keep ESC and continue scanning.
                    let esc = self.buffer.remove(0);
                    self.leftovers.push(esc);
                }
            }
        }
    }

    fn parse_kitty_reply(&mut self, content: &[u8]) -> bool {
        let (control, result) = match content.iter().position(|b| *b == b';') {
            Some(pos) => (&content[..pos], &content[pos + 1..]),
            None => (content, &[][..]),
        };
        let mut id: Option<u32> = None;
        let mut feature: Option<char> = None;
        let mut unicode_placeholders = false;
        let mut cursor_policy = false;
        for part in control.split(|b| *b == b',') {
            let Some(eq) = part.iter().position(|b| *b == b'=') else {
                continue;
            };
            let key = &part[..eq];
            let value = &part[eq + 1..];
            let Ok(value_str) = std::str::from_utf8(value) else {
                continue;
            };
            match key {
                b"i" => id = value_str.parse::<u32>().ok(),
                b"e" => feature = value_str.chars().next(),
                b"U" => unicode_placeholders = value_str.trim() == "1",
                b"C" => cursor_policy = value_str.trim() == "1",
                _ => {}
            }
        }
        let ok = std::str::from_utf8(result)
            .map(|text| text.trim() == "OK")
            .unwrap_or(false);
        match id {
            Some(31) => {
                self.info.kitty_query_ok = ok;
                true
            }
            Some(32) => {
                if ok && feature == Some('T') {
                    // Presence of e=T means the feature query action is understood.
                    self.info.kitty_feature_ok = true;
                    if unicode_placeholders {
                        self.info.unicode_placeholders = true;
                    }
                    if cursor_policy {
                        self.info.cursor_policy = true;
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn parse_csi_reply(&mut self, final_byte: u8, params: &[u8]) -> bool {
        match final_byte {
            b'c' => {
                if let Some(rest) = params.strip_prefix(b"?") {
                    if rest.iter().all(|b| b.is_ascii_digit() || *b == b';') {
                        self.info.da1 = true;
                        return true;
                    }
                }
                // Consume other DA replies (for example DA2) without letting
                // them arm the DA1 grace timer or leak into keyboard input.
                params.starts_with(b"?") || params.starts_with(b">")
            }
            b't' => {
                // Window manipulation replies: 4;h;w (window pixels) and
                // 6;h;w (cell pixels).
                let Ok(text) = std::str::from_utf8(params) else {
                    return false;
                };
                let mut parts = text.split(';');
                let kind = parts.next().unwrap_or("");
                let h = parts.next().and_then(|v| v.trim().parse::<u32>().ok());
                let w = parts.next().and_then(|v| v.trim().parse::<u32>().ok());
                let (Some(h), Some(w)) = (h, w) else {
                    return false;
                };
                match kind.trim() {
                    "4" => {
                        if w > 0 && h > 0 {
                            self.info.window_pixels = Some((w, h));
                        }
                        true
                    }
                    "6" => {
                        if w > 0 && h > 0 {
                            self.info.cell_pixels = Some((w, h));
                        }
                        true
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }
}

fn looks_like_reply_prefix(bytes: &[u8]) -> bool {
    if bytes.len() < 2 || bytes[0] != 0x1b {
        return false;
    }
    match bytes[1] {
        b'_' => bytes.get(2) == Some(&b'G') || bytes.len() == 2,
        b'[' => {
            if bytes.len() == 2 {
                return true;
            }
            let rest = &bytes[2..];
            rest.starts_with(b"4;")
                || rest.starts_with(b"6;")
                || rest.starts_with(b"?")
                || rest.starts_with(b">")
                || rest.starts_with(b"c")
        }
        _ => false,
    }
}

/// Build the startup capability query payload. The DA1 request is sent last:
/// per the graphics protocol, receiving DA1 without an earlier graphics reply
/// proves the terminal does not support graphics.
pub(crate) fn capability_query() -> Vec<u8> {
    let mut query = Vec::new();
    query.extend_from_slice(
        b"\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\\x1b_Ga=q,i=32,e=T,U=1,C=1\x1b\\",
    );
    // The size queries are optional and harmless for terminals that ignore them.
    // DA1 is sent last so receiving it bounds all preceding replies.
    query.extend_from_slice(b"\x1b[16t\x1b[14t\x1b[c");
    query
}

/// Wrap a payload for tmux passthrough (`allow-passthrough on|all`). Every ESC
/// in the payload is doubled and the whole payload is carried in DCS tmux; ... ST.
pub(crate) fn wrap_tmux(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 32);
    out.extend_from_slice(b"\x1bPtmux;");
    for byte in payload {
        if *byte == 0x1b {
            out.extend_from_slice(b"\x1b\x1b");
        } else {
            out.push(*byte);
        }
    }
    out.extend_from_slice(b"\x1b\\");
    out
}

pub(crate) fn wrap_tmux_str(payload: &str) -> String {
    let wrapped = wrap_tmux(payload.as_bytes());
    // Payload fragments are ASCII/UTF-8 escape sequences plus base64; safe to
    // convert back losslessly here.
    String::from_utf8_lossy(&wrapped).into_owned()
}

/// Read host window geometry through the OS terminal interface. Returns
/// `(columns, rows, pixel_width, pixel_height)`; pixel values may be zero.
pub(crate) fn host_window_size() -> Option<(u16, u16, u32, u32)> {
    let size = crossterm::terminal::window_size().ok()?;
    Some((
        size.columns,
        size.rows,
        u32::from(size.width),
        u32::from(size.height),
    ))
}

/// Bounded capability-detection deadline.
pub(crate) const DETECTION_DEADLINE: Duration = Duration::from_millis(350);
/// Small extra window after DA1 is observed to drain any preceding replies.
pub(crate) const DA1_GRACE: Duration = Duration::from_millis(25);
