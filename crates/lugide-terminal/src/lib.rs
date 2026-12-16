//! Integrated terminal subsystem: PTY sessions, VT emulation, scrollback, and child
//! graphics capture (Kitty Graphics Protocol / iTerm2 inline images).

mod graphics;
mod pty;
mod screen;

use lugide_input::KeyEvent;
use pty::{Session, ThreadMessage};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::mpsc;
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
    pub x_pixel: i32,
    pub y_pixel: i32,
    pub x_offset_cells: i32,
    pub y_offset_cells: i32,
    pub z_index: i32,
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
    pub cols: u16,
    pub rows: u16,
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
}

pub const DEFAULT_SCROLLBACK: usize = 10000;

const MAX_MESSAGES_PER_POLL: usize = 256;

pub struct TerminalManager {
    sessions: BTreeMap<SessionId, Session>,
    tx: mpsc::Sender<ThreadMessage>,
    rx: mpsc::Receiver<ThreadMessage>,
}

impl std::fmt::Debug for TerminalManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ids: Vec<SessionId> = self.sessions.keys().copied().collect();
        f.debug_struct("TerminalManager")
            .field("sessions", &ids)
            .finish()
    }
}

impl Default for TerminalManager {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            sessions: BTreeMap::new(),
            tx,
            rx,
        }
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
        let session = Session::spawn(id, opts, self.tx.clone())?;
        self.sessions.insert(id, session);
        Ok(())
    }

    /// Terminate the session's process and release resources. Idempotent.
    pub fn close(&mut self, id: SessionId) {
        if let Some(mut session) = self.sessions.remove(&id) {
            session.kill();
        }
    }

    pub fn close_all(&mut self) {
        let ids: Vec<SessionId> = self.sessions.keys().copied().collect();
        for id in ids {
            self.close(id);
        }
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

    pub fn resize(&mut self, id: SessionId, cols: u16, rows: u16) -> Result<(), TerminalError> {
        let session = self
            .sessions
            .get_mut(&id)
            .ok_or(TerminalError::NotFound(id))?;
        session.resize(cols, rows)
    }

    /// Non-blocking poll for process output/exit events. Must be cheap to call every frame.
    pub fn poll(&mut self) -> Vec<TerminalEvent> {
        let mut events = Vec::new();
        let mut output_reported: BTreeSet<SessionId> = BTreeSet::new();

        for _ in 0..MAX_MESSAGES_PER_POLL {
            let Ok(message) = self.rx.try_recv() else {
                break;
            };
            match message {
                ThreadMessage::Output(id, bytes) => {
                    let Some(session) = self.sessions.get_mut(&id) else {
                        continue;
                    };
                    let mut responses = Vec::new();
                    session.screen_mut().process_output(&bytes, &mut responses);
                    for response in responses {
                        session.write_raw(&response);
                    }
                    if output_reported.insert(id) {
                        events.push(TerminalEvent::Output(id));
                    }
                    if let Some(title) = session.screen_mut().take_title_event() {
                        events.push(TerminalEvent::Title(id, title));
                    }
                }
                ThreadMessage::Exit(id, status) => {
                    let Some(session) = self.sessions.get_mut(&id) else {
                        continue;
                    };
                    if !session.is_exited() {
                        session.mark_exited();
                        events.push(TerminalEvent::Exited(id, status));
                    }
                }
            }
        }

        events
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
