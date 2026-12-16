//! Terminal user interface: rendering, input events, overlays, and outer-terminal
//! graphics (Kitty Graphics Protocol / iTerm2) forwarding.

mod render;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use crossterm::cursor::{Hide, Show};
use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, Event,
    KeyCode as CKeyCode, KeyEvent as CKeyEvent, KeyEventKind as CKeyEventKind,
    KeyModifiers as CKeyModifiers,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use lugide_core::{Editor, WindowId, WindowRect};
use lugide_input::{KeyCode, KeyEvent, Modifiers};
use lugide_terminal::{GraphicsImage, TerminalManager};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use ratatui::Terminal;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{self, Write};
use std::time::{Duration, Instant};
use thiserror::Error;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GraphicsSupport {
    pub kitty: bool,
    pub iterm2: bool,
}

impl GraphicsSupport {
    pub fn any(&self) -> bool {
        self.kitty || self.iterm2
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Overlay {
    pub title: String,
    pub content: String,
    pub scroll: usize,
}

impl Overlay {
    pub fn new(title: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            content: content.into(),
            scroll: 0,
        }
    }

    pub fn lines(&self) -> Vec<&str> {
        self.content.lines().collect()
    }
}

pub struct RenderState<'a> {
    pub editor: &'a mut Editor,
    pub terminals: &'a TerminalManager,
    pub overlay: Option<&'a Overlay>,
    pub graphics: GraphicsSupport,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TuiEvent {
    Key(KeyEvent),
    Paste(String),
    Resize(u16, u16),
}

#[derive(Debug, Error)]
pub enum TuiError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("terminal error: {0}")]
    Terminal(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlacementSpec {
    pub session: u64,
    pub image_id: u32,
    pub placement_id: u32,
    pub x: u16,
    pub y: u16,
    pub cols: u32,
    pub rows: u32,
    pub x_pixel: i32,
    pub y_pixel: i32,
    pub z_index: i32,
}

pub struct Renderer {
    terminal: Terminal<CrosstermBackend<io::Stdout>>,
    active: bool,
    restored: bool,
    redraw_graphics: bool,
    cell_px: (u32, u32),
    images: HashMap<(u64, u32), u32>,
    emitted: HashMap<u64, Vec<PlacementSpec>>,
    next_image_id: u32,
    graphics_mode: u8,
    pending_raw: Vec<u8>,
}

impl Renderer {
    /// Enter raw mode, alternate screen, and bracketed paste.
    pub fn new() -> Result<Self, TuiError> {
        let mut terminal = init_terminal()?;
        let _ = terminal.clear();
        Ok(Self {
            terminal,
            active: true,
            restored: false,
            redraw_graphics: false,
            cell_px: (8, 16),
            images: HashMap::new(),
            emitted: HashMap::new(),
            next_image_id: 10000,
            graphics_mode: 0,
            pending_raw: Vec::new(),
        })
    }

    /// Detect outer terminal graphics support (active Kitty query + safe env fallbacks).
    /// Call once after `new()` before the first draw; consumes graphics query replies.
    pub fn detect_graphics(&mut self) -> GraphicsSupport {
        const QUERY: &[u8] = b"\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\\x1b[14t";
        let mut stdout = io::stdout();
        if stdout.write_all(QUERY).is_err() || stdout.flush().is_err() {
            return GraphicsSupport::default();
        }
        let mut buf: Vec<u8> = Vec::with_capacity(1024);
        let start = Instant::now();
        let hard_deadline = start + Duration::from_millis(300);
        let mut deadline = start + Duration::from_millis(250);
        let mut got_kitty = false;
        let mut got_cell = false;
        let mut shortened = false;
        loop {
            let now = Instant::now();
            if now >= deadline || now >= hard_deadline {
                break;
            }
            let remaining = deadline.saturating_duration_since(now);
            let timeout_ms = remaining.as_millis().min(i32::MAX as u128) as i32;
            let mut pfd = libc::pollfd {
                fd: 0,
                events: libc::POLLIN,
                revents: 0,
            };
            let rc = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
            if rc < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
            if rc == 0 {
                break;
            }
            if pfd.revents & (libc::POLLNVAL | libc::POLLERR) != 0 {
                break;
            }
            if pfd.revents & (libc::POLLIN | libc::POLLHUP) == 0 {
                continue;
            }
            let mut chunk = [0u8; 1024];
            let n = unsafe { libc::read(0, chunk.as_mut_ptr() as *mut libc::c_void, chunk.len()) };
            if n < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n as usize]);
            if buf.len() > 16384 {
                break;
            }
            if !got_kitty && response_has_kitty_ok(&buf) {
                got_kitty = true;
                if !shortened {
                    shortened = true;
                    let grace = Instant::now() + Duration::from_millis(20);
                    if grace < deadline {
                        deadline = grace;
                    }
                }
            }
            if !got_cell && parse_cell_px(&buf).is_some() {
                got_cell = true;
            }
            if got_kitty && got_cell {
                break;
            }
        }
        if let Some(cell) = parse_cell_px(&buf) {
            self.cell_px = cell;
        }
        // Preserve any non-reply bytes read during detection (for example
        // fast startup typing) so they are replayed as input events.
        let leftovers = split_query_replies(&buf);
        if !leftovers.is_empty() {
            self.pending_raw.extend_from_slice(&leftovers);
        }
        let tmux = std::env::var_os("TMUX")
            .map(|v| !v.is_empty())
            .unwrap_or(false);
        let term_program = std::env::var("TERM_PROGRAM").unwrap_or_default();
        let lc_terminal = std::env::var("LC_TERMINAL").unwrap_or_default();
        // Kitty support is advertised only when the active query is answered.
        let kitty = got_kitty;
        let iterm2 = !tmux && (term_program == "iTerm.app" || lc_terminal.contains("iTerm"));
        GraphicsSupport { kitty, iterm2 }
    }

    pub fn draw(&mut self, state: RenderState<'_>) -> Result<(), TuiError> {
        let RenderState {
            editor,
            terminals,
            overlay,
            graphics,
        } = state;
        if !self.active || self.restored {
            return Ok(());
        }
        let (term_w, term_h) = self.size()?;
        if term_w == 0 || term_h == 0 {
            return Ok(());
        }

        let mut rects: Vec<WindowRect> = Vec::new();
        if overlay.is_none() {
            let area_h = term_h.saturating_sub(1).max(1);
            let first = editor.layout(term_w, area_h);
            let sizes: Vec<(WindowId, u16, u16)> = first
                .iter()
                .map(|r| (r.window, r.width, render::content_height(r.height)))
                .collect();
            editor.set_view_sizes(&sizes);
            render::nudge_wrap_scroll(editor, &first);
            rects = editor.layout(term_w, area_h);
        }

        let cell_px = self.cell_px;
        let editor_ref: &Editor = &*editor;
        let mut cursor_out: Option<(u16, u16)> = None;
        let mut desired: Vec<PlacementSpec> = Vec::new();
        {
            let terminal = &mut self.terminal;
            terminal
                .draw(|frame| {
                    let output = render::render_frame(
                        frame,
                        editor_ref,
                        terminals,
                        overlay,
                        &rects,
                        cell_px,
                        graphics.any(),
                    );
                    cursor_out = output.cursor;
                    desired = output.placements;
                })
                .map_err(TuiError::Io)?;
        }

        let wrote = self.sync_graphics(terminals, &desired, graphics)?;
        if wrote {
            let seq = match cursor_out {
                Some((cx, cy)) => format!(
                    "\x1b[{};{}H\x1b[?25h",
                    u32::from(cy).saturating_add(1),
                    u32::from(cx).saturating_add(1)
                ),
                None => "\x1b[?25l".to_string(),
            };
            let mut stdout = io::stdout();
            stdout.write_all(seq.as_bytes())?;
            stdout.flush()?;
        }
        Ok(())
    }

    pub fn poll_event(&mut self, timeout: Duration) -> Result<Option<TuiEvent>, TuiError> {
        if !self.active {
            return Ok(None);
        }
        if !self.pending_raw.is_empty() {
            if let Some(event) = decode_raw_event(&mut self.pending_raw) {
                return Ok(Some(event));
            }
        }
        let deadline = Instant::now() + timeout;
        loop {
            let now = Instant::now();
            let remaining = deadline.saturating_duration_since(now);
            if remaining.is_zero() {
                if !event::poll(Duration::ZERO)? {
                    return Ok(None);
                }
            } else if !event::poll(remaining)? {
                return Ok(None);
            }
            let ev = event::read()?;
            match ev {
                Event::Key(key) => {
                    if let Some(k) = translate_key(key) {
                        return Ok(Some(TuiEvent::Key(k)));
                    }
                }
                Event::Paste(text) => return Ok(Some(TuiEvent::Paste(text))),
                Event::Resize(w, h) => return Ok(Some(TuiEvent::Resize(w, h))),
                _ => {}
            }
            if Instant::now() >= deadline && !event::poll(Duration::ZERO)? {
                return Ok(None);
            }
        }
    }

    pub fn size(&self) -> Result<(u16, u16), TuiError> {
        Ok(crossterm::terminal::size()?)
    }

    /// Leave raw mode/alternate screen so an interactive shell can use the terminal.
    pub fn suspend(&mut self) -> Result<(), TuiError> {
        if !self.active {
            return Ok(());
        }
        let mut err: Option<TuiError> = None;
        self.cleanup_graphics_best_effort();
        let mut out = io::stdout();
        if let Err(e) = execute!(
            out,
            DisableBracketedPaste,
            DisableMouseCapture,
            LeaveAlternateScreen,
            Show
        ) {
            err = Some(TuiError::Io(e));
        }
        if let Err(e) = disable_raw_mode() {
            if err.is_none() {
                err = Some(TuiError::Io(e));
            }
        }
        self.active = false;
        self.redraw_graphics = true;
        match err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// Re-enter raw mode/alternate screen after `suspend`, forcing a full redraw.
    pub fn resume(&mut self) -> Result<(), TuiError> {
        if self.active && !self.restored {
            self.force_redraw();
            return Ok(());
        }
        let terminal = init_terminal()?;
        self.terminal = terminal;
        self.active = true;
        self.restored = false;
        self.redraw_graphics = true;
        self.images.clear();
        self.emitted.clear();
        self.graphics_mode = 0;
        Ok(())
    }

    /// Delete all transmitted outer graphics images and restore the terminal.
    pub fn restore(&mut self) -> Result<(), TuiError> {
        if self.restored {
            return Ok(());
        }
        self.cleanup_graphics_best_effort();
        let mut err: Option<TuiError> = None;
        if self.active {
            let mut out = io::stdout();
            if let Err(e) = execute!(
                out,
                DisableBracketedPaste,
                DisableMouseCapture,
                LeaveAlternateScreen,
                Show
            ) {
                err = Some(TuiError::Io(e));
            }
            if let Err(e) = disable_raw_mode() {
                if err.is_none() {
                    err = Some(TuiError::Io(e));
                }
            }
            self.active = false;
        }
        self.restored = true;
        match err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// Cleanup outer graphics images belonging to a closed terminal session.
    /// Force a complete redraw on the next `draw`.
    pub fn force_redraw(&mut self) {
        if self.active && !self.restored {
            if let Ok((w, h)) = crossterm::terminal::size() {
                if w > 0 && h > 0 {
                    let _ = self.terminal.resize(Rect::new(0, 0, w, h));
                }
            }
            let _ = self.terminal.clear();
        }
        self.redraw_graphics = true;
    }

    fn cleanup_graphics_best_effort(&mut self) {
        let mut out = String::new();
        if !self.images.is_empty() {
            let hosts: Vec<u32> = self.images.values().copied().collect();
            for host in hosts {
                delete_image(&mut out, host);
            }
        }
        self.images.clear();
        self.emitted.clear();
        self.graphics_mode = 0;
        if !out.is_empty() {
            let mut stdout = io::stdout();
            let _ = stdout.write_all(out.as_bytes());
            let _ = stdout.flush();
        }
    }

    fn alloc_host_id(&mut self) -> u32 {
        loop {
            let mut id = self.next_image_id;
            if id == 0 || id == 31 {
                id = 10000;
            }
            self.next_image_id = if id >= u32::MAX - 1 { 10000 } else { id + 1 };
            if !self.images.values().any(|existing| *existing == id) {
                return id;
            }
        }
    }

    fn sync_graphics(
        &mut self,
        terminals: &TerminalManager,
        desired: &[PlacementSpec],
        graphics: GraphicsSupport,
    ) -> Result<bool, TuiError> {
        let mode: u8 = if graphics.kitty {
            1
        } else if graphics.iterm2 {
            2
        } else {
            0
        };
        let mut body = String::new();
        if self.redraw_graphics || mode != self.graphics_mode {
            if !self.images.is_empty() {
                let hosts: Vec<u32> = self.images.values().copied().collect();
                for host in hosts {
                    delete_image(&mut body, host);
                }
                self.images.clear();
            }
            self.emitted.clear();
            self.redraw_graphics = false;
            self.graphics_mode = mode;
        }
        match mode {
            1 => self.sync_kitty_body(&mut body, terminals, desired),
            2 => self.sync_iterm2_body(&mut body, terminals, desired),
            _ => {}
        }
        if body.is_empty() {
            return Ok(false);
        }
        let mut seq = String::with_capacity(body.len() + 8);
        seq.push_str("\x1b[?25l");
        seq.push_str(&body);
        let mut stdout = io::stdout();
        stdout.write_all(seq.as_bytes())?;
        stdout.flush()?;
        Ok(true)
    }

    fn sync_kitty_body(
        &mut self,
        body: &mut String,
        terminals: &TerminalManager,
        desired: &[PlacementSpec],
    ) {
        let mut grouped: BTreeMap<u64, Vec<PlacementSpec>> = BTreeMap::new();
        for spec in desired {
            if spec.cols == 0 || spec.rows == 0 {
                continue;
            }
            grouped.entry(spec.session).or_default().push(spec.clone());
        }
        let mut to_remove: Vec<u64> = Vec::new();
        for session in self.emitted.keys() {
            if !grouped.contains_key(session) {
                to_remove.push(*session);
            }
        }
        for (session, _) in self.images.keys() {
            if !grouped.contains_key(session) && !to_remove.contains(session) {
                to_remove.push(*session);
            }
        }
        for session in to_remove {
            let keys: Vec<(u64, u32)> = self
                .images
                .keys()
                .filter(|(s, _)| *s == session)
                .cloned()
                .collect();
            for key in keys {
                if let Some(host) = self.images.remove(&key) {
                    delete_image(body, host);
                }
            }
            self.emitted.remove(&session);
        }

        for (session, list) in grouped {
            let list_changed = match self.emitted.get(&session) {
                Some(previous) => previous != &list,
                None => true,
            };
            let images_ok = list
                .iter()
                .all(|spec| self.images.contains_key(&(session, spec.image_id)));
            let changed = list_changed || !images_ok;
            if changed {
                let old_keys: Vec<(u64, u32)> = self
                    .images
                    .keys()
                    .filter(|(s, _)| *s == session)
                    .cloned()
                    .collect();
                for key in old_keys {
                    if let Some(host) = self.images.remove(&key) {
                        delete_image(body, host);
                    }
                }
                let mut seen: HashSet<u32> = HashSet::new();
                for spec in &list {
                    if !seen.insert(spec.image_id) {
                        continue;
                    }
                    let Some(img) = terminals.image(session, spec.image_id) else {
                        continue;
                    };
                    let host = self.alloc_host_id();
                    transmit_kitty_image(body, host, img);
                    self.images.insert((session, spec.image_id), host);
                }
                let mut actual: Vec<PlacementSpec> = Vec::new();
                for spec in &list {
                    let Some(host) = self.images.get(&(session, spec.image_id)).copied() else {
                        continue;
                    };
                    emit_kitty_placement(body, host, spec);
                    actual.push(spec.clone());
                }
                self.emitted.insert(session, actual);
            } else {
                for spec in &list {
                    let Some(host) = self.images.get(&(session, spec.image_id)).copied() else {
                        continue;
                    };
                    emit_kitty_placement(body, host, spec);
                }
            }
        }
    }

    fn sync_iterm2_body(
        &mut self,
        body: &mut String,
        terminals: &TerminalManager,
        desired: &[PlacementSpec],
    ) {
        let mut grouped: BTreeMap<u64, Vec<PlacementSpec>> = BTreeMap::new();
        for spec in desired {
            if spec.cols == 0 || spec.rows == 0 {
                continue;
            }
            grouped.entry(spec.session).or_default().push(spec.clone());
        }
        let stale: Vec<u64> = self
            .emitted
            .keys()
            .filter(|s| !grouped.contains_key(s))
            .cloned()
            .collect();
        for session in stale {
            self.emitted.remove(&session);
        }
        for (session, list) in grouped {
            if self.emitted.get(&session) == Some(&list) {
                continue;
            }
            for spec in &list {
                let Some(img) = terminals.image(session, spec.image_id) else {
                    continue;
                };
                if img.data.is_empty() {
                    continue;
                }
                let encoded = STANDARD.encode(&img.data);
                body.push_str(&format!(
                    "\x1b[{};{}H\x1b]1337;File=inline=1;width={};height={}:{}\x07",
                    u32::from(spec.y).saturating_add(1),
                    u32::from(spec.x).saturating_add(1),
                    spec.cols,
                    spec.rows,
                    encoded
                ));
            }
            self.emitted.insert(session, list);
        }
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

fn init_terminal() -> Result<Terminal<CrosstermBackend<io::Stdout>>, TuiError> {
    enable_raw_mode()?;
    let mut out = io::stdout();
    if let Err(e) = execute!(
        out,
        EnterAlternateScreen,
        EnableBracketedPaste,
        DisableMouseCapture,
        Hide
    ) {
        let _ = disable_raw_mode();
        return Err(TuiError::Io(e));
    }
    match Terminal::new(CrosstermBackend::new(io::stdout())) {
        Ok(terminal) => Ok(terminal),
        Err(e) => {
            let mut out = io::stdout();
            let _ = execute!(
                out,
                DisableBracketedPaste,
                DisableMouseCapture,
                LeaveAlternateScreen,
                Show
            );
            let _ = disable_raw_mode();
            Err(TuiError::Io(e))
        }
    }
}

fn translate_key(key: CKeyEvent) -> Option<KeyEvent> {
    if key.kind == CKeyEventKind::Release {
        return None;
    }
    let mods = key.modifiers;
    let ctrl = mods.contains(CKeyModifiers::CONTROL);
    let alt = mods.contains(CKeyModifiers::ALT);
    let shift = mods.contains(CKeyModifiers::SHIFT);
    let char_mods = Modifiers {
        ctrl,
        alt,
        shift: false,
    };
    let special_mods = Modifiers { ctrl, alt, shift };
    let code = match key.code {
        CKeyCode::Char(c) => {
            if ctrl && !alt && c == '[' {
                return Some(KeyEvent::plain(KeyCode::Esc));
            }
            let mut ch = c;
            if ctrl && ch == '\0' {
                ch = ' ';
            }
            if ctrl && ch.is_ascii_alphabetic() {
                ch = ch.to_ascii_lowercase();
            }
            if ctrl {
                ch = match ch {
                    '4' => '\\',
                    '5' => ']',
                    '6' => '^',
                    '7' => '_',
                    other => other,
                };
            }
            return Some(KeyEvent {
                code: KeyCode::Char(ch),
                modifiers: char_mods,
            });
        }
        CKeyCode::Null => {
            if ctrl {
                return Some(KeyEvent {
                    code: KeyCode::Char(' '),
                    modifiers: char_mods,
                });
            }
            return None;
        }
        CKeyCode::Enter => KeyCode::Enter,
        CKeyCode::Esc => KeyCode::Esc,
        CKeyCode::Tab => {
            if shift {
                return Some(KeyEvent {
                    code: KeyCode::BackTab,
                    modifiers: Modifiers {
                        ctrl,
                        alt,
                        shift: false,
                    },
                });
            }
            KeyCode::Tab
        }
        CKeyCode::BackTab => {
            return Some(KeyEvent {
                code: KeyCode::BackTab,
                modifiers: Modifiers {
                    ctrl,
                    alt,
                    shift: false,
                },
            });
        }
        CKeyCode::Backspace => KeyCode::Backspace,
        CKeyCode::Delete => KeyCode::Delete,
        CKeyCode::Insert => KeyCode::Insert,
        CKeyCode::Up => KeyCode::Up,
        CKeyCode::Down => KeyCode::Down,
        CKeyCode::Left => KeyCode::Left,
        CKeyCode::Right => KeyCode::Right,
        CKeyCode::Home => KeyCode::Home,
        CKeyCode::End => KeyCode::End,
        CKeyCode::PageUp => KeyCode::PageUp,
        CKeyCode::PageDown => KeyCode::PageDown,
        CKeyCode::F(n) => KeyCode::F(n),
        _ => return None,
    };
    Some(KeyEvent {
        code,
        modifiers: special_mods,
    })
}

fn split_query_replies(buf: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < buf.len() {
        if buf[i] != 0x1b {
            out.push(buf[i]);
            i += 1;
            continue;
        }
        if i + 1 < buf.len() && buf[i + 1] == b'_' {
            // Kitty query reply APC: ESC _ G ... ST
            let mut j = i + 2;
            let mut end = None;
            while j < buf.len() {
                if buf[j] == 0x07 || buf[j] == 0x9c {
                    end = Some(j + 1);
                    break;
                }
                if buf[j] == 0x1b && j + 1 < buf.len() && buf[j + 1] == b'\\' {
                    end = Some(j + 2);
                    break;
                }
                j += 1;
            }
            if let Some(next) = end {
                i = next;
                continue;
            }
        }
        if i + 1 < buf.len() && buf[i + 1] == b'[' {
            let mut j = i + 2;
            while j < buf.len() && !(0x40..=0x7e).contains(&buf[j]) {
                j += 1;
            }
            if j < buf.len() {
                let final_byte = buf[j];
                let params = &buf[i + 2..j];
                if final_byte == b't' && params.starts_with(b"4;") {
                    i = j + 1;
                    continue;
                }
            }
        }
        out.push(buf[i]);
        i += 1;
    }
    out
}

fn decode_raw_event(bytes: &mut Vec<u8>) -> Option<TuiEvent> {
    if bytes.is_empty() {
        return None;
    }
    let b0 = bytes[0];
    if b0 == 0x1b {
        if bytes.len() >= 3 && bytes[1] == b'O' {
            let code = match bytes[2] {
                b'A' => Some(KeyCode::Up),
                b'B' => Some(KeyCode::Down),
                b'C' => Some(KeyCode::Right),
                b'D' => Some(KeyCode::Left),
                b'H' => Some(KeyCode::Home),
                b'F' => Some(KeyCode::End),
                b'P' => Some(KeyCode::F(1)),
                b'Q' => Some(KeyCode::F(2)),
                b'R' => Some(KeyCode::F(3)),
                b'S' => Some(KeyCode::F(4)),
                _ => None,
            };
            if let Some(code) = code {
                bytes.drain(..3);
                return Some(TuiEvent::Key(KeyEvent::plain(code)));
            }
        }
        if bytes.len() >= 3
            && bytes[1] == b'['
            && (bytes[2].is_ascii_digit()
                || matches!(
                    bytes[2],
                    b'A' | b'B' | b'C' | b'D' | b'H' | b'F' | b'Z' | b';'
                ))
        {
            let mut end = 3usize;
            while end <= bytes.len() && !(0x40..=0x7e).contains(&bytes[end - 1]) {
                end += 1;
            }
            if end <= bytes.len() && (0x40..=0x7e).contains(&bytes[end - 1]) {
                let seq: Vec<u8> = bytes.drain(..end).collect();
                let code = match seq.as_slice() {
                    [0x1b, b'[', b'A'] => KeyCode::Up,
                    [0x1b, b'[', b'B'] => KeyCode::Down,
                    [0x1b, b'[', b'C'] => KeyCode::Right,
                    [0x1b, b'[', b'D'] => KeyCode::Left,
                    [0x1b, b'[', b'H'] => KeyCode::Home,
                    [0x1b, b'[', b'F'] => KeyCode::End,
                    [0x1b, b'[', b'Z'] => KeyCode::BackTab,
                    _ if seq.len() >= 4 && seq[seq.len() - 1] == b'~' => {
                        let num = std::str::from_utf8(&seq[2..seq.len() - 1])
                            .ok()
                            .and_then(|t| t.parse::<u8>().ok())
                            .unwrap_or(0);
                        match num {
                            1 | 7 => KeyCode::Home,
                            2 => KeyCode::Insert,
                            3 => KeyCode::Delete,
                            4 | 8 => KeyCode::End,
                            5 => KeyCode::PageUp,
                            6 => KeyCode::PageDown,
                            11..=15 => KeyCode::F(num - 10),
                            17..=21 => KeyCode::F(num - 11),
                            23 | 24 => KeyCode::F(num - 12),
                            _ => KeyCode::Esc,
                        }
                    }
                    _ => KeyCode::Esc,
                };
                return Some(TuiEvent::Key(KeyEvent::plain(code)));
            }
        }
        bytes.remove(0);
        return Some(TuiEvent::Key(KeyEvent::plain(KeyCode::Esc)));
    }
    match b0 {
        b'\r' | b'\n' => {
            bytes.remove(0);
            Some(TuiEvent::Key(KeyEvent::plain(KeyCode::Enter)))
        }
        b'\t' => {
            bytes.remove(0);
            Some(TuiEvent::Key(KeyEvent::plain(KeyCode::Tab)))
        }
        0x7f => {
            bytes.remove(0);
            Some(TuiEvent::Key(KeyEvent::plain(KeyCode::Backspace)))
        }
        0x00 => {
            bytes.remove(0);
            Some(TuiEvent::Key(KeyEvent {
                code: KeyCode::Char(' '),
                modifiers: Modifiers {
                    ctrl: true,
                    alt: false,
                    shift: false,
                },
            }))
        }
        b @ 0x01..=0x1a => {
            bytes.remove(0);
            let ch = (b - 1 + b'a') as char;
            Some(TuiEvent::Key(KeyEvent::ctrl(ch)))
        }
        b @ 0x1c..=0x1f => {
            bytes.remove(0);
            let ch = match b {
                0x1c => '\\',
                0x1d => ']',
                0x1e => '^',
                _ => '_',
            };
            Some(TuiEvent::Key(KeyEvent::ctrl(ch)))
        }
        _ => {
            let width = if b0 < 0x80 {
                1
            } else if b0 >> 5 == 0b110 {
                2
            } else if b0 >> 4 == 0b1110 {
                3
            } else if b0 >> 3 == 0b11110 {
                4
            } else {
                1
            };
            if bytes.len() < width {
                return None;
            }
            let Ok(s) = std::str::from_utf8(&bytes[..width]) else {
                bytes.remove(0);
                return None;
            };
            let ch = s.chars().next()?;
            bytes.drain(..width);
            Some(TuiEvent::Key(KeyEvent::char(ch)))
        }
    }
}

fn response_has_kitty_ok(buf: &[u8]) -> bool {
    let text = String::from_utf8_lossy(buf);
    text.contains("i=31") && text.contains("OK") && (text.contains("\x1b_G") || text.contains("_G"))
}

fn parse_cell_px(buf: &[u8]) -> Option<(u32, u32)> {
    let text = String::from_utf8_lossy(buf);
    let start = text.find("\x1b[4;")?;
    let rest = &text[start + 4..];
    let end = rest.find('t')?;
    let mut parts = rest[..end].split(';');
    let h_text = parts.next()?;
    let w_text = parts.next()?;
    let h: u32 = h_text.trim().parse().ok()?;
    let w: u32 = w_text.trim().parse().ok()?;
    let (cols, rows) = crossterm::terminal::size().ok()?;
    if cols == 0 || rows == 0 || h == 0 || w == 0 {
        return None;
    }
    let cell_w = (w / u32::from(cols)).max(1);
    let cell_h = (h / u32::from(rows)).max(1);
    Some((cell_w, cell_h))
}

fn delete_image(out: &mut String, host_id: u32) {
    out.push_str("\x1b_Ga=d,d=i,i=");
    out.push_str(&host_id.to_string());
    out.push_str(",q=2\x1b\\");
}

fn transmit_kitty_image(out: &mut String, host_id: u32, image: &GraphicsImage) {
    if image.data.is_empty() {
        return;
    }
    let encoded = STANDARD.encode(&image.data);
    let bytes = encoded.as_bytes();
    let mut offset = 0usize;
    let mut first = true;
    while offset < bytes.len() {
        let end = (offset + 4096).min(bytes.len());
        let chunk = &bytes[offset..end];
        let more = end < bytes.len();
        if first {
            out.push_str("\x1b_Ga=t,f=");
            out.push_str(&image.format.to_string());
            out.push_str(",t=d,i=");
            out.push_str(&host_id.to_string());
            out.push_str(",q=2");
            if image.compressed && image.format != 100 {
                out.push_str(",o=z");
            }
            out.push_str(if more { ",m=1;" } else { ",m=0;" });
            if let Ok(text) = std::str::from_utf8(chunk) {
                out.push_str(text);
            }
            out.push_str("\x1b\\");
            first = false;
        } else {
            out.push_str(if more { "\x1b_Gm=1;" } else { "\x1b_Gm=0;" });
            if let Ok(text) = std::str::from_utf8(chunk) {
                out.push_str(text);
            }
            out.push_str("\x1b\\");
        }
        offset = end;
    }
}

fn emit_kitty_placement(out: &mut String, host_id: u32, spec: &PlacementSpec) {
    out.push_str(&format!(
        "\x1b[{};{}H",
        u32::from(spec.y).saturating_add(1),
        u32::from(spec.x).saturating_add(1)
    ));
    out.push_str("\x1b_Ga=p,i=");
    out.push_str(&host_id.to_string());
    out.push_str(",p=");
    out.push_str(&spec.placement_id.to_string());
    out.push_str(",c=");
    out.push_str(&spec.cols.to_string());
    out.push_str(",r=");
    out.push_str(&spec.rows.to_string());
    if spec.x_pixel > 0 {
        out.push_str(",x=");
        out.push_str(&spec.x_pixel.to_string());
    }
    if spec.y_pixel > 0 {
        out.push_str(",y=");
        out.push_str(&spec.y_pixel.to_string());
    }
    if spec.z_index != 0 {
        out.push_str(",z=");
        out.push_str(&spec.z_index.to_string());
    }
    out.push_str(",C=1,q=2\x1b\\");
}
