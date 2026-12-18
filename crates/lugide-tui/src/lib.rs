//! Terminal user interface: rendering, input events, overlays, host-terminal
//! graphics capability negotiation, and protocol forwarding.

mod caps;
mod render;
mod statusline;
pub mod ui;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use caps::{ReplyParser, DA1_GRACE, DETECTION_DEADLINE};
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
use lugide_config::{TerminalUiConfig, UiConfig};
use lugide_core::{Editor, WindowId, WindowRect};
use lugide_input::{KeyCode, KeyEvent, Modifiers};
use lugide_terminal::{GraphicsCapabilities, GraphicsImage, TerminalManager};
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
    pub tmux_passthrough: bool,
    /// Host feature support discovered via feature query. Kept informational:
    /// Lugide does not forward Unicode placeholder placements.
    pub kitty_unicode_placeholders: bool,
    pub kitty_cursor_policy: bool,
}

impl GraphicsSupport {
    pub fn any(&self) -> bool {
        self.kitty || self.iterm2
    }

    /// Capabilities advertised back to programs running in integrated terminals.
    /// Unicode placeholders are deliberately false until placeholder rendering is
    /// implemented; nothing is claimed that Lugide cannot faithfully forward.
    pub fn terminal_capabilities(&self) -> GraphicsCapabilities {
        GraphicsCapabilities {
            kitty: self.kitty,
            kitty_unicode_placeholders: false,
            kitty_cursor_policy: self.kitty_cursor_policy,
            iterm2: self.iterm2,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FinderRow {
    pub title: String,
    pub subtitle: String,
    /// Character indices inside `title` to highlight.
    pub indices: Vec<u32>,
    /// Character indices inside `subtitle` to highlight.
    pub subtitle_indices: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FinderPreviewHighlight {
    /// Character range within the preview line.
    pub start: usize,
    pub end: usize,
    pub group: lugide_syntax::HighlightGroup,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FinderPreviewLine {
    /// One-based original line number.
    pub number: usize,
    pub text: String,
    pub syntax: Vec<FinderPreviewHighlight>,
    /// All query matches on this line as character ranges.
    pub matches: Vec<(usize, usize)>,
    pub is_focus: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FinderPreview {
    /// File/path label shown in the preview column header.
    pub title: String,
    pub lines: Vec<FinderPreviewLine>,
    pub first_line: usize,
    pub total_lines: usize,
    pub focused_line: Option<usize>,
    /// Character range of the selected occurrence on the focused line.
    pub selected_match: Option<(usize, usize)>,
    pub truncated: bool,
    pub loading: bool,
    /// Fallback/status message when the preview has no lines.
    pub message: Option<String>,
    /// App-controlled vertical scroll offset within `lines`.
    pub scroll: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinderDisplay {
    pub query: String,
    /// Character cursor offset inside the query.
    pub cursor: usize,
    pub kind_label: String,
    pub rows: Vec<FinderRow>,
    pub selected: usize,
    pub loading: bool,
    /// Status text shown when there are no rows (empty query/no matches).
    pub empty_text: Option<String>,
    pub result_count: usize,
    pub preview: Option<FinderPreview>,
    pub preview_enabled: bool,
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

    /// Wrap overlay content to a display width, preserving explicit newlines
    /// so long messages remain fully accessible in the pager.
    pub fn wrapped_lines(&self, width: usize) -> Vec<String> {
        ui::wrap_text(&self.content, width.max(1))
    }
}

/// Geometry of the centered floating terminal panel: (x, y, width, height).
/// Defaults to 80% of the editor width and available height, centered with
/// sensible minimum dimensions clamped to small terminals.
pub fn floating_terminal_rect(screen_w: u16, screen_h: u16) -> Option<(u16, u16, u16, u16)> {
    floating_terminal_rect_with(screen_w, screen_h, &TerminalUiConfig::default())
}

/// Geometry with explicit configured percentages and minimum dimensions.
/// The available editor height excludes the global statusline row.
pub fn floating_terminal_rect_with(
    screen_w: u16,
    screen_h: u16,
    config: &TerminalUiConfig,
) -> Option<(u16, u16, u16, u16)> {
    let area_h = screen_h.saturating_sub(ui::GLOBAL_STATUSLINE_HEIGHT).max(1);
    if screen_w < 8 || area_h < 4 {
        return None;
    }
    let proportional_w = ((u32::from(screen_w) * u32::from(config.width_percent)) / 100) as u16;
    let proportional_h = ((u32::from(area_h) * u32::from(config.height_percent)) / 100) as u16;
    let width = proportional_w.max(config.min_width).min(screen_w).max(1);
    let height = proportional_h.max(config.min_height).min(area_h).max(1);
    let x = screen_w.saturating_sub(width) / 2;
    let y = area_h.saturating_sub(height) / 2;
    Some((x, y, width, height))
}

/// Panel rect and terminal content (body) dimensions shared by rendering and
/// PTY sizing. Card borders, integrated title, footer, and the global statusline
/// are never counted as usable terminal content space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FloatingTerminalLayout {
    pub panel: Rect,
    pub content_cols: u16,
    pub content_rows: u16,
}

pub fn floating_terminal_layout(
    screen_w: u16,
    screen_h: u16,
    config: &TerminalUiConfig,
) -> Option<FloatingTerminalLayout> {
    let (x, y, width, height) = floating_terminal_rect_with(screen_w, screen_h, config)?;
    let panel = Rect::new(x, y, width, height);
    let card = ui::card_layout(
        panel,
        ui::BorderKind::parse(&config.border),
        true,
        ui::Padding::none(),
    );
    Some(FloatingTerminalLayout {
        panel,
        content_cols: card.body.width.max(1),
        content_rows: card.body.height.max(1),
    })
}

/// Panel geometry for overlay/message pagers using the shared layout layer.
pub fn overlay_rect(screen_w: u16, screen_h: u16) -> Rect {
    let screen = Rect::new(0, 0, screen_w, screen_h);
    let mut manager = ui::LayoutManager::new(screen);
    manager
        .place_centered(ui::SurfaceId::Overlay, 88, 85, 40, 7, 0)
        .unwrap_or(screen)
}

/// Wrapped body width and visible rows for the overlay pager, matching the
/// renderer exactly so scrolling maxima are correct after resizes.
pub fn overlay_content_size(screen_w: u16, screen_h: u16, config: &UiConfig) -> (usize, usize) {
    let screen = Rect::new(0, 0, screen_w, screen_h);
    let mut manager = ui::LayoutManager::new(screen);
    let Some(rect) = manager.place_centered(ui::SurfaceId::Overlay, 88, 85, 40, 7, 0) else {
        return (1, 1);
    };
    let card = ui::card_layout(
        rect,
        ui::BorderKind::parse(&config.popup.border),
        true,
        ui::Padding::horizontal(1),
    );
    (
        card.body.width.max(1) as usize,
        card.body.height.max(1) as usize,
    )
}

#[cfg(test)]
mod floating_tests {
    use super::{floating_terminal_layout, floating_terminal_rect, floating_terminal_rect_with};
    use lugide_config::TerminalUiConfig;

    #[test]
    fn floating_terminal_geometry_is_80_percent_centered_and_clamped() {
        let (x, y, w, h) = floating_terminal_rect(140, 40).expect("140x40");
        assert_eq!(w, 112); // 80% of 140
        assert_eq!(h, 31); // 80% of usable 39
        assert_eq!((x, y), ((140 - w) / 2, (39 - h) / 2));
        assert!(x > 0 && y > 0);

        // Resizing recalculates geometry and keeps the panel centered.
        let (x2, y2, w2, h2) = floating_terminal_rect(90, 25).expect("90x25");
        assert_eq!(w2, 72);
        assert_eq!(h2, 19);
        assert_eq!((x2, y2), ((90 - w2) / 2, (24 - h2) / 2));

        // Minimum dimensions clamp to the available area on small terminals.
        let (_, _, w_small, h_small) = floating_terminal_rect(20, 10).expect("small");
        assert_eq!(w_small, 20);
        assert_eq!(h_small, 8);
        let (_, _, w_large, h_large) = floating_terminal_rect(300, 120).expect("large");
        assert_eq!(w_large, 240);
        assert_eq!(h_large, 95);

        // Configurable dimensions are honored and card chrome is excluded from
        // the terminal body dimensions used for PTY rows/columns.
        let config = TerminalUiConfig {
            width_percent: 50,
            height_percent: 50,
            ..TerminalUiConfig::default()
        };
        let (_, _, configured_w, configured_h) =
            floating_terminal_rect_with(120, 30, &config).expect("configured");
        assert_eq!(configured_w, 60);
        assert_eq!(configured_h, 14);
        let layout = floating_terminal_layout(120, 30, &config).expect("layout");
        assert_eq!(layout.content_cols, configured_w - 2);
        assert_eq!(layout.content_rows, configured_h - 4);

        // Too-small terminals degrade safely instead of panicking.
        assert!(floating_terminal_rect(7, 10).is_none());
        assert!(floating_terminal_rect(80, 4).is_none());
        assert!(floating_terminal_rect(0, 0).is_none());
    }
}

pub struct RenderState<'a> {
    pub editor: &'a mut Editor,
    pub terminals: &'a TerminalManager,
    pub overlay: Option<&'a Overlay>,
    pub finder: Option<&'a FinderDisplay>,
    pub keyhints: Option<&'a lugide_core::keyhints::KeyHintState>,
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
    pub serial: u64,
    pub x: u16,
    pub y: u16,
    /// 0 means let the outer terminal use the image's natural size.
    pub cols: u32,
    pub rows: u32,
    pub source_x: u32,
    pub source_y: u32,
    pub source_width: u32,
    pub source_height: u32,
    /// Kitty X/Y pixel offsets within the anchor cell.
    pub offset_x: i32,
    pub offset_y: i32,
    pub z_index: i32,
}

#[derive(Clone, Copy, Debug)]
struct ImageEntry {
    host_id: u32,
}

#[derive(Default)]
struct SessionGraphics {
    images: HashMap<u32, ImageEntry>,
    generations: HashMap<u32, u64>,
    specs: Vec<PlacementSpec>,
}

pub struct Renderer {
    terminal: Terminal<CrosstermBackend<io::Stdout>>,
    active: bool,
    restored: bool,
    redraw_graphics: bool,
    cell_px: Option<(u32, u32)>,
    cell_px_explicit: bool,
    host_pixels: Option<(u32, u32)>,
    tmux_passthrough: bool,
    session_graphics: HashMap<u64, SessionGraphics>,
    iterm2_emitted: HashMap<u64, (Vec<PlacementSpec>, HashMap<u32, u64>)>,
    next_image_id: u32,
    next_placement_id: u32,
    graphics_mode: u8,
    pending_raw: Vec<u8>,
    late_reply_parser: ReplyParser,
    late_reply_until: Option<Instant>,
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
            cell_px: None,
            cell_px_explicit: false,
            host_pixels: None,
            tmux_passthrough: false,
            session_graphics: HashMap::new(),
            iterm2_emitted: HashMap::new(),
            next_image_id: 10000,
            next_placement_id: 1000,
            graphics_mode: 0,
            pending_raw: Vec::new(),
            late_reply_parser: ReplyParser::new(),
            late_reply_until: None,
        })
    }

    /// Discover host-terminal graphics capabilities through protocol
    /// negotiation. The host terminal is never selected or launched by Lugide.
    /// Call once after `new()` before the first draw; consumes capability replies
    /// and preserves any non-reply bytes as input.
    pub fn detect_graphics(&mut self) -> GraphicsSupport {
        self.refresh_geometry_from_os();
        let tmux = std::env::var_os("TMUX")
            .map(|value| !value.is_empty())
            .unwrap_or(false);
        let payload = caps::capability_query();
        let wire = if tmux {
            caps::wrap_tmux(&payload)
        } else {
            payload
        };
        let mut stdout = io::stdout();
        if stdout.write_all(&wire).is_err() || stdout.flush().is_err() {
            return GraphicsSupport::default();
        }
        let mut parser = ReplyParser::new();
        let start = Instant::now();
        let hard_deadline = start + DETECTION_DEADLINE;
        let mut deadline = hard_deadline;
        let mut grace_armed = false;
        loop {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let remaining = deadline.saturating_duration_since(now);
            if remaining.is_zero() {
                break;
            }
            let timeout_ms = remaining.as_millis().min(20).min(i32::MAX as u128) as i32;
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
                continue;
            }
            if pfd.revents & (libc::POLLNVAL | libc::POLLERR | libc::POLLHUP) != 0
                && pfd.revents & libc::POLLIN == 0
            {
                break;
            }
            let mut chunk = [0u8; 2048];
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
            parser.push(&chunk[..n as usize]);
            if parser.info.da1 && !grace_armed {
                grace_armed = true;
                let grace = Instant::now() + DA1_GRACE;
                if grace < deadline {
                    deadline = grace;
                }
            }
        }
        parser.finish();
        if !parser.leftovers.is_empty() {
            self.pending_raw.extend_from_slice(&parser.leftovers);
        }
        // Continue filtering reply-shaped bytes for a short bounded window so
        // late capability responses cannot reach the keyboard pipeline.
        self.late_reply_parser = ReplyParser::new();
        self.late_reply_until = Some(Instant::now() + Duration::from_millis(750));
        let info = parser.info;
        if let Some(pixels) = info.window_pixels {
            self.host_pixels = Some(pixels);
        }
        if let Some(cell) = info.cell_pixels {
            self.cell_px = Some(cell);
            self.cell_px_explicit = true;
        }
        if !self.cell_px_explicit {
            self.recompute_cell_from_ratio();
        }
        if self.host_pixels.is_none() {
            if let Some((cols, rows, w, h)) = caps::host_window_size() {
                if w > 0 && h > 0 {
                    self.host_pixels = Some((w, h));
                    if !self.cell_px_explicit && cols > 0 && rows > 0 {
                        self.cell_px =
                            Some(((w / u32::from(cols)).max(1), (h / u32::from(rows)).max(1)));
                    }
                }
            }
        }

        let tmux_passthrough = tmux && info.kitty_query_ok;
        let kitty = info.kitty_query_ok;
        let term_program = std::env::var("TERM_PROGRAM").unwrap_or_default();
        let lc_terminal = std::env::var("LC_TERMINAL").unwrap_or_default();
        // iTerm2 inline images have no protocol query; preserve the environment
        // hint only outside tmux and when Kitty was not negotiated.
        let iterm2 =
            !tmux && !kitty && (term_program == "iTerm.app" || lc_terminal.contains("iTerm"));
        self.tmux_passthrough = tmux_passthrough;
        GraphicsSupport {
            kitty,
            iterm2,
            tmux_passthrough,
            kitty_unicode_placeholders: info.unicode_placeholders,
            kitty_cursor_policy: info.cursor_policy,
        }
    }

    pub fn draw(&mut self, state: RenderState<'_>) -> Result<(), TuiError> {
        let RenderState {
            editor,
            terminals,
            overlay,
            finder,
            keyhints,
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
                        finder,
                        keyhints,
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
        self.drain_late_replies();
        if !self.pending_raw.is_empty() {
            if let Some(event) = decode_raw_event(&mut self.pending_raw) {
                return Ok(Some(event));
            }
            // Incomplete UTF-8 tail from startup input: try to append bytes that
            // are already available, otherwise drop the incomplete tail so it
            // can never wedge pending input forever.
            if self.try_append_raw_input() {
                if let Some(event) = decode_raw_event(&mut self.pending_raw) {
                    return Ok(Some(event));
                }
            }
            self.pending_raw.clear();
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
                Event::Resize(w, h) => {
                    self.refresh_geometry();
                    return Ok(Some(TuiEvent::Resize(w, h)));
                }
                _ => {}
            }
            if Instant::now() >= deadline && !event::poll(Duration::ZERO)? {
                return Ok(None);
            }
        }
    }

    fn drain_late_replies(&mut self) {
        let Some(until) = self.late_reply_until else {
            return;
        };
        if Instant::now() >= until {
            self.late_reply_until = None;
            return;
        }
        loop {
            let mut pfd = libc::pollfd {
                fd: 0,
                events: libc::POLLIN,
                revents: 0,
            };
            let rc = unsafe { libc::poll(&mut pfd, 1, 0) };
            if rc <= 0 || pfd.revents & libc::POLLIN == 0 {
                break;
            }
            let mut chunk = [0u8; 1024];
            let n = unsafe { libc::read(0, chunk.as_mut_ptr() as *mut libc::c_void, chunk.len()) };
            if n <= 0 {
                break;
            }
            self.late_reply_parser.push(&chunk[..n as usize]);
            if !self.late_reply_parser.leftovers.is_empty() {
                let leftovers = std::mem::take(&mut self.late_reply_parser.leftovers);
                self.pending_raw.extend_from_slice(&leftovers);
                self.late_reply_until = None;
                break;
            }
        }
    }

    fn try_append_raw_input(&mut self) -> bool {
        let mut pfd = libc::pollfd {
            fd: 0,
            events: libc::POLLIN,
            revents: 0,
        };
        let rc = unsafe { libc::poll(&mut pfd, 1, 0) };
        if rc <= 0 || pfd.revents & libc::POLLIN == 0 {
            return false;
        }
        let mut chunk = [0u8; 64];
        let n = unsafe { libc::read(0, chunk.as_mut_ptr() as *mut libc::c_void, chunk.len()) };
        if n <= 0 {
            return false;
        }
        self.pending_raw.extend_from_slice(&chunk[..n as usize]);
        true
    }

    pub fn size(&self) -> Result<(u16, u16), TuiError> {
        Ok(crossterm::terminal::size()?)
    }

    /// Host terminal window pixels `(width, height)` when known from the OS or
    /// active CSI 14t reply. Never invented.
    pub fn window_pixel_size(&self) -> Option<(u16, u16)> {
        self.host_pixels.map(|(w, h)| {
            (
                u16::try_from(w).unwrap_or(u16::MAX),
                u16::try_from(h).unwrap_or(u16::MAX),
            )
        })
    }

    /// Host cell pixels `(width, height)` when known from a CSI 16t reply or
    /// derived from valid window pixels and text-grid dimensions.
    pub fn cell_pixel_size(&self) -> Option<(u32, u32)> {
        self.cell_px
    }

    /// Refresh geometry after a resize; pixel values remain unknown if the host
    /// does not expose them.
    pub fn refresh_geometry(&mut self) {
        self.refresh_geometry_from_os();
        if !self.cell_px_explicit {
            self.recompute_cell_from_ratio();
        }
    }

    fn refresh_geometry_from_os(&mut self) {
        if let Some((cols, rows, w, h)) = caps::host_window_size() {
            if w > 0 && h > 0 {
                self.host_pixels = Some((w, h));
                if !self.cell_px_explicit && cols > 0 && rows > 0 {
                    self.cell_px =
                        Some(((w / u32::from(cols)).max(1), (h / u32::from(rows)).max(1)));
                }
            }
        }
    }

    fn recompute_cell_from_ratio(&mut self) {
        let Some((w, h)) = self.host_pixels else {
            return;
        };
        let Ok((cols, rows)) = crossterm::terminal::size() else {
            return;
        };
        if cols == 0 || rows == 0 {
            return;
        }
        self.cell_px = Some(((w / u32::from(cols)).max(1), (h / u32::from(rows)).max(1)));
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
        self.session_graphics.clear();
        self.iterm2_emitted.clear();
        self.graphics_mode = 0;
        self.refresh_geometry_from_os();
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

    /// Force a complete redraw on the next `draw` (including graphics).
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
        let mut body = String::new();
        if self.graphics_mode == 1 || self.graphics_mode == 0 {
            let hosts: Vec<u32> = self
                .session_graphics
                .values()
                .flat_map(|session| session.images.values().map(|entry| entry.host_id))
                .collect();
            for host in hosts {
                delete_image(&mut body, host);
            }
        }
        self.session_graphics.clear();
        self.iterm2_emitted.clear();
        self.graphics_mode = 0;
        if body.is_empty() {
            return;
        }
        let payload = if self.tmux_passthrough {
            caps::wrap_tmux_str(&body)
        } else {
            body
        };
        let mut stdout = io::stdout();
        let _ = stdout.write_all(payload.as_bytes());
        let _ = stdout.flush();
    }

    fn alloc_host_id(&mut self) -> u32 {
        loop {
            let mut id = self.next_image_id;
            if id == 0 || id == 31 || id == 32 {
                id = 10000;
            }
            self.next_image_id = if id >= u32::MAX - 1 { 10000 } else { id + 1 };
            if !self
                .session_graphics
                .values()
                .any(|session| session.images.values().any(|entry| entry.host_id == id))
            {
                return id;
            }
        }
    }

    fn alloc_placement_id(&mut self) -> u32 {
        let id = self.next_placement_id.max(1);
        self.next_placement_id = if id >= u32::MAX - 1 { 1000 } else { id + 1 };
        if id == 0 {
            1
        } else {
            id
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
            let hosts: Vec<u32> = self
                .session_graphics
                .values()
                .flat_map(|session| session.images.values().map(|entry| entry.host_id))
                .collect();
            for host in hosts {
                delete_image(&mut body, host);
            }
            self.session_graphics.clear();
            self.iterm2_emitted.clear();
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
        let payload = if self.tmux_passthrough {
            caps::wrap_tmux_str(&body)
        } else {
            body
        };
        let mut seq = String::with_capacity(payload.len() + 8);
        seq.push_str("\x1b[?25l");
        seq.push_str(&payload);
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
            let Some(image) = terminals.image(spec.session, spec.image_id) else {
                continue;
            };
            if !image_transmittable(image) {
                continue;
            }
            grouped.entry(spec.session).or_default().push(spec.clone());
        }

        let remove_sessions: Vec<u64> = self
            .session_graphics
            .keys()
            .filter(|session| !grouped.contains_key(session))
            .copied()
            .collect();
        for session in remove_sessions {
            if let Some(old) = self.session_graphics.remove(&session) {
                for entry in old.images.values() {
                    delete_image(body, entry.host_id);
                }
            }
        }

        for (session, list) in grouped {
            if let Some(existing) = self.session_graphics.get(&session) {
                let specs_changed = existing.specs != list;
                let images_missing = list
                    .iter()
                    .any(|spec| !existing.images.contains_key(&spec.image_id));
                let generations_changed = list.iter().any(|spec| {
                    let current = terminals
                        .image(session, spec.image_id)
                        .map(|image| image.generation);
                    current != existing.generations.get(&spec.image_id).copied()
                });
                if !specs_changed && !images_missing && !generations_changed {
                    continue;
                }
            }
            if let Some(old) = self.session_graphics.remove(&session) {
                for entry in old.images.values() {
                    delete_image(body, entry.host_id);
                }
            }
            let mut entry = SessionGraphics::default();
            let mut seen: HashSet<u32> = HashSet::new();
            for spec in &list {
                if !seen.insert(spec.image_id) {
                    continue;
                }
                let Some(image) = terminals.image(session, spec.image_id) else {
                    continue;
                };
                if !image_transmittable(image) {
                    continue;
                }
                let host = self.alloc_host_id();
                transmit_kitty_image(body, host, image);
                entry
                    .images
                    .insert(spec.image_id, ImageEntry { host_id: host });
                entry.generations.insert(spec.image_id, image.generation);
            }
            let mut emitted = Vec::new();
            for spec in &list {
                let Some(image) = entry.images.get(&spec.image_id) else {
                    continue;
                };
                let placement_id = self.alloc_placement_id();
                emit_kitty_placement(body, image.host_id, placement_id, spec);
                emitted.push(spec.clone());
            }
            entry.specs = emitted;
            self.session_graphics.insert(session, entry);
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
            .iterm2_emitted
            .keys()
            .filter(|session| !grouped.contains_key(session))
            .copied()
            .collect();
        for session in stale {
            self.iterm2_emitted.remove(&session);
        }
        for (session, list) in grouped {
            let generations: HashMap<u32, u64> = list
                .iter()
                .filter_map(|spec| {
                    terminals
                        .image(session, spec.image_id)
                        .map(|img| (spec.image_id, img.generation))
                })
                .collect();
            if let Some((previous, previous_generations)) = self.iterm2_emitted.get(&session) {
                if previous == &list && previous_generations == &generations {
                    continue;
                }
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
            self.iterm2_emitted.insert(session, (list, generations));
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

/// Parse xterm CSI key sequences including modifier parameters such as
/// `ESC[1;2A` (Shift+Up) or `ESC[1;5C` (Ctrl+Right).
fn parse_csi_event(seq: &[u8]) -> Option<KeyEvent> {
    if seq.len() < 3 || seq[0] != 0x1b || seq[1] != b'[' {
        return None;
    }
    let final_byte = *seq.last()?;
    let params_bytes = &seq[2..seq.len() - 1];
    let params: Vec<u16> = if params_bytes.is_empty() {
        Vec::new()
    } else {
        let text = std::str::from_utf8(params_bytes).ok()?;
        let mut values = Vec::new();
        for part in text.split(';') {
            values.push(if part.is_empty() {
                0
            } else {
                part.parse::<u16>().ok()?
            });
        }
        values
    };
    let modifier_raw = params.get(1).copied().unwrap_or(1);
    let bits = modifier_raw.saturating_sub(1);
    let modifiers = Modifiers {
        shift: bits & 1 != 0,
        alt: bits & 2 != 0,
        ctrl: bits & 4 != 0,
    };
    let code = match final_byte {
        b'A' => KeyCode::Up,
        b'B' => KeyCode::Down,
        b'C' => KeyCode::Right,
        b'D' => KeyCode::Left,
        b'H' => KeyCode::Home,
        b'F' => KeyCode::End,
        b'Z' => KeyCode::BackTab,
        b'P' => KeyCode::F(1),
        b'Q' => KeyCode::F(2),
        b'R' => KeyCode::F(3),
        b'S' => KeyCode::F(4),
        b'~' => {
            let num = params.first().copied().unwrap_or(0);
            match num {
                1 | 7 => KeyCode::Home,
                2 => KeyCode::Insert,
                3 => KeyCode::Delete,
                4 | 8 => KeyCode::End,
                5 => KeyCode::PageUp,
                6 => KeyCode::PageDown,
                11..=15 => KeyCode::F((num - 10) as u8),
                17..=21 => KeyCode::F((num - 11) as u8),
                23 | 24 => KeyCode::F((num - 12) as u8),
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(KeyEvent { code, modifiers })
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
                let event = parse_csi_event(&seq).unwrap_or_else(|| KeyEvent::plain(KeyCode::Esc));
                return Some(TuiEvent::Key(event));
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

fn image_transmittable(image: &GraphicsImage) -> bool {
    if image.data.is_empty() {
        return false;
    }
    if image.format != 100 && (image.width_px == 0 || image.height_px == 0) {
        return false;
    }
    // Compressed PNG needs the original uncompressed size in the S key, which
    // is not tracked; refuse rather than emit an invalid image.
    if image.compressed && image.format == 100 {
        return false;
    }
    true
}

fn delete_image(out: &mut String, host_id: u32) {
    out.push_str("\x1b_Ga=d,d=I,i=");
    out.push_str(&host_id.to_string());
    out.push_str(",q=2\x1b\\");
}

fn transmit_kitty_image(out: &mut String, host_id: u32, image: &GraphicsImage) {
    if !image_transmittable(image) {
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
            if image.format != 100 {
                out.push_str(",s=");
                out.push_str(&image.width_px.to_string());
                out.push_str(",v=");
                out.push_str(&image.height_px.to_string());
            }
            if image.compressed {
                out.push_str(",o=z");
            }
            out.push_str(",q=2");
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

fn emit_kitty_placement(
    out: &mut String,
    host_image: u32,
    host_placement: u32,
    spec: &PlacementSpec,
) {
    out.push_str(&format!(
        "\x1b[{};{}H",
        u32::from(spec.y).saturating_add(1),
        u32::from(spec.x).saturating_add(1)
    ));
    out.push_str("\x1b_Ga=p,i=");
    out.push_str(&host_image.to_string());
    out.push_str(",p=");
    out.push_str(&host_placement.to_string());
    if spec.cols > 0 {
        out.push_str(",c=");
        out.push_str(&spec.cols.to_string());
    }
    if spec.rows > 0 {
        out.push_str(",r=");
        out.push_str(&spec.rows.to_string());
    }
    if spec.source_width > 0 && spec.source_height > 0 {
        out.push_str(",x=");
        out.push_str(&spec.source_x.to_string());
        out.push_str(",y=");
        out.push_str(&spec.source_y.to_string());
        out.push_str(",w=");
        out.push_str(&spec.source_width.to_string());
        out.push_str(",h=");
        out.push_str(&spec.source_height.to_string());
    }
    if spec.offset_x > 0 {
        out.push_str(",X=");
        out.push_str(&spec.offset_x.to_string());
    }
    if spec.offset_y > 0 {
        out.push_str(",Y=");
        out.push_str(&spec.offset_y.to_string());
    }
    if spec.z_index != 0 {
        out.push_str(",z=");
        out.push_str(&spec.z_index.to_string());
    }
    out.push_str(",C=1,q=2\x1b\\");
}

#[cfg(test)]
mod input_decode_tests {
    use super::*;

    #[test]
    fn raw_csi_modified_arrows_decode_shift_and_ctrl_modifiers() {
        let mut bytes = b"\x1b[1;2A".to_vec();
        let Some(TuiEvent::Key(up)) = decode_raw_event(&mut bytes) else {
            panic!("expected shift-up key event");
        };
        assert_eq!(up.code, KeyCode::Up);
        assert!(up.modifiers.shift && !up.modifiers.ctrl && !up.modifiers.alt);
        assert!(bytes.is_empty());

        let mut bytes = b"\x1b[1;5C".to_vec();
        let Some(TuiEvent::Key(right)) = decode_raw_event(&mut bytes) else {
            panic!("expected ctrl-right key event");
        };
        assert_eq!(right.code, KeyCode::Right);
        assert!(right.modifiers.ctrl && !right.modifiers.shift);

        let mut bytes = b"\x1b[1;2D".to_vec();
        let Some(TuiEvent::Key(left)) = decode_raw_event(&mut bytes) else {
            panic!("expected shift-left key event");
        };
        assert_eq!(left.code, KeyCode::Left);
        assert!(left.modifiers.shift);

        let mut bytes = b"\x1b[1;2B".to_vec();
        let Some(TuiEvent::Key(down)) = decode_raw_event(&mut bytes) else {
            panic!("expected shift-down key event");
        };
        assert_eq!(down.code, KeyCode::Down);
        assert!(down.modifiers.shift);

        // Unmodified legacy arrows remain unshifted.
        let mut bytes = b"\x1b[A".to_vec();
        let Some(TuiEvent::Key(plain_up)) = decode_raw_event(&mut bytes) else {
            panic!("expected plain up");
        };
        assert_eq!(plain_up.code, KeyCode::Up);
        assert_eq!(plain_up.modifiers, Modifiers::default());
    }

    #[test]
    fn crossterm_special_shift_arrows_preserve_shift_while_letters_stay_text() {
        let shift_up = CKeyEvent::new(CKeyCode::Up, CKeyModifiers::SHIFT);
        let translated = translate_key(shift_up).expect("shift-up");
        assert_eq!(translated.code, KeyCode::Up);
        assert!(translated.modifiers.shift);
        let shift_right = translate_key(CKeyEvent::new(CKeyCode::Right, CKeyModifiers::SHIFT))
            .expect("shift-right");
        assert_eq!(shift_right.code, KeyCode::Right);
        assert!(shift_right.modifiers.shift);
        // Uppercase letters are text input, not modified navigation events.
        let upper = translate_key(CKeyEvent::new(CKeyCode::Char('H'), CKeyModifiers::SHIFT))
            .expect("uppercase H");
        assert_eq!(upper.code, KeyCode::Char('H'));
        assert!(!upper.modifiers.shift && !upper.modifiers.ctrl);
    }
}
