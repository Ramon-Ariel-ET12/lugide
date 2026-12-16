//! Integrated terminal subsystem: PTY sessions, VT emulation, scrollback, and child
//! graphics capture (Kitty Graphics Protocol / iTerm2 inline images).

mod graphics;
mod pty;
mod screen;

use lugide_input::KeyEvent;
use pty::Session;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use thiserror::Error;

pub type SessionId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TermColor {
    Default,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TermCell {
    pub contents: String,
    pub fg: TermColor,
    pub bg: TermColor,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
    pub wide: bool,
    pub wide_continuation: bool,
}

impl Default for TermCell {
    fn default() -> Self {
        Self {
            contents: " ".to_string(),
            fg: TermColor::Default,
            bg: TermColor::Default,
            bold: false,
            dim: false,
            italic: false,
            underline: false,
            inverse: false,
            wide: false,
            wide_continuation: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalGeometry {
    pub rows: u16,
    pub cols: u16,
    pub pixel_width: u16,
    pub pixel_height: u16,
    pub cell_pixel_width: u16,
    pub cell_pixel_height: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GraphicsCapabilities {
    pub kitty: bool,
    pub kitty_unicode_placeholders: bool,
    pub kitty_cursor_policy: bool,
    pub iterm2: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphicsPlacement {
    pub image_id: u32,
    pub placement_id: u32,
    /// 0-based anchor row/column in the terminal screen when the placement was created.
    pub row: u16,
    pub col: u16,
    /// Cell extent (0 means natural/unspecified).
    pub cols: u32,
    pub rows: u32,
    /// Kitty source rectangle x/y in pixels.
    pub x_pixel: i32,
    pub y_pixel: i32,
    /// Kitty X/Y pixel offsets within the anchor cell (legacy field names).
    pub x_offset_cells: i32,
    pub y_offset_cells: i32,
    pub z_index: i32,
    pub serial: u64,
    pub unicode_placeholder: bool,
    pub source_width: u32,
    pub source_height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphicsImage {
    pub id: u32,
    /// Kitty format code (`24`, `32`, `100` for PNG).
    pub format: u32,
    pub width_px: u32,
    pub height_px: u32,
    /// Decoded image data (PNG bytes for format 100, raw pixel data for 24/32).
    pub data: Vec<u8>,
    /// Whether raw data is zlib-compressed (`o=z`).
    pub compressed: bool,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalSnapshot {
    pub id: SessionId,
    pub rows: u16,
    pub cols: u16,
    /// Visible screen cells, row-major, `rows * cols` entries per row.
    pub cells: Vec<Vec<TermCell>>,
    /// Cursor position (row, col) when viewing the live screen; None while scrolled or hidden.
    pub cursor: Option<(u16, u16)>,
    pub title: Option<String>,
    pub alternate_screen: bool,
    pub scrollback_len: usize,
    pub scrollback_offset: usize,
    pub bracketed_paste: bool,
    pub application_cursor: bool,
    pub graphics: Vec<GraphicsPlacement>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalSpawnOptions {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub geometry: TerminalGeometry,
    pub env: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalEvent {
    Output(SessionId),
    Exited(SessionId, Option<i32>),
    Title(SessionId, String),
}

#[derive(Debug, Error)]
pub enum TerminalError {
    #[error("terminal session {0} not found")]
    NotFound(SessionId),
    #[error("failed to spawn terminal: {0}")]
    Spawn(String),
    #[error("terminal I/O error: {0}")]
    Io(String),
    #[error("terminal input backpressure: {0}")]
    Backpressure(String),
    #[error("terminal limit: {0}")]
    Limit(String),
}

pub const DEFAULT_SCROLLBACK: usize = 10000;
pub const MAX_TERMINAL_SESSIONS: usize = 16;

pub(crate) const MAX_PENDING_OUTPUT_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_PENDING_INPUT_BYTES: usize = 256 * 1024;

const MAX_MESSAGES_PER_POLL: usize = 256;
const MAX_BYTES_PER_POLL: usize = 256 * 1024;
const PER_SESSION_MESSAGES_PER_POLL: usize = 64;
const PER_SESSION_BYTES_PER_POLL: usize = 64 * 1024;

#[derive(Default)]
pub struct TerminalManager {
    sessions: BTreeMap<SessionId, Session>,
    graphics_capabilities: GraphicsCapabilities,
    round_robin_last: Option<SessionId>,
}

impl std::fmt::Debug for TerminalManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ids: Vec<SessionId> = self.sessions.keys().copied().collect();
        f.debug_struct("TerminalManager")
            .field("sessions", &ids)
            .finish()
    }
}

impl TerminalManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn spawn(
        &mut self,
        id: SessionId,
        opts: TerminalSpawnOptions,
    ) -> Result<(), TerminalError> {
        if self.sessions.contains_key(&id) {
            return Err(TerminalError::Spawn(format!(
                "terminal session {id} already exists"
            )));
        }
        if self.sessions.len() >= MAX_TERMINAL_SESSIONS {
            return Err(TerminalError::Limit(format!(
                "maximum number of terminal sessions reached ({MAX_TERMINAL_SESSIONS})"
            )));
        }
        let mut session = Session::spawn(id, opts)?;
        session
            .screen_mut()
            .set_capabilities(self.graphics_capabilities);
        self.sessions.insert(id, session);
        Ok(())
    }

    pub fn set_graphics_capabilities(&mut self, caps: GraphicsCapabilities) {
        self.graphics_capabilities = caps;
        for session in self.sessions.values_mut() {
            session.screen_mut().set_capabilities(caps);
        }
    }

    /// Terminate the session's process and release resources. Idempotent.
    pub fn close(&mut self, id: SessionId) {
        if let Some(mut session) = self.sessions.remove(&id) {
            session.kill();
        }
        if self.round_robin_last == Some(id) {
            self.round_robin_last = None;
        }
    }

    pub fn close_all(&mut self) {
        if self.sessions.is_empty() {
            return;
        }
        let mut removed: Vec<Session> = std::mem::take(&mut self.sessions).into_values().collect();
        for session in &mut removed {
            session.begin_shutdown();
        }
        for mut session in removed {
            session.finish_shutdown();
        }
        self.round_robin_last = None;
    }

    pub fn exists(&self, id: SessionId) -> bool {
        self.sessions.contains_key(&id)
    }

    pub fn session_ids(&self) -> Vec<SessionId> {
        self.sessions.keys().copied().collect()
    }

    pub fn write_key(&mut self, id: SessionId, key: &KeyEvent) -> Result<(), TerminalError> {
        let session = self.sessions.get(&id).ok_or(TerminalError::NotFound(id))?;
        let application_cursor = session.screen().application_cursor();
        let bytes = encode_key_bytes(key, application_cursor);
        session.write_bytes(&bytes)
    }

    pub fn write_keys(&mut self, id: SessionId, keys: &[KeyEvent]) -> Result<(), TerminalError> {
        for key in keys {
            self.write_key(id, key)?;
        }
        Ok(())
    }

    /// Send raw bytes to the child PTY without any key translation (for example pasted text).
    pub fn write_bytes(&mut self, id: SessionId, bytes: &[u8]) -> Result<(), TerminalError> {
        let session = self.sessions.get(&id).ok_or(TerminalError::NotFound(id))?;
        session.write_bytes(bytes)
    }

    pub fn resize(
        &mut self,
        id: SessionId,
        geometry: TerminalGeometry,
    ) -> Result<(), TerminalError> {
        let session = self
            .sessions
            .get_mut(&id)
            .ok_or(TerminalError::NotFound(id))?;
        session.resize(geometry)
    }

    /// Non-blocking poll for process output/exit events. Must be cheap to call every frame.
    pub fn poll(&mut self) -> Vec<TerminalEvent> {
        let mut events = Vec::new();
        let mut output_reported: BTreeSet<SessionId> = BTreeSet::new();
        let mut total_messages = 0usize;
        let mut total_bytes = 0usize;

        for id in self.poll_order() {
            if total_messages >= MAX_MESSAGES_PER_POLL || total_bytes >= MAX_BYTES_PER_POLL {
                break;
            }
            let remaining_messages = MAX_MESSAGES_PER_POLL - total_messages;
            let remaining_bytes = MAX_BYTES_PER_POLL - total_bytes;
            let max_messages = PER_SESSION_MESSAGES_PER_POLL.min(remaining_messages);
            let max_bytes = PER_SESSION_BYTES_PER_POLL.min(remaining_bytes);
            if max_messages == 0 || max_bytes == 0 {
                break;
            }

            self.round_robin_last = Some(id);
            let Some(session) = self.sessions.get_mut(&id) else {
                continue;
            };

            let mut chunks = Vec::new();
            let (bytes, count) = session.drain_output(max_bytes, max_messages, &mut chunks);
            total_bytes += bytes;
            total_messages += count;

            if !chunks.is_empty() {
                let mut responses = Vec::new();
                for chunk in chunks {
                    session.screen_mut().process_output(&chunk, &mut responses);
                }
                for response in responses {
                    session.write_response(&response);
                }
                if output_reported.insert(id) {
                    events.push(TerminalEvent::Output(id));
                }
                if let Some(title) = session.screen_mut().take_title_event() {
                    events.push(TerminalEvent::Title(id, title));
                }
            }

            if let Some(status) = session.take_ready_exit() {
                events.push(TerminalEvent::Exited(id, status));
            }
        }

        events
    }

    pub fn has_pending(&self) -> bool {
        self.sessions.values().any(|session| session.has_pending())
    }

    pub fn snapshot(&self, id: SessionId) -> Option<TerminalSnapshot> {
        self.sessions
            .get(&id)
            .map(|session| session.screen().snapshot(id))
    }

    /// Scroll the viewport: positive `delta` scrolls up into scrollback.
    pub fn scroll(&mut self, id: SessionId, delta: isize) {
        if let Some(session) = self.sessions.get_mut(&id) {
            session.screen_mut().scroll(delta);
        }
    }

    pub fn scroll_to_bottom(&mut self, id: SessionId) {
        if let Some(session) = self.sessions.get_mut(&id) {
            session.screen_mut().scroll_to_bottom();
        }
    }

    pub fn image(&self, id: SessionId, image_id: u32) -> Option<&GraphicsImage> {
        self.sessions
            .get(&id)
            .and_then(|session| session.screen().image(image_id))
    }

    fn poll_order(&self) -> Vec<SessionId> {
        let mut ids: Vec<SessionId> = self.sessions.keys().copied().collect();
        if let Some(last) = self.round_robin_last {
            if let Some(position) = ids.iter().position(|&id| id > last) {
                ids.rotate_left(position);
            }
        }
        ids
    }
}

impl Drop for TerminalManager {
    fn drop(&mut self) {
        self.close_all();
    }
}

fn encode_key_bytes(key: &KeyEvent, application_cursor: bool) -> Vec<u8> {
    let bytes = key.to_terminal_bytes();
    if !application_cursor {
        return bytes;
    }
    let translated: Option<&[u8]> = match bytes.as_slice() {
        b"\x1b[A" => Some(b"\x1bOA".as_slice()),
        b"\x1b[B" => Some(b"\x1bOB".as_slice()),
        b"\x1b[C" => Some(b"\x1bOC".as_slice()),
        b"\x1b[D" => Some(b"\x1bOD".as_slice()),
        b"\x1b[H" | b"\x1b[1~" => Some(b"\x1bOH".as_slice()),
        b"\x1b[F" | b"\x1b[4~" => Some(b"\x1bOF".as_slice()),
        _ => None,
    };
    match translated {
        Some(sequence) => sequence.to_vec(),
        None => bytes,
    }
}
