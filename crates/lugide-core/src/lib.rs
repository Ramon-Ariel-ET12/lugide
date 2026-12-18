//! Lugide editor core: buffers, windows, modal editing, undo, registers, Ex dispatch.

use lugide_input::KeyEvent;
use std::path::PathBuf;

mod buffer;
mod cmdline;
mod directory;
mod editing;
mod editor;
mod ex_impl;
mod extension_impl;
mod floating_terminal;
mod help;
mod insert;
pub mod keyhints;
mod messages;
mod motions;
mod multicursor;
pub mod native_bindings;
mod normal;
mod notifications;
mod registers;
mod search_state;
mod statusline;
mod visual;
mod window;
mod wrap_nav;

pub use buffer::Buffer;
pub use editor::Editor;
pub use floating_terminal::{
    FloatingTerminalInstance, FloatingTerminalManager, FloatingTerminalView,
    DEFAULT_FLOATING_TERMINAL_INSTANCE,
};
pub use messages::{MessageEntry, MessageHistory};
pub use notifications::{Notification, NotificationCenter};
pub use statusline::{StatuslineBufferKind, StatuslineModel};
pub use window::Window;

pub type BufferId = usize;
pub type WindowId = usize;
pub type TerminalId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisualKind {
    Char,
    Line,
    Block,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Insert,
    Replace,
    Visual(VisualKind),
    CommandLine,
    Terminal,
}

/// Lowercase machine-readable mode name used by extension state/events.
pub fn mode_slug(mode: Mode) -> &'static str {
    match mode {
        Mode::Normal => "normal",
        Mode::Insert => "insert",
        Mode::Replace => "replace",
        Mode::Visual(VisualKind::Char) => "visual",
        Mode::Visual(VisualKind::Line) => "visual_line",
        Mode::Visual(VisualKind::Block) => "visual_block",
        Mode::CommandLine => "command_line",
        Mode::Terminal => "terminal",
    }
}

impl Mode {
    /// Uppercase display name used by the status line / mode indicator.
    pub fn display_name(&self) -> &'static str {
        match self {
            Mode::Normal => "NORMAL",
            Mode::Insert => "INSERT",
            Mode::Replace => "REPLACE",
            Mode::Visual(VisualKind::Char) => "VISUAL",
            Mode::Visual(VisualKind::Line) => "V-LINE",
            Mode::Visual(VisualKind::Block) => "V-BLOCK",
            Mode::CommandLine => "COMMAND",
            Mode::Terminal => "TERMINAL",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileFormat {
    Lf,
    CrLf,
}

impl FileFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisualSelection {
    pub kind: VisualKind,
    pub anchor: Cursor,
    pub cursor: Cursor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmdlineKind {
    Ex,
    SearchForward,
    SearchBackward,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandLine {
    pub kind: CmdlineKind,
    pub text: String,
    /// Char index into `text`.
    pub cursor: usize,
}

impl CommandLine {
    pub fn prefix(&self) -> &'static str {
        match self.kind {
            CmdlineKind::Ex => ":",
            CmdlineKind::SearchForward => "/",
            CmdlineKind::SearchBackward => "?",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchFeedback {
    pub query: String,
    pub forward: bool,
    pub matches: Option<usize>,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageLevel {
    Info,
    Success,
    Warning,
    Error,
}

/// Structured event classification for notifications and message logging.
///
/// Only `UserFacing` events are surfaced as toasts and in the user-facing
/// message log. `UiTransition` and `InternalDiagnostic` events are retained in
/// the in-memory message history for debugging without creating noise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationClass {
    UserFacing,
    UiTransition,
    InternalDiagnostic,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub level: MessageLevel,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinderKind {
    Files,
    Buffers,
    Recent,
    Directories,
    Grep,
    GitFiles,
    Commands,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowRect {
    pub window: WindowId,
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorAction {
    Quit,
    OpenTerminal {
        id: TerminalId,
        command: Option<String>,
        cwd: PathBuf,
    },
    OpenFloatingTerminal {
        id: TerminalId,
        command: Option<String>,
        cwd: PathBuf,
        restart: bool,
    },
    CloseTerminal(TerminalId),
    TerminalInput {
        id: TerminalId,
        keys: Vec<KeyEvent>,
    },
    TerminalPaste {
        id: TerminalId,
        text: String,
    },
    TerminalScroll {
        id: TerminalId,
        delta: isize,
        to_bottom: bool,
    },
    ShellCommand {
        command: String,
        cwd: PathBuf,
    },
    InteractiveShell {
        cwd: PathBuf,
    },
    RebuildExtensions,
    ConfigInit,
    MigrateLegacyConfig,
    OpenFinder {
        kind: FinderKind,
    },
    ClipboardCopy {
        register: char,
        text: String,
        linewise: bool,
    },
    ClipboardPaste {
        register: char,
        before: bool,
        count: usize,
        visual: Option<VisualSelection>,
    },
    RunExtensionCommand {
        command: String,
        args: Vec<String>,
        extension: Option<String>,
    },
    OpenPager {
        title: String,
        content: String,
    },
    SetMapping {
        mode: String,
        lhs: String,
        rhs: String,
        recursive: bool,
    },
    RemoveMapping {
        mode: String,
        lhs: String,
    },
    ClearMappings {
        mode: Option<String>,
    },
    ListMappings,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorEvent {
    ModeChanged {
        from: Mode,
        to: Mode,
    },
    BufferChanged {
        buffer: BufferId,
    },
    BufferSaved {
        buffer: BufferId,
        path: Option<PathBuf>,
    },
    BufferOpened {
        buffer: BufferId,
        path: Option<PathBuf>,
    },
    BufferClosed {
        buffer: BufferId,
    },
    CursorMoved {
        buffer: BufferId,
        line: usize,
        col: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionCommandInfo {
    pub name: String,
    pub extension: String,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionBufferInfo {
    pub id: BufferId,
    pub path: Option<String>,
    pub modified: bool,
    pub line_count: usize,
    /// 1-based line.
    pub cursor_line: usize,
    /// 1-based char column.
    pub cursor_col: usize,
    pub mode: String,
}

/// Positions are 1-based lines and 1-based Unicode scalar columns; `end` is exclusive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionTextEdit {
    pub start_line: usize,
    pub start_col: usize,
    pub end_line: usize,
    pub end_col: usize,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExtensionActionRequest {
    OpenFile(String),
    Save,
    Quit { bang: bool },
    SetOption { name: String, value: String },
    SetCursor { line: usize, col: usize },
    ShowMessage(String),
}
