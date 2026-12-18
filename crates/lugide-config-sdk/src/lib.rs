//! Lugide native Rust configuration SDK.
//!
//! User configuration projects depend on this crate and implement a
//! `configure(&mut ConfigBuilder)` function. Calling [`run`] validates the
//! resulting configuration and writes a single versioned JSON snapshot to
//! stdout. Lugide's host builds the project with Cargo, executes the resulting
//! binary, validates the snapshot and atomically stores it as the active
//! configuration.
//!
//! # Example
//!
//! ```rust
//! use lugide_config_sdk::prelude::*;
//!
//! fn main() {
//!     if let Err(e) = run(configure) {
//!         eprintln!("lugide config: {e}");
//!         std::process::exit(1);
//!     }
//! }
//!
//! fn configure(config: &mut ConfigBuilder) -> Result<(), ConfigError> {
//!     config.leader(Key::Space);
//!     config
//!         .options()
//!         .number(true)
//!         .relativenumber(true)
//!         .tabstop(4)
//!         .shiftwidth(4)
//!         .expandtab(true);
//!     config.map(Mode::Normal, "<Leader>w", Action::Write);
//!     config.map(Mode::Insert, "jk", Action::keys("<Esc>"));
//!     Ok(())
//! }
//! ```

use std::fmt;
use std::io::Write;

/// Version of the snapshot/config API supported by this SDK.
pub const CONFIG_API_VERSION: u32 = 1;

/// Alias for [`CONFIG_API_VERSION`].
pub const SUPPORTED_API_VERSION: u32 = CONFIG_API_VERSION;

/// Return the snapshot/config API version supported by this SDK.
pub fn api_version() -> u32 {
    CONFIG_API_VERSION
}

/// Editor mode targeted by a mapping.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Normal mode.
    Normal,
    /// Insert mode.
    Insert,
    /// Visual mode.
    Visual,
    /// Command-line mode.
    Cmdline,
    /// Terminal mode.
    Terminal,
}

impl Mode {
    /// Canonical snapshot name of the mode.
    pub fn as_str(&self) -> &'static str {
        match self {
            Mode::Normal => "normal",
            Mode::Insert => "insert",
            Mode::Visual => "visual",
            Mode::Cmdline => "cmdline",
            Mode::Terminal => "terminal",
        }
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A single typed key, optionally wrapped with Ctrl or Alt modifiers.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// A literal character.
    Char(char),
    /// Space key.
    Space,
    /// Tab key.
    Tab,
    /// Enter/Return key.
    Enter,
    /// Escape key.
    Esc,
    /// Backspace key.
    Backspace,
    /// Delete key.
    Delete,
    /// Insert key.
    Insert,
    /// Home key.
    Home,
    /// End key.
    End,
    /// Page Up key.
    PageUp,
    /// Page Down key.
    PageDown,
    /// Up arrow.
    Up,
    /// Down arrow.
    Down,
    /// Left arrow.
    Left,
    /// Right arrow.
    Right,
    /// Function key (`<F1>` through `<F12>` are understood by Lugide).
    F(u8),
    /// A Ctrl-modified key.
    Ctrl(Box<Key>),
    /// An Alt/Meta-modified key.
    Alt(Box<Key>),
    /// A Shift-modified key.
    Shift(Box<Key>),
}

impl Key {
    /// Construct a literal character key.
    pub fn char(ch: char) -> Self {
        Key::Char(ch)
    }

    /// Construct a function key.
    pub fn f(number: u8) -> Self {
        Key::F(number)
    }

    /// Wrap this key with the Ctrl modifier.
    pub fn ctrl(self) -> Self {
        Key::Ctrl(Box::new(self))
    }

    /// Wrap this key with the Alt modifier.
    pub fn alt(self) -> Self {
        Key::Alt(Box::new(self))
    }

    /// Wrap this key with the Shift modifier.
    pub fn shift(self) -> Self {
        Key::Shift(Box::new(self))
    }

    /// Encode this key in Lugide key notation.
    pub fn to_notation(&self) -> String {
        format_key_notation(self)
    }
}

impl From<char> for Key {
    fn from(ch: char) -> Self {
        Key::Char(ch)
    }
}

fn format_key_notation(key: &Key) -> String {
    let mut modifiers = String::new();
    let mut current = key;
    loop {
        match current {
            Key::Ctrl(inner) => {
                modifiers.push_str("C-");
                current = inner.as_ref();
            }
            Key::Alt(inner) => {
                modifiers.push_str("M-");
                current = inner.as_ref();
            }
            Key::Shift(inner) => {
                modifiers.push_str("S-");
                current = inner.as_ref();
            }
            _ => break,
        }
    }

    let (base, literal) = match current {
        Key::Char(' ') => ("Space".to_string(), false),
        Key::Char('<') => ("lt".to_string(), false),
        Key::Char('\n') | Key::Char('\r') => ("CR".to_string(), false),
        Key::Char('\t') => ("Tab".to_string(), false),
        Key::Char(ch) => (ch.to_string(), true),
        Key::Space => ("Space".to_string(), false),
        Key::Tab => ("Tab".to_string(), false),
        Key::Enter => ("CR".to_string(), false),
        Key::Esc => ("Esc".to_string(), false),
        Key::Backspace => ("BS".to_string(), false),
        Key::Delete => ("Del".to_string(), false),
        Key::Insert => ("Insert".to_string(), false),
        Key::Home => ("Home".to_string(), false),
        Key::End => ("End".to_string(), false),
        Key::PageUp => ("PageUp".to_string(), false),
        Key::PageDown => ("PageDown".to_string(), false),
        Key::Up => ("Up".to_string(), false),
        Key::Down => ("Down".to_string(), false),
        Key::Left => ("Left".to_string(), false),
        Key::Right => ("Right".to_string(), false),
        Key::F(number) => (format!("F{number}"), false),
        Key::Ctrl(_) | Key::Alt(_) | Key::Shift(_) => {
            unreachable!("modifiers are consumed above")
        }
    };

    if modifiers.is_empty() {
        if literal {
            base
        } else {
            format!("<{base}>")
        }
    } else {
        format!("<{modifiers}{base}>")
    }
}

/// A key sequence in Lugide key notation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct KeySequence(String);

impl KeySequence {
    /// Construct a key sequence from key notation.
    pub fn new(specification: impl Into<String>) -> Self {
        Self(specification.into())
    }

    /// Borrow the key-notation string.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// True if the sequence has no keys.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Validate that the sequence is non-empty and uses well-formed key notation.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.0.is_empty() {
            return Err(ConfigError::InvalidKeyNotation {
                value: self.0.clone(),
                reason: "key sequence must not be empty".to_string(),
            });
        }
        if let Some(reason) = key_notation_error(&self.0) {
            return Err(ConfigError::InvalidKeyNotation {
                value: self.0.clone(),
                reason,
            });
        }
        Ok(())
    }
}

impl From<&str> for KeySequence {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl From<String> for KeySequence {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<Key> for KeySequence {
    fn from(key: Key) -> Self {
        Self(key.to_notation())
    }
}

impl fmt::Display for KeySequence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// High-level mapping action.
///
/// Actions map to key-notation right-hand sides; see [`Action::to_notation`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Save the current buffer.
    Write,
    /// Quit the editor.
    Quit,
    /// Quit without saving.
    ForceQuit,
    /// Save and quit.
    WriteQuit,
    /// Save and force-quit.
    ForceWriteQuit,
    /// Open a terminal.
    OpenTerminal,
    /// Rebuild extensions.
    Rebuild,
    /// Open help.
    Help,
    /// Open the native file fuzzy finder.
    FindFiles,
    /// Open the native buffer fuzzy finder.
    FindBuffers,
    /// Open the native recent-files fuzzy finder.
    FindRecent,
    /// Open the native directories fuzzy finder.
    FindDirectories,
    /// Open the live grep fuzzy finder.
    FindGrep,
    /// Open the git-repository files fuzzy finder.
    FindGitFiles,
    /// Open the commands fuzzy finder.
    FindCommands,
    /// Open an editable directory buffer for the current directory.
    OpenDirectory,
    /// Show message history.
    Messages,
    /// Run an Ex command (a leading `:` is supplied automatically).
    Command(String),
    /// Emit an arbitrary key sequence.
    Keys(KeySequence),
}

impl Action {
    /// Construct an Ex command action.
    pub fn command(command: impl Into<String>) -> Self {
        Action::Command(command.into())
    }

    /// Construct an arbitrary key-sequence action.
    pub fn keys(keys: impl Into<KeySequence>) -> Self {
        Action::Keys(keys.into())
    }

    /// Map this action to its key-notation right-hand side.
    pub fn to_notation(&self) -> String {
        match self {
            Action::Write => ":w<CR>".to_string(),
            Action::Quit => ":q<CR>".to_string(),
            Action::ForceQuit => ":q!<CR>".to_string(),
            Action::WriteQuit => ":wq<CR>".to_string(),
            Action::ForceWriteQuit => ":wq!<CR>".to_string(),
            Action::OpenTerminal => ":terminal<CR>".to_string(),
            Action::Rebuild => ":LugideRebuild<CR>".to_string(),
            Action::Help => ":help<CR>".to_string(),
            Action::FindFiles => ":FindFiles<CR>".to_string(),
            Action::FindBuffers => ":FindBuffers<CR>".to_string(),
            Action::FindRecent => ":FindRecent<CR>".to_string(),
            Action::FindDirectories => ":FindDirectories<CR>".to_string(),
            Action::FindGrep => ":FindGrep<CR>".to_string(),
            Action::FindGitFiles => ":FindGitFiles<CR>".to_string(),
            Action::FindCommands => ":FindCommands<CR>".to_string(),
            Action::OpenDirectory => ":Directory<CR>".to_string(),
            Action::Messages => ":Messages<CR>".to_string(),
            Action::Command(command) => format!(":<C-u>{command}<CR>"),
            Action::Keys(sequence) => sequence.as_str().to_string(),
        }
    }
}

/// Error returned while building or validating a configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigError {
    /// Invalid value for an editor option.
    InvalidOptionValue {
        /// Canonical option name.
        option: String,
        /// Rendered invalid value.
        value: String,
        /// Explanation of the constraint.
        reason: String,
    },
    /// Invalid key notation.
    InvalidKeyNotation {
        /// Offending key-notation text.
        value: String,
        /// Explanation of the syntax problem.
        reason: String,
    },
    /// Invalid mapping definition.
    InvalidMapping {
        /// Mapping mode.
        mode: String,
        /// Left-hand side key notation.
        lhs: String,
        /// Explanation of the problem.
        reason: String,
    },
    /// Invalid leader key.
    InvalidLeader {
        /// Offending leader notation.
        value: String,
        /// Explanation of the problem.
        reason: String,
    },
    /// Invalid statusline configuration.
    InvalidStatusline(String),
    /// Invalid native UI configuration.
    InvalidUi(String),
    /// Failed to write the snapshot to stdout.
    Output(String),
    /// Multiple configuration errors collected together.
    Multiple(Vec<ConfigError>),
}

impl ConfigError {
    /// Construct an invalid option value error.
    pub fn invalid_option(
        option: impl Into<String>,
        value: impl Into<String>,
        reason: impl Into<String>,
    ) -> Self {
        ConfigError::InvalidOptionValue {
            option: option.into(),
            value: value.into(),
            reason: reason.into(),
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::InvalidOptionValue {
                option,
                value,
                reason,
            } => write!(
                formatter,
                "invalid value '{value}' for option '{option}': {reason}"
            ),
            ConfigError::InvalidKeyNotation { value, reason } => {
                write!(formatter, "invalid key notation '{value}': {reason}")
            }
            ConfigError::InvalidMapping { mode, lhs, reason } => {
                write!(formatter, "invalid {mode} mapping '{lhs}': {reason}")
            }
            ConfigError::InvalidLeader { value, reason } => {
                write!(formatter, "invalid leader '{value}': {reason}")
            }
            ConfigError::InvalidStatusline(reason) => {
                write!(formatter, "invalid statusline configuration: {reason}")
            }
            ConfigError::InvalidUi(reason) => {
                write!(formatter, "invalid native UI configuration: {reason}")
            }
            ConfigError::Output(message) => {
                write!(
                    formatter,
                    "failed to write configuration snapshot: {message}"
                )
            }
            ConfigError::Multiple(errors) => {
                let joined = errors
                    .iter()
                    .map(|error| error.to_string())
                    .collect::<Vec<_>>()
                    .join("; ");
                formatter.write_str(&joined)
            }
        }
    }
}

impl std::error::Error for ConfigError {}

fn is_modifier_prefix(input: &str, prefix: &str) -> Option<usize> {
    let head = input.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        Some(prefix.len())
    } else {
        None
    }
}

fn strip_modifier_prefix(input: &str) -> Option<&str> {
    const PREFIXES: [&str; 8] = ["ctrl-", "shift-", "alt-", "meta-", "c-", "s-", "a-", "m-"];
    for prefix in PREFIXES {
        if let Some(length) = is_modifier_prefix(input, prefix) {
            return input.get(length..);
        }
    }
    None
}

fn validate_angle_key(inner: &str) -> Result<(), String> {
    if inner.is_empty() {
        return Err("empty key name in '<>'".to_string());
    }
    let mut rest = inner;
    while let Some(next) = strip_modifier_prefix(rest) {
        rest = next;
    }
    if rest.is_empty() {
        return Err(format!("missing key name in '<{inner}>'"));
    }
    let lower = rest.to_ascii_lowercase();
    let special = matches!(
        lower.as_str(),
        "esc"
            | "escape"
            | "cr"
            | "enter"
            | "return"
            | "space"
            | "tab"
            | "bs"
            | "backspace"
            | "del"
            | "delete"
            | "left"
            | "right"
            | "up"
            | "down"
            | "home"
            | "end"
            | "pageup"
            | "pgup"
            | "pagedown"
            | "pgdown"
            | "pgdn"
            | "insert"
            | "ins"
            | "lt"
            | "bar"
            | "leader"
    );
    if special {
        return Ok(());
    }
    if let Some(digits) = lower.strip_prefix('f') {
        if let Ok(number) = digits.parse::<u8>() {
            if (1..=12).contains(&number) {
                return Ok(());
            }
        }
    }
    let mut chars = rest.chars();
    if chars.next().is_some() && chars.next().is_none() {
        return Ok(());
    }
    Err(format!("unknown key name '{rest}'"))
}

fn key_notation_error(specification: &str) -> Option<String> {
    let mut rest = specification;
    while let Some(ch) = rest.chars().next() {
        if ch == '<' {
            let after = rest.get(1..).unwrap_or("");
            if let Some((inner, tail)) = after.split_once('>') {
                if let Err(reason) = validate_angle_key(inner) {
                    return Some(reason);
                }
                rest = tail;
            } else {
                rest = after;
            }
        } else {
            rest = rest.get(ch.len_utf8()..).unwrap_or("");
        }
    }
    None
}

/// Builder for the 20 global editor options.
///
/// All setters are chainable. Defaults match Lugide's built-in defaults.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionsBuilder {
    number: bool,
    relativenumber: bool,
    ignorecase: bool,
    smartcase: bool,
    hlsearch: bool,
    wrapscan: bool,
    wrap: bool,
    tabstop: usize,
    shiftwidth: usize,
    expandtab: bool,
    autoindent: bool,
    scrolloff: usize,
    sidescrolloff: usize,
    jumpstep: usize,
    showmode: bool,
    ruler: bool,
    syntax: bool,
    foldenable: bool,
    showmatch: bool,
    keyhint: bool,
}

impl Default for OptionsBuilder {
    fn default() -> Self {
        Self {
            number: true,
            relativenumber: true,
            ignorecase: true,
            smartcase: true,
            hlsearch: true,
            wrapscan: true,
            wrap: true,
            tabstop: 4,
            shiftwidth: 4,
            expandtab: true,
            autoindent: true,
            scrolloff: 5,
            sidescrolloff: 2,
            jumpstep: 5,
            showmode: true,
            ruler: true,
            syntax: true,
            foldenable: true,
            showmatch: true,
            keyhint: true,
        }
    }
}

impl OptionsBuilder {
    /// Set `number`.
    pub fn number(&mut self, value: bool) -> &mut Self {
        self.number = value;
        self
    }

    /// Set `relativenumber`.
    pub fn relativenumber(&mut self, value: bool) -> &mut Self {
        self.relativenumber = value;
        self
    }

    /// Set `ignorecase`.
    pub fn ignorecase(&mut self, value: bool) -> &mut Self {
        self.ignorecase = value;
        self
    }

    /// Set `smartcase`.
    pub fn smartcase(&mut self, value: bool) -> &mut Self {
        self.smartcase = value;
        self
    }

    /// Set `hlsearch`.
    pub fn hlsearch(&mut self, value: bool) -> &mut Self {
        self.hlsearch = value;
        self
    }

    /// Set `wrapscan`.
    pub fn wrapscan(&mut self, value: bool) -> &mut Self {
        self.wrapscan = value;
        self
    }

    /// Set `wrap`.
    pub fn wrap(&mut self, value: bool) -> &mut Self {
        self.wrap = value;
        self
    }

    /// Set `tabstop` (must be at least 1).
    pub fn tabstop(&mut self, value: usize) -> &mut Self {
        self.tabstop = value;
        self
    }

    /// Set `shiftwidth`.
    pub fn shiftwidth(&mut self, value: usize) -> &mut Self {
        self.shiftwidth = value;
        self
    }

    /// Set `expandtab`.
    pub fn expandtab(&mut self, value: bool) -> &mut Self {
        self.expandtab = value;
        self
    }

    /// Set `autoindent`.
    pub fn autoindent(&mut self, value: bool) -> &mut Self {
        self.autoindent = value;
        self
    }

    /// Set `scrolloff`.
    pub fn scrolloff(&mut self, value: usize) -> &mut Self {
        self.scrolloff = value;
        self
    }

    /// Set horizontal scroll margin (`sidescrolloff`).
    pub fn sidescrolloff(&mut self, value: usize) -> &mut Self {
        self.sidescrolloff = value;
        self
    }

    /// Set jump movement step (`jumpstep`).
    pub fn jumpstep(&mut self, value: usize) -> &mut Self {
        self.jumpstep = value;
        self
    }

    /// Set `showmode`.
    pub fn showmode(&mut self, value: bool) -> &mut Self {
        self.showmode = value;
        self
    }

    /// Set `ruler`.
    pub fn ruler(&mut self, value: bool) -> &mut Self {
        self.ruler = value;
        self
    }

    /// Set `syntax` (Tree-sitter syntax highlighting).
    pub fn syntax(&mut self, value: bool) -> &mut Self {
        self.syntax = value;
        self
    }

    /// Set `foldenable` (syntax-based folding).
    pub fn foldenable(&mut self, value: bool) -> &mut Self {
        self.foldenable = value;
        self
    }

    /// Set `showmatch` (matching bracket highlight).
    pub fn showmatch(&mut self, value: bool) -> &mut Self {
        self.showmatch = value;
        self
    }

    /// Set `keyhint` (which-key style mapping hints).
    pub fn keyhint(&mut self, value: bool) -> &mut Self {
        self.keyhint = value;
        self
    }

    fn validate(&self) -> Result<(), ConfigError> {
        if self.tabstop == 0 {
            return Err(ConfigError::invalid_option(
                "tabstop",
                "0",
                "tabstop must be at least 1",
            ));
        }
        Ok(())
    }

    fn write_json(&self, output: &mut String) {
        output.push('{');
        let mut first = true;
        push_json_key(output, &mut first, "number");
        output.push_str(bool_text(self.number));
        push_json_key(output, &mut first, "relativenumber");
        output.push_str(bool_text(self.relativenumber));
        push_json_key(output, &mut first, "ignorecase");
        output.push_str(bool_text(self.ignorecase));
        push_json_key(output, &mut first, "smartcase");
        output.push_str(bool_text(self.smartcase));
        push_json_key(output, &mut first, "hlsearch");
        output.push_str(bool_text(self.hlsearch));
        push_json_key(output, &mut first, "wrapscan");
        output.push_str(bool_text(self.wrapscan));
        push_json_key(output, &mut first, "wrap");
        output.push_str(bool_text(self.wrap));
        push_json_key(output, &mut first, "tabstop");
        output.push_str(&self.tabstop.to_string());
        push_json_key(output, &mut first, "shiftwidth");
        output.push_str(&self.shiftwidth.to_string());
        push_json_key(output, &mut first, "expandtab");
        output.push_str(bool_text(self.expandtab));
        push_json_key(output, &mut first, "autoindent");
        output.push_str(bool_text(self.autoindent));
        push_json_key(output, &mut first, "scrolloff");
        output.push_str(&self.scrolloff.to_string());
        push_json_key(output, &mut first, "sidescrolloff");
        output.push_str(&self.sidescrolloff.to_string());
        push_json_key(output, &mut first, "jumpstep");
        output.push_str(&self.jumpstep.to_string());
        push_json_key(output, &mut first, "showmode");
        output.push_str(bool_text(self.showmode));
        push_json_key(output, &mut first, "ruler");
        output.push_str(bool_text(self.ruler));
        push_json_key(output, &mut first, "syntax");
        output.push_str(bool_text(self.syntax));
        push_json_key(output, &mut first, "foldenable");
        output.push_str(bool_text(self.foldenable));
        push_json_key(output, &mut first, "showmatch");
        output.push_str(bool_text(self.showmatch));
        push_json_key(output, &mut first, "keyhint");
        output.push_str(bool_text(self.keyhint));
        output.push('}');
    }
}

/// Builder for option overrides where only explicitly set values are emitted.
///
/// Used for buffer-local and window-local defaults.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalOptionsBuilder {
    number: Option<bool>,
    relativenumber: Option<bool>,
    ignorecase: Option<bool>,
    smartcase: Option<bool>,
    hlsearch: Option<bool>,
    wrapscan: Option<bool>,
    wrap: Option<bool>,
    tabstop: Option<usize>,
    shiftwidth: Option<usize>,
    expandtab: Option<bool>,
    autoindent: Option<bool>,
    scrolloff: Option<usize>,
    sidescrolloff: Option<usize>,
    jumpstep: Option<usize>,
    showmode: Option<bool>,
    ruler: Option<bool>,
    syntax: Option<bool>,
    foldenable: Option<bool>,
    showmatch: Option<bool>,
    keyhint: Option<bool>,
}

impl LocalOptionsBuilder {
    /// Override `number`.
    pub fn number(&mut self, value: bool) -> &mut Self {
        self.number = Some(value);
        self
    }

    /// Override `relativenumber`.
    pub fn relativenumber(&mut self, value: bool) -> &mut Self {
        self.relativenumber = Some(value);
        self
    }

    /// Override `ignorecase`.
    pub fn ignorecase(&mut self, value: bool) -> &mut Self {
        self.ignorecase = Some(value);
        self
    }

    /// Override `smartcase`.
    pub fn smartcase(&mut self, value: bool) -> &mut Self {
        self.smartcase = Some(value);
        self
    }

    /// Override `hlsearch`.
    pub fn hlsearch(&mut self, value: bool) -> &mut Self {
        self.hlsearch = Some(value);
        self
    }

    /// Override `wrapscan`.
    pub fn wrapscan(&mut self, value: bool) -> &mut Self {
        self.wrapscan = Some(value);
        self
    }

    /// Override `wrap`.
    pub fn wrap(&mut self, value: bool) -> &mut Self {
        self.wrap = Some(value);
        self
    }

    /// Override `tabstop` (must be at least 1).
    pub fn tabstop(&mut self, value: usize) -> &mut Self {
        self.tabstop = Some(value);
        self
    }

    /// Override `shiftwidth`.
    pub fn shiftwidth(&mut self, value: usize) -> &mut Self {
        self.shiftwidth = Some(value);
        self
    }

    /// Override `expandtab`.
    pub fn expandtab(&mut self, value: bool) -> &mut Self {
        self.expandtab = Some(value);
        self
    }

    /// Override `autoindent`.
    pub fn autoindent(&mut self, value: bool) -> &mut Self {
        self.autoindent = Some(value);
        self
    }

    /// Override `scrolloff`.
    pub fn scrolloff(&mut self, value: usize) -> &mut Self {
        self.scrolloff = Some(value);
        self
    }

    /// Override `sidescrolloff`.
    pub fn sidescrolloff(&mut self, value: usize) -> &mut Self {
        self.sidescrolloff = Some(value);
        self
    }

    /// Override `jumpstep`.
    pub fn jumpstep(&mut self, value: usize) -> &mut Self {
        self.jumpstep = Some(value);
        self
    }

    /// Override `showmode`.
    pub fn showmode(&mut self, value: bool) -> &mut Self {
        self.showmode = Some(value);
        self
    }

    /// Override `ruler`.
    pub fn ruler(&mut self, value: bool) -> &mut Self {
        self.ruler = Some(value);
        self
    }

    /// Override `syntax`.
    pub fn syntax(&mut self, value: bool) -> &mut Self {
        self.syntax = Some(value);
        self
    }

    /// Override `foldenable`.
    pub fn foldenable(&mut self, value: bool) -> &mut Self {
        self.foldenable = Some(value);
        self
    }

    /// Override `showmatch`.
    pub fn showmatch(&mut self, value: bool) -> &mut Self {
        self.showmatch = Some(value);
        self
    }

    /// Override `keyhint`.
    pub fn keyhint(&mut self, value: bool) -> &mut Self {
        self.keyhint = Some(value);
        self
    }

    /// True when no overrides were set.
    pub fn is_empty(&self) -> bool {
        self.number.is_none()
            && self.relativenumber.is_none()
            && self.ignorecase.is_none()
            && self.smartcase.is_none()
            && self.hlsearch.is_none()
            && self.wrapscan.is_none()
            && self.wrap.is_none()
            && self.tabstop.is_none()
            && self.shiftwidth.is_none()
            && self.expandtab.is_none()
            && self.autoindent.is_none()
            && self.scrolloff.is_none()
            && self.sidescrolloff.is_none()
            && self.jumpstep.is_none()
            && self.showmode.is_none()
            && self.ruler.is_none()
            && self.syntax.is_none()
            && self.foldenable.is_none()
            && self.showmatch.is_none()
            && self.keyhint.is_none()
    }

    fn validate(&self) -> Result<(), ConfigError> {
        if self.tabstop == Some(0) {
            return Err(ConfigError::invalid_option(
                "tabstop",
                "0",
                "tabstop must be at least 1",
            ));
        }
        Ok(())
    }

    fn write_json(&self, output: &mut String) {
        output.push('{');
        let mut first = true;
        if let Some(value) = self.number {
            push_json_key(output, &mut first, "number");
            output.push_str(bool_text(value));
        }
        if let Some(value) = self.relativenumber {
            push_json_key(output, &mut first, "relativenumber");
            output.push_str(bool_text(value));
        }
        if let Some(value) = self.ignorecase {
            push_json_key(output, &mut first, "ignorecase");
            output.push_str(bool_text(value));
        }
        if let Some(value) = self.smartcase {
            push_json_key(output, &mut first, "smartcase");
            output.push_str(bool_text(value));
        }
        if let Some(value) = self.hlsearch {
            push_json_key(output, &mut first, "hlsearch");
            output.push_str(bool_text(value));
        }
        if let Some(value) = self.wrapscan {
            push_json_key(output, &mut first, "wrapscan");
            output.push_str(bool_text(value));
        }
        if let Some(value) = self.wrap {
            push_json_key(output, &mut first, "wrap");
            output.push_str(bool_text(value));
        }
        if let Some(value) = self.tabstop {
            push_json_key(output, &mut first, "tabstop");
            output.push_str(&value.to_string());
        }
        if let Some(value) = self.shiftwidth {
            push_json_key(output, &mut first, "shiftwidth");
            output.push_str(&value.to_string());
        }
        if let Some(value) = self.expandtab {
            push_json_key(output, &mut first, "expandtab");
            output.push_str(bool_text(value));
        }
        if let Some(value) = self.autoindent {
            push_json_key(output, &mut first, "autoindent");
            output.push_str(bool_text(value));
        }
        if let Some(value) = self.scrolloff {
            push_json_key(output, &mut first, "scrolloff");
            output.push_str(&value.to_string());
        }
        if let Some(value) = self.sidescrolloff {
            push_json_key(output, &mut first, "sidescrolloff");
            output.push_str(&value.to_string());
        }
        if let Some(value) = self.jumpstep {
            push_json_key(output, &mut first, "jumpstep");
            output.push_str(&value.to_string());
        }
        if let Some(value) = self.showmode {
            push_json_key(output, &mut first, "showmode");
            output.push_str(bool_text(value));
        }
        if let Some(value) = self.ruler {
            push_json_key(output, &mut first, "ruler");
            output.push_str(bool_text(value));
        }
        if let Some(value) = self.syntax {
            push_json_key(output, &mut first, "syntax");
            output.push_str(bool_text(value));
        }
        if let Some(value) = self.foldenable {
            push_json_key(output, &mut first, "foldenable");
            output.push_str(bool_text(value));
        }
        if let Some(value) = self.showmatch {
            push_json_key(output, &mut first, "showmatch");
            output.push_str(bool_text(value));
        }
        if let Some(value) = self.keyhint {
            push_json_key(output, &mut first, "keyhint");
            output.push_str(bool_text(value));
        }
        output.push('}');
    }
}

#[derive(Clone, Debug)]
struct MappingEntry {
    mode: Mode,
    lhs: String,
    rhs: String,
    recursive: bool,
}

/// Section of the statusline a component is rendered in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StatuslineSection {
    Left,
    Center,
    Right,
}

impl StatuslineSection {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
        }
    }
}

/// Display conditions for a statusline component. All set conditions must hold.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatuslineCondition {
    modes: Vec<Mode>,
    buffer_kinds: Vec<String>,
    only_if_modified: bool,
    only_if_readonly: bool,
    only_if_search_active: bool,
    only_if_selection: bool,
}

impl StatuslineCondition {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn mode(&mut self, mode: Mode) -> &mut Self {
        if !self.modes.contains(&mode) {
            self.modes.push(mode);
        }
        self
    }

    pub fn buffer_kind(&mut self, kind: impl Into<String>) -> &mut Self {
        let kind = kind.into();
        if !self.buffer_kinds.contains(&kind) {
            self.buffer_kinds.push(kind);
        }
        self
    }

    pub fn only_if_modified(&mut self) -> &mut Self {
        self.only_if_modified = true;
        self
    }

    pub fn only_if_readonly(&mut self) -> &mut Self {
        self.only_if_readonly = true;
        self
    }

    pub fn only_if_search_active(&mut self) -> &mut Self {
        self.only_if_search_active = true;
        self
    }

    pub fn only_if_selection(&mut self) -> &mut Self {
        self.only_if_selection = true;
        self
    }

    fn write_json(&self, output: &mut String) {
        output.push_str("{\"modes\":[");
        for (index, mode) in self.modes.iter().enumerate() {
            if index > 0 {
                output.push(',');
            }
            push_json_string(output, mode.as_str());
        }
        output.push_str("],\"buffer_kinds\":[");
        for (index, kind) in self.buffer_kinds.iter().enumerate() {
            if index > 0 {
                output.push(',');
            }
            push_json_string(output, kind);
        }
        output.push_str("],\"only_if_modified\":");
        output.push_str(bool_text(self.only_if_modified));
        output.push_str(",\"only_if_readonly\":");
        output.push_str(bool_text(self.only_if_readonly));
        output.push_str(",\"only_if_search_active\":");
        output.push_str(bool_text(self.only_if_search_active));
        output.push_str(",\"only_if_selection\":");
        output.push_str(bool_text(self.only_if_selection));
        output.push('}');
    }
}

/// One statusline component override or custom literal component.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatuslineComponent {
    id: String,
    enabled: bool,
    section: StatuslineSection,
    icon: Option<String>,
    condition: StatuslineCondition,
    custom_text: Option<String>,
}

impl StatuslineComponent {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            enabled: true,
            section: StatuslineSection::Left,
            icon: None,
            condition: StatuslineCondition::default(),
            custom_text: None,
        }
    }

    pub fn enabled(mut self, value: bool) -> Self {
        self.enabled = value;
        self
    }

    pub fn section(mut self, section: StatuslineSection) -> Self {
        self.section = section;
        self
    }

    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn condition(mut self, condition: StatuslineCondition) -> Self {
        self.condition = condition;
        self
    }

    pub fn custom_text(mut self, text: impl Into<String>) -> Self {
        self.custom_text = Some(text.into());
        self
    }

    fn write_json(&self, output: &mut String) {
        output.push_str("{\"id\":");
        push_json_string(output, &self.id);
        output.push_str(",\"enabled\":");
        output.push_str(bool_text(self.enabled));
        output.push_str(",\"section\":");
        push_json_string(output, self.section.as_str());
        output.push_str(",\"icon\":");
        match &self.icon {
            Some(icon) => push_json_string(output, icon),
            None => output.push_str("null"),
        }
        output.push_str(",\"condition\":");
        self.condition.write_json(output);
        output.push_str(",\"custom_text\":");
        match &self.custom_text {
            Some(text) => push_json_string(output, text),
            None => output.push_str("null"),
        }
        output.push('}');
    }
}

/// Builder for statusline appearance, layout and components.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatuslineBuilder {
    enabled: bool,
    component_separator: String,
    section_gap: String,
    accent: String,
    muted: String,
    mode_colors: bool,
    inactive_dim: bool,
    components: Vec<StatuslineComponent>,
}

impl Default for StatuslineBuilder {
    fn default() -> Self {
        Self {
            enabled: true,
            component_separator: " │ ".to_string(),
            section_gap: "  ".to_string(),
            accent: "cyan".to_string(),
            muted: "darkgray".to_string(),
            mode_colors: true,
            inactive_dim: true,
            components: default_statusline_components(),
        }
    }
}

fn default_statusline_components() -> Vec<StatuslineComponent> {
    use StatuslineSection::{Center, Left, Right};
    let mut components = vec![
        StatuslineComponent::new("mode").section(Left),
        StatuslineComponent::new("filename").section(Left),
        StatuslineComponent::new("path").section(Left),
        StatuslineComponent::new("modified").section(Left),
        StatuslineComponent::new("readonly").section(Left),
        StatuslineComponent::new("directory").section(Left),
        StatuslineComponent::new("terminal").section(Left),
        StatuslineComponent::new("search").section(Center),
        StatuslineComponent::new("selection").section(Center),
        StatuslineComponent::new("filetype").section(Right),
        StatuslineComponent::new("position").section(Right),
        StatuslineComponent::new("progress").section(Right),
        StatuslineComponent::new("encoding").section(Right),
        StatuslineComponent::new("line_ending").section(Right),
    ];
    for component in &mut components {
        match component.id.as_str() {
            "modified" => component.condition.only_if_modified = true,
            "readonly" => component.condition.only_if_readonly = true,
            "directory" => component
                .condition
                .buffer_kinds
                .push("directory".to_string()),
            "terminal" => component
                .condition
                .buffer_kinds
                .push("terminal".to_string()),
            "search" => component.condition.only_if_search_active = true,
            "selection" => component.condition.only_if_selection = true,
            _ => {}
        }
    }
    components
}

impl StatuslineBuilder {
    pub fn enabled(&mut self, enabled: bool) -> &mut Self {
        self.enabled = enabled;
        self
    }

    pub fn separator(&mut self, separator: impl Into<String>) -> &mut Self {
        self.component_separator = separator.into();
        self
    }

    pub fn section_gap(&mut self, gap: impl Into<String>) -> &mut Self {
        self.section_gap = gap.into();
        self
    }

    pub fn accent(&mut self, color: impl Into<String>) -> &mut Self {
        self.accent = color.into();
        self
    }

    pub fn muted(&mut self, color: impl Into<String>) -> &mut Self {
        self.muted = color.into();
        self
    }

    pub fn mode_colors(&mut self, enabled: bool) -> &mut Self {
        self.mode_colors = enabled;
        self
    }

    pub fn inactive_dim(&mut self, enabled: bool) -> &mut Self {
        self.inactive_dim = enabled;
        self
    }

    /// Add or replace a component by id.
    pub fn component(&mut self, component: StatuslineComponent) -> &mut Self {
        if let Some(existing) = self
            .components
            .iter_mut()
            .find(|existing| existing.id == component.id)
        {
            *existing = component;
        } else {
            self.components.push(component);
        }
        self
    }

    pub fn remove_component(&mut self, id: &str) -> &mut Self {
        self.components.retain(|component| component.id != id);
        self
    }

    pub fn disable(&mut self, id: &str) -> &mut Self {
        if let Some(component) = self.components.iter_mut().find(|c| c.id == id) {
            component.enabled = false;
        }
        self
    }

    pub fn enable(&mut self, id: &str) -> &mut Self {
        if let Some(component) = self.components.iter_mut().find(|c| c.id == id) {
            component.enabled = true;
        }
        self
    }

    /// Reorder components: listed ids first in the given order, remaining keep
    /// their relative order.
    pub fn order(&mut self, ids: &[&str]) -> &mut Self {
        let mut ordered = Vec::with_capacity(self.components.len());
        for id in ids {
            if let Some(component) = self.components.iter().find(|c| c.id == *id) {
                if !ordered
                    .iter()
                    .any(|c: &StatuslineComponent| c.id == component.id)
                {
                    ordered.push(component.clone());
                }
            }
        }
        for component in &self.components {
            if !ordered.iter().any(|c| c.id == component.id) {
                ordered.push(component.clone());
            }
        }
        self.components = ordered;
        self
    }

    pub fn add_custom(
        &mut self,
        id: impl Into<String>,
        text: impl Into<String>,
        section: StatuslineSection,
    ) -> &mut Self {
        self.component(
            StatuslineComponent::new(id)
                .section(section)
                .custom_text(text),
        )
    }

    fn validate(&self) -> Result<(), String> {
        if !valid_statusline_color(&self.accent) {
            return Err(format!("invalid accent color '{}'", self.accent));
        }
        if !valid_statusline_color(&self.muted) {
            return Err(format!("invalid muted color '{}'", self.muted));
        }
        if self.component_separator.chars().count() > 16 {
            return Err("separator is too long (max 16 characters)".to_string());
        }
        if self.section_gap.chars().count() > 32 {
            return Err("section_gap is too long (max 32 characters)".to_string());
        }
        let mut seen = std::collections::HashSet::new();
        for component in &self.components {
            if component.id.trim().is_empty() {
                return Err("component id must not be empty".to_string());
            }
            if !seen.insert(component.id.as_str()) {
                return Err(format!("duplicate component id '{}'", component.id));
            }
            if !is_builtin_statusline_component(&component.id) && component.custom_text.is_none() {
                return Err(format!(
                    "component '{}' is not built in and has no custom_text",
                    component.id
                ));
            }
            for kind in &component.condition.buffer_kinds {
                if !matches!(kind.as_str(), "file" | "unnamed" | "directory" | "terminal") {
                    return Err(format!(
                        "component '{}': invalid buffer kind condition '{kind}'",
                        component.id
                    ));
                }
            }
        }
        Ok(())
    }

    fn write_json(&self, output: &mut String) {
        output.push_str("{\"enabled\":");
        output.push_str(bool_text(self.enabled));
        output.push_str(",\"component_separator\":");
        push_json_string(output, &self.component_separator);
        output.push_str(",\"section_gap\":");
        push_json_string(output, &self.section_gap);
        output.push_str(",\"theme\":{\"accent\":");
        push_json_string(output, &self.accent);
        output.push_str(",\"muted\":");
        push_json_string(output, &self.muted);
        output.push_str(",\"mode_colors\":");
        output.push_str(bool_text(self.mode_colors));
        output.push_str(",\"inactive_dim\":");
        output.push_str(bool_text(self.inactive_dim));
        output.push_str("},\"components\":[");
        for (index, component) in self.components.iter().enumerate() {
            if index > 0 {
                output.push(',');
            }
            component.write_json(output);
        }
        output.push_str("]}");
    }
}

fn is_builtin_statusline_component(id: &str) -> bool {
    matches!(
        id,
        "mode"
            | "filename"
            | "path"
            | "modified"
            | "readonly"
            | "directory"
            | "terminal"
            | "search"
            | "selection"
            | "filetype"
            | "position"
            | "progress"
            | "encoding"
            | "line_ending"
    )
}

fn valid_statusline_color(value: &str) -> bool {
    let normalized = value.trim().to_ascii_lowercase();
    if let Some(hex) = normalized.strip_prefix('#') {
        return hex.len() == 6 && hex.chars().all(|ch| ch.is_ascii_hexdigit());
    }
    matches!(
        normalized.as_str(),
        "reset"
            | "default"
            | "black"
            | "red"
            | "green"
            | "yellow"
            | "blue"
            | "magenta"
            | "cyan"
            | "gray"
            | "grey"
            | "darkgray"
            | "dark gray"
            | "lightred"
            | "lightgreen"
            | "lightyellow"
            | "lightblue"
            | "lightmagenta"
            | "lightcyan"
            | "white"
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyHintsUiBuilder {
    enabled: bool,
    transparent: bool,
    border: String,
    border_color: String,
    key_color: String,
    desc_color: String,
    group_color: String,
    background: Option<String>,
    max_height: usize,
}

impl Default for KeyHintsUiBuilder {
    fn default() -> Self {
        Self {
            enabled: true,
            transparent: true,
            border: "rounded".to_string(),
            border_color: "lightcyan".to_string(),
            key_color: "yellow".to_string(),
            desc_color: "reset".to_string(),
            group_color: "magenta".to_string(),
            background: None,
            max_height: 16,
        }
    }
}

impl KeyHintsUiBuilder {
    pub fn enabled(&mut self, value: bool) -> &mut Self {
        self.enabled = value;
        self
    }

    pub fn transparent(&mut self, value: bool) -> &mut Self {
        self.transparent = value;
        self
    }

    pub fn border(&mut self, value: impl Into<String>) -> &mut Self {
        self.border = value.into();
        self
    }

    pub fn border_color(&mut self, value: impl Into<String>) -> &mut Self {
        self.border_color = value.into();
        self
    }

    pub fn key_color(&mut self, value: impl Into<String>) -> &mut Self {
        self.key_color = value.into();
        self
    }

    pub fn desc_color(&mut self, value: impl Into<String>) -> &mut Self {
        self.desc_color = value.into();
        self
    }

    pub fn group_color(&mut self, value: impl Into<String>) -> &mut Self {
        self.group_color = value.into();
        self
    }

    pub fn background(&mut self, value: impl Into<String>) -> &mut Self {
        self.background = Some(value.into());
        self
    }

    pub fn max_height(&mut self, value: usize) -> &mut Self {
        self.max_height = value;
        self
    }

    fn validate(&self) -> Result<(), String> {
        validate_ui_border("key hints", &self.border)?;
        validate_ui_color("key hints border_color", &self.border_color)?;
        validate_ui_color("key hints key_color", &self.key_color)?;
        validate_ui_color("key hints desc_color", &self.desc_color)?;
        validate_ui_color("key hints group_color", &self.group_color)?;
        validate_ui_color_opt("key hints background", &self.background)?;
        if !(3..=40).contains(&self.max_height) {
            return Err("key hints max_height must be between 3 and 40".into());
        }
        Ok(())
    }

    fn write_json(&self, output: &mut String) {
        output.push_str("{\"enabled\":");
        output.push_str(bool_text(self.enabled));
        output.push_str(",\"transparent\":");
        output.push_str(bool_text(self.transparent));
        output.push_str(",\"border\":");
        push_json_string(output, &self.border);
        output.push_str(",\"border_color\":");
        push_json_string(output, &self.border_color);
        output.push_str(",\"key_color\":");
        push_json_string(output, &self.key_color);
        output.push_str(",\"desc_color\":");
        push_json_string(output, &self.desc_color);
        output.push_str(",\"group_color\":");
        push_json_string(output, &self.group_color);
        output.push_str(",\"background\":");
        push_json_option(output, &self.background);
        output.push_str(",\"max_height\":");
        output.push_str(&self.max_height.to_string());
        output.push('}');
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CmdlineUiBuilder {
    enabled: bool,
    position: String,
    width_percent: u8,
    min_width: u16,
    max_width: u16,
    border: String,
    border_color: String,
    title_color: String,
    background: Option<String>,
    show_completion: bool,
    completion_rows: usize,
}

impl Default for CmdlineUiBuilder {
    fn default() -> Self {
        Self {
            enabled: true,
            position: "top".to_string(),
            width_percent: 80,
            min_width: 24,
            max_width: 120,
            border: "rounded".to_string(),
            border_color: "lightcyan".to_string(),
            title_color: "yellow".to_string(),
            background: None,
            show_completion: true,
            completion_rows: 6,
        }
    }
}

impl CmdlineUiBuilder {
    pub fn enabled(&mut self, value: bool) -> &mut Self {
        self.enabled = value;
        self
    }

    pub fn position(&mut self, value: impl Into<String>) -> &mut Self {
        self.position = value.into();
        self
    }

    pub fn width_percent(&mut self, value: u8) -> &mut Self {
        self.width_percent = value;
        self
    }

    pub fn min_width(&mut self, value: u16) -> &mut Self {
        self.min_width = value;
        self
    }

    pub fn max_width(&mut self, value: u16) -> &mut Self {
        self.max_width = value;
        self
    }

    pub fn border(&mut self, value: impl Into<String>) -> &mut Self {
        self.border = value.into();
        self
    }

    pub fn border_color(&mut self, value: impl Into<String>) -> &mut Self {
        self.border_color = value.into();
        self
    }

    pub fn title_color(&mut self, value: impl Into<String>) -> &mut Self {
        self.title_color = value.into();
        self
    }

    pub fn background(&mut self, value: impl Into<String>) -> &mut Self {
        self.background = Some(value.into());
        self
    }

    pub fn show_completion(&mut self, value: bool) -> &mut Self {
        self.show_completion = value;
        self
    }

    pub fn completion_rows(&mut self, value: usize) -> &mut Self {
        self.completion_rows = value;
        self
    }

    fn validate(&self) -> Result<(), String> {
        validate_ui_position("command-line", &self.position)?;
        validate_ui_percent("command-line width_percent", self.width_percent)?;
        validate_ui_border("command-line", &self.border)?;
        validate_ui_color("command-line border_color", &self.border_color)?;
        validate_ui_color("command-line title_color", &self.title_color)?;
        validate_ui_color_opt("command-line background", &self.background)?;
        if self.min_width < 8 || self.max_width < self.min_width {
            return Err("command-line min_width/max_width are invalid".into());
        }
        if !(1..=20).contains(&self.completion_rows) {
            return Err("command-line completion_rows must be between 1 and 20".into());
        }
        Ok(())
    }

    fn write_json(&self, output: &mut String) {
        output.push_str("{\"enabled\":");
        output.push_str(bool_text(self.enabled));
        output.push_str(",\"position\":");
        push_json_string(output, &self.position);
        output.push_str(",\"width_percent\":");
        output.push_str(&self.width_percent.to_string());
        output.push_str(",\"min_width\":");
        output.push_str(&self.min_width.to_string());
        output.push_str(",\"max_width\":");
        output.push_str(&self.max_width.to_string());
        output.push_str(",\"border\":");
        push_json_string(output, &self.border);
        output.push_str(",\"border_color\":");
        push_json_string(output, &self.border_color);
        output.push_str(",\"title_color\":");
        push_json_string(output, &self.title_color);
        output.push_str(",\"background\":");
        push_json_option(output, &self.background);
        output.push_str(",\"show_completion\":");
        output.push_str(bool_text(self.show_completion));
        output.push_str(",\"completion_rows\":");
        output.push_str(&self.completion_rows.to_string());
        output.push('}');
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchUiBuilder {
    enabled: bool,
    position: String,
    width_percent: u8,
    min_width: u16,
    max_width: u16,
    border: String,
    border_color: String,
    title_color: String,
    background: Option<String>,
    show_count: bool,
    incremental: bool,
}

impl Default for SearchUiBuilder {
    fn default() -> Self {
        Self {
            enabled: true,
            position: "top".to_string(),
            width_percent: 80,
            min_width: 24,
            max_width: 120,
            border: "rounded".to_string(),
            border_color: "lightcyan".to_string(),
            title_color: "yellow".to_string(),
            background: None,
            show_count: true,
            incremental: true,
        }
    }
}

impl SearchUiBuilder {
    pub fn enabled(&mut self, value: bool) -> &mut Self {
        self.enabled = value;
        self
    }

    pub fn position(&mut self, value: impl Into<String>) -> &mut Self {
        self.position = value.into();
        self
    }

    pub fn width_percent(&mut self, value: u8) -> &mut Self {
        self.width_percent = value;
        self
    }

    pub fn min_width(&mut self, value: u16) -> &mut Self {
        self.min_width = value;
        self
    }

    pub fn max_width(&mut self, value: u16) -> &mut Self {
        self.max_width = value;
        self
    }

    pub fn border(&mut self, value: impl Into<String>) -> &mut Self {
        self.border = value.into();
        self
    }

    pub fn border_color(&mut self, value: impl Into<String>) -> &mut Self {
        self.border_color = value.into();
        self
    }

    pub fn title_color(&mut self, value: impl Into<String>) -> &mut Self {
        self.title_color = value.into();
        self
    }

    pub fn background(&mut self, value: impl Into<String>) -> &mut Self {
        self.background = Some(value.into());
        self
    }

    pub fn show_count(&mut self, value: bool) -> &mut Self {
        self.show_count = value;
        self
    }

    pub fn incremental(&mut self, value: bool) -> &mut Self {
        self.incremental = value;
        self
    }

    fn validate(&self) -> Result<(), String> {
        validate_ui_position("search", &self.position)?;
        validate_ui_percent("search width_percent", self.width_percent)?;
        validate_ui_border("search", &self.border)?;
        validate_ui_color("search border_color", &self.border_color)?;
        validate_ui_color("search title_color", &self.title_color)?;
        validate_ui_color_opt("search background", &self.background)?;
        if self.min_width < 8 || self.max_width < self.min_width {
            return Err("search min_width/max_width are invalid".into());
        }
        Ok(())
    }

    fn write_json(&self, output: &mut String) {
        output.push_str("{\"enabled\":");
        output.push_str(bool_text(self.enabled));
        output.push_str(",\"position\":");
        push_json_string(output, &self.position);
        output.push_str(",\"width_percent\":");
        output.push_str(&self.width_percent.to_string());
        output.push_str(",\"min_width\":");
        output.push_str(&self.min_width.to_string());
        output.push_str(",\"max_width\":");
        output.push_str(&self.max_width.to_string());
        output.push_str(",\"border\":");
        push_json_string(output, &self.border);
        output.push_str(",\"border_color\":");
        push_json_string(output, &self.border_color);
        output.push_str(",\"title_color\":");
        push_json_string(output, &self.title_color);
        output.push_str(",\"background\":");
        push_json_option(output, &self.background);
        output.push_str(",\"show_count\":");
        output.push_str(bool_text(self.show_count));
        output.push_str(",\"incremental\":");
        output.push_str(bool_text(self.incremental));
        output.push('}');
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationsUiBuilder {
    enabled: bool,
    position: String,
    max_visible: usize,
    duration_ms: u64,
    error_duration_ms: u64,
    persist_errors: bool,
    dismiss_on_escape: bool,
    spacing: usize,
    width: u16,
    max_width_percent: u8,
    border: String,
    border_color: String,
    info_color: String,
    success_color: String,
    warning_color: String,
    error_color: String,
    background: Option<String>,
}

impl Default for NotificationsUiBuilder {
    fn default() -> Self {
        Self {
            enabled: true,
            position: "top_right".to_string(),
            max_visible: 5,
            duration_ms: 4000,
            error_duration_ms: 8000,
            persist_errors: true,
            dismiss_on_escape: true,
            spacing: 0,
            width: 120,
            max_width_percent: 45,
            border: "rounded".to_string(),
            border_color: "lightcyan".to_string(),
            info_color: "cyan".to_string(),
            success_color: "green".to_string(),
            warning_color: "yellow".to_string(),
            error_color: "red".to_string(),
            background: None,
        }
    }
}

impl NotificationsUiBuilder {
    pub fn enabled(&mut self, value: bool) -> &mut Self {
        self.enabled = value;
        self
    }

    pub fn position(&mut self, value: impl Into<String>) -> &mut Self {
        self.position = value.into();
        self
    }

    pub fn max_visible(&mut self, value: usize) -> &mut Self {
        self.max_visible = value;
        self
    }

    pub fn duration_ms(&mut self, value: u64) -> &mut Self {
        self.duration_ms = value;
        self
    }

    pub fn error_duration_ms(&mut self, value: u64) -> &mut Self {
        self.error_duration_ms = value;
        self
    }

    pub fn persist_errors(&mut self, value: bool) -> &mut Self {
        self.persist_errors = value;
        self
    }

    pub fn dismiss_on_escape(&mut self, value: bool) -> &mut Self {
        self.dismiss_on_escape = value;
        self
    }

    pub fn spacing(&mut self, value: usize) -> &mut Self {
        self.spacing = value;
        self
    }

    pub fn width(&mut self, value: u16) -> &mut Self {
        self.width = value;
        self
    }

    pub fn max_width_percent(&mut self, value: u8) -> &mut Self {
        self.max_width_percent = value;
        self
    }

    pub fn border(&mut self, value: impl Into<String>) -> &mut Self {
        self.border = value.into();
        self
    }

    pub fn border_color(&mut self, value: impl Into<String>) -> &mut Self {
        self.border_color = value.into();
        self
    }

    pub fn level_colors(
        &mut self,
        info: impl Into<String>,
        success: impl Into<String>,
        warning: impl Into<String>,
        error: impl Into<String>,
    ) -> &mut Self {
        self.info_color = info.into();
        self.success_color = success.into();
        self.warning_color = warning.into();
        self.error_color = error.into();
        self
    }

    pub fn background(&mut self, value: impl Into<String>) -> &mut Self {
        self.background = Some(value.into());
        self
    }

    fn validate(&self) -> Result<(), String> {
        validate_ui_position("notifications", &self.position)?;
        validate_ui_border("notifications", &self.border)?;
        validate_ui_color("notifications border_color", &self.border_color)?;
        validate_ui_color("notifications info_color", &self.info_color)?;
        validate_ui_color("notifications success_color", &self.success_color)?;
        validate_ui_color("notifications warning_color", &self.warning_color)?;
        validate_ui_color("notifications error_color", &self.error_color)?;
        validate_ui_color_opt("notifications background", &self.background)?;
        if !(1..=10).contains(&self.max_visible) {
            return Err("notifications max_visible must be between 1 and 10".into());
        }
        if self.duration_ms > 60_000 || self.error_duration_ms > 60_000 {
            return Err("notifications durations must not exceed 60000 ms".into());
        }
        if self.spacing > 4 {
            return Err("notifications spacing must be between 0 and 4".into());
        }
        if !(4..=240).contains(&self.width) {
            return Err("notifications width must be between 4 and 240".into());
        }
        validate_ui_percent_min(
            "notifications max_width_percent",
            self.max_width_percent,
            10,
        )?;
        Ok(())
    }

    fn write_json(&self, output: &mut String) {
        output.push_str("{\"enabled\":");
        output.push_str(bool_text(self.enabled));
        output.push_str(",\"position\":");
        push_json_string(output, &self.position);
        output.push_str(",\"max_visible\":");
        output.push_str(&self.max_visible.to_string());
        output.push_str(",\"duration_ms\":");
        output.push_str(&self.duration_ms.to_string());
        output.push_str(",\"error_duration_ms\":");
        output.push_str(&self.error_duration_ms.to_string());
        output.push_str(",\"persist_errors\":");
        output.push_str(bool_text(self.persist_errors));
        output.push_str(",\"dismiss_on_escape\":");
        output.push_str(bool_text(self.dismiss_on_escape));
        output.push_str(",\"spacing\":");
        output.push_str(&self.spacing.to_string());
        output.push_str(",\"width\":");
        output.push_str(&self.width.to_string());
        output.push_str(",\"max_width_percent\":");
        output.push_str(&self.max_width_percent.to_string());
        output.push_str(",\"border\":");
        push_json_string(output, &self.border);
        output.push_str(",\"border_color\":");
        push_json_string(output, &self.border_color);
        output.push_str(",\"info_color\":");
        push_json_string(output, &self.info_color);
        output.push_str(",\"success_color\":");
        push_json_string(output, &self.success_color);
        output.push_str(",\"warning_color\":");
        push_json_string(output, &self.warning_color);
        output.push_str(",\"error_color\":");
        push_json_string(output, &self.error_color);
        output.push_str(",\"background\":");
        push_json_option(output, &self.background);
        output.push('}');
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PopupUiBuilder {
    border: String,
    border_color: String,
    title_color: String,
    selection_background: String,
    selection_foreground: String,
    background: Option<String>,
}

impl Default for PopupUiBuilder {
    fn default() -> Self {
        Self {
            border: "rounded".to_string(),
            border_color: "lightcyan".to_string(),
            title_color: "yellow".to_string(),
            selection_background: "blue".to_string(),
            selection_foreground: "black".to_string(),
            background: None,
        }
    }
}

impl PopupUiBuilder {
    pub fn border(&mut self, value: impl Into<String>) -> &mut Self {
        self.border = value.into();
        self
    }

    pub fn border_color(&mut self, value: impl Into<String>) -> &mut Self {
        self.border_color = value.into();
        self
    }

    pub fn title_color(&mut self, value: impl Into<String>) -> &mut Self {
        self.title_color = value.into();
        self
    }

    pub fn selection_colors(
        &mut self,
        foreground: impl Into<String>,
        background: impl Into<String>,
    ) -> &mut Self {
        self.selection_foreground = foreground.into();
        self.selection_background = background.into();
        self
    }

    pub fn background(&mut self, value: impl Into<String>) -> &mut Self {
        self.background = Some(value.into());
        self
    }

    fn validate(&self) -> Result<(), String> {
        validate_ui_border("popup", &self.border)?;
        validate_ui_color("popup border_color", &self.border_color)?;
        validate_ui_color("popup title_color", &self.title_color)?;
        validate_ui_color("popup selection_background", &self.selection_background)?;
        validate_ui_color("popup selection_foreground", &self.selection_foreground)?;
        validate_ui_color_opt("popup background", &self.background)?;
        Ok(())
    }

    fn write_json(&self, output: &mut String) {
        output.push_str("{\"border\":");
        push_json_string(output, &self.border);
        output.push_str(",\"border_color\":");
        push_json_string(output, &self.border_color);
        output.push_str(",\"title_color\":");
        push_json_string(output, &self.title_color);
        output.push_str(",\"selection_background\":");
        push_json_string(output, &self.selection_background);
        output.push_str(",\"selection_foreground\":");
        push_json_string(output, &self.selection_foreground);
        output.push_str(",\"background\":");
        push_json_option(output, &self.background);
        output.push('}');
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalUiBuilder {
    width_percent: u8,
    height_percent: u8,
    min_width: u16,
    min_height: u16,
    border: String,
    border_color: String,
    title_color: String,
    background: Option<String>,
}

impl Default for TerminalUiBuilder {
    fn default() -> Self {
        Self {
            width_percent: 80,
            height_percent: 80,
            min_width: 32,
            min_height: 8,
            border: "rounded".to_string(),
            border_color: "lightcyan".to_string(),
            title_color: "yellow".to_string(),
            background: Some("#11131e".to_string()),
        }
    }
}

impl TerminalUiBuilder {
    pub fn width_percent(&mut self, value: u8) -> &mut Self {
        self.width_percent = value;
        self
    }

    pub fn height_percent(&mut self, value: u8) -> &mut Self {
        self.height_percent = value;
        self
    }

    pub fn min_width(&mut self, value: u16) -> &mut Self {
        self.min_width = value;
        self
    }

    pub fn min_height(&mut self, value: u16) -> &mut Self {
        self.min_height = value;
        self
    }

    pub fn border(&mut self, value: impl Into<String>) -> &mut Self {
        self.border = value.into();
        self
    }

    pub fn border_color(&mut self, value: impl Into<String>) -> &mut Self {
        self.border_color = value.into();
        self
    }

    pub fn title_color(&mut self, value: impl Into<String>) -> &mut Self {
        self.title_color = value.into();
        self
    }

    pub fn background(&mut self, value: impl Into<String>) -> &mut Self {
        self.background = Some(value.into());
        self
    }

    pub fn transparent(&mut self) -> &mut Self {
        self.background = None;
        self
    }

    fn validate(&self) -> Result<(), String> {
        validate_ui_percent("terminal width_percent", self.width_percent)?;
        validate_ui_percent("terminal height_percent", self.height_percent)?;
        if self.min_width < 8 || self.min_height < 4 {
            return Err("terminal min_width/min_height are too small (min 8x4)".into());
        }
        validate_ui_border("terminal", &self.border)?;
        validate_ui_color("terminal border_color", &self.border_color)?;
        validate_ui_color("terminal title_color", &self.title_color)?;
        validate_ui_color_opt("terminal background", &self.background)?;
        Ok(())
    }

    fn write_json(&self, output: &mut String) {
        output.push_str("{\"width_percent\":");
        output.push_str(&self.width_percent.to_string());
        output.push_str(",\"height_percent\":");
        output.push_str(&self.height_percent.to_string());
        output.push_str(",\"min_width\":");
        output.push_str(&self.min_width.to_string());
        output.push_str(",\"min_height\":");
        output.push_str(&self.min_height.to_string());
        output.push_str(",\"border\":");
        push_json_string(output, &self.border);
        output.push_str(",\"border_color\":");
        push_json_string(output, &self.border_color);
        output.push_str(",\"title_color\":");
        push_json_string(output, &self.title_color);
        output.push_str(",\"background\":");
        push_json_option(output, &self.background);
        output.push('}');
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinderUiBuilder {
    width_percent: u8,
    height_percent: u8,
    min_width: u16,
    min_height: u16,
    border: String,
    border_color: String,
    title_color: String,
    background: Option<String>,
    preview: bool,
    preview_width_percent: u8,
}

impl Default for FinderUiBuilder {
    fn default() -> Self {
        Self {
            width_percent: 88,
            height_percent: 85,
            min_width: 40,
            min_height: 10,
            border: "rounded".to_string(),
            border_color: "lightcyan".to_string(),
            title_color: "yellow".to_string(),
            background: None,
            preview: true,
            preview_width_percent: 60,
        }
    }
}

impl FinderUiBuilder {
    pub fn width_percent(&mut self, value: u8) -> &mut Self {
        self.width_percent = value;
        self
    }

    pub fn height_percent(&mut self, value: u8) -> &mut Self {
        self.height_percent = value;
        self
    }

    pub fn min_width(&mut self, value: u16) -> &mut Self {
        self.min_width = value;
        self
    }

    pub fn min_height(&mut self, value: u16) -> &mut Self {
        self.min_height = value;
        self
    }

    pub fn border(&mut self, value: impl Into<String>) -> &mut Self {
        self.border = value.into();
        self
    }

    pub fn border_color(&mut self, value: impl Into<String>) -> &mut Self {
        self.border_color = value.into();
        self
    }

    pub fn title_color(&mut self, value: impl Into<String>) -> &mut Self {
        self.title_color = value.into();
        self
    }

    pub fn background(&mut self, value: impl Into<String>) -> &mut Self {
        self.background = Some(value.into());
        self
    }

    pub fn preview(&mut self, value: bool) -> &mut Self {
        self.preview = value;
        self
    }

    pub fn preview_width_percent(&mut self, value: u8) -> &mut Self {
        self.preview_width_percent = value;
        self
    }

    fn validate(&self) -> Result<(), String> {
        validate_ui_percent_min("finder width_percent", self.width_percent, 50)?;
        validate_ui_percent_min("finder height_percent", self.height_percent, 50)?;
        validate_ui_border("finder", &self.border)?;
        validate_ui_color("finder border_color", &self.border_color)?;
        validate_ui_color("finder title_color", &self.title_color)?;
        validate_ui_color_opt("finder background", &self.background)?;
        if self.min_width < 24 || self.min_height < 6 {
            return Err("finder min_width/min_height are too small (min 24x6)".into());
        }
        validate_ui_percent_min(
            "finder preview_width_percent",
            self.preview_width_percent,
            25,
        )?;
        Ok(())
    }

    fn write_json(&self, output: &mut String) {
        output.push_str("{\"width_percent\":");
        output.push_str(&self.width_percent.to_string());
        output.push_str(",\"height_percent\":");
        output.push_str(&self.height_percent.to_string());
        output.push_str(",\"min_width\":");
        output.push_str(&self.min_width.to_string());
        output.push_str(",\"min_height\":");
        output.push_str(&self.min_height.to_string());
        output.push_str(",\"border\":");
        push_json_string(output, &self.border);
        output.push_str(",\"border_color\":");
        push_json_string(output, &self.border_color);
        output.push_str(",\"title_color\":");
        push_json_string(output, &self.title_color);
        output.push_str(",\"background\":");
        push_json_option(output, &self.background);
        output.push_str(",\"preview\":");
        output.push_str(bool_text(self.preview));
        output.push_str(",\"preview_width_percent\":");
        output.push_str(&self.preview_width_percent.to_string());
        output.push('}');
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UiBuilder {
    keyhints: KeyHintsUiBuilder,
    cmdline: CmdlineUiBuilder,
    search: SearchUiBuilder,
    notifications: NotificationsUiBuilder,
    popup: PopupUiBuilder,
    terminal: TerminalUiBuilder,
    finder: FinderUiBuilder,
}

impl UiBuilder {
    pub fn keyhints(&mut self) -> &mut KeyHintsUiBuilder {
        &mut self.keyhints
    }

    pub fn cmdline(&mut self) -> &mut CmdlineUiBuilder {
        &mut self.cmdline
    }

    pub fn search(&mut self) -> &mut SearchUiBuilder {
        &mut self.search
    }

    pub fn notifications(&mut self) -> &mut NotificationsUiBuilder {
        &mut self.notifications
    }

    pub fn popup(&mut self) -> &mut PopupUiBuilder {
        &mut self.popup
    }

    pub fn terminal(&mut self) -> &mut TerminalUiBuilder {
        &mut self.terminal
    }

    pub fn finder(&mut self) -> &mut FinderUiBuilder {
        &mut self.finder
    }

    fn validate(&self) -> Result<(), String> {
        self.keyhints.validate()?;
        self.cmdline.validate()?;
        self.search.validate()?;
        self.notifications.validate()?;
        self.popup.validate()?;
        self.terminal.validate()?;
        self.finder.validate()?;
        Ok(())
    }

    fn write_json(&self, output: &mut String) {
        output.push_str("{\"keyhints\":");
        self.keyhints.write_json(output);
        output.push_str(",\"cmdline\":");
        self.cmdline.write_json(output);
        output.push_str(",\"search\":");
        self.search.write_json(output);
        output.push_str(",\"notifications\":");
        self.notifications.write_json(output);
        output.push_str(",\"popup\":");
        self.popup.write_json(output);
        output.push_str(",\"terminal\":");
        self.terminal.write_json(output);
        output.push_str(",\"finder\":");
        self.finder.write_json(output);
        output.push('}');
    }
}

fn valid_ui_color(value: &str) -> bool {
    valid_statusline_color(value)
}

fn validate_ui_border(context: &str, value: &str) -> Result<(), String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "rounded" | "single" | "double" | "none" => Ok(()),
        _ => Err(format!("{context}: invalid border style '{value}'")),
    }
}

fn validate_ui_position(context: &str, value: &str) -> Result<(), String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "center" | "top" | "bottom" | "top_left" | "top_right" | "bottom_left" | "bottom_right" => {
            Ok(())
        }
        _ => Err(format!("{context}: invalid position '{value}'")),
    }
}

fn validate_ui_color(context: &str, value: &str) -> Result<(), String> {
    if valid_ui_color(value) {
        Ok(())
    } else {
        Err(format!("{context}: invalid color '{value}'"))
    }
}

fn validate_ui_color_opt(context: &str, value: &Option<String>) -> Result<(), String> {
    if let Some(value) = value {
        validate_ui_color(context, value)
    } else {
        Ok(())
    }
}

fn validate_ui_percent(context: &str, value: u8) -> Result<(), String> {
    validate_ui_percent_min(context, value, 10)
}

fn validate_ui_percent_min(context: &str, value: u8, min: u8) -> Result<(), String> {
    if (min..=100).contains(&value) {
        Ok(())
    } else {
        Err(format!(
            "{context}: percentage must be between {min} and 100 (got {value})"
        ))
    }
}

fn push_json_option(output: &mut String, value: &Option<String>) {
    match value {
        Some(value) => push_json_string(output, value),
        None => output.push_str("null"),
    }
}

/// Builder for a Lugide configuration snapshot.
#[derive(Clone, Debug)]
pub struct ConfigBuilder {
    leader: String,
    timeoutlen: u64,
    extensions_dir: Option<String>,
    options: OptionsBuilder,
    buffer_options: LocalOptionsBuilder,
    window_options: LocalOptionsBuilder,
    mappings: Vec<MappingEntry>,
    statusline: StatuslineBuilder,
    ui: UiBuilder,
    errors: Vec<ConfigError>,
}

impl Default for ConfigBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl ConfigBuilder {
    /// Create a builder populated with Lugide's default configuration.
    pub fn new() -> Self {
        Self {
            leader: "<Space>".to_string(),
            timeoutlen: 1000,
            extensions_dir: None,
            options: OptionsBuilder::default(),
            buffer_options: LocalOptionsBuilder::default(),
            window_options: LocalOptionsBuilder::default(),
            mappings: Vec::new(),
            statusline: StatuslineBuilder::default(),
            ui: UiBuilder::default(),
            errors: Vec::new(),
        }
    }

    /// Return the snapshot API version used by this builder.
    pub fn api_version() -> u32 {
        CONFIG_API_VERSION
    }

    /// Return the snapshot API version used by this builder.
    pub const fn supported_api_version() -> u32 {
        CONFIG_API_VERSION
    }

    /// Set the leader key. The key is serialized as key notation.
    pub fn leader(&mut self, key: Key) -> &mut Self {
        self.leader = key.to_notation();
        self
    }

    /// Set the mapping timeout in milliseconds.
    pub fn timeoutlen(&mut self, milliseconds: u64) -> &mut Self {
        self.timeoutlen = milliseconds;
        self
    }

    /// Set the extension workspace path. A leading `~` is expanded by Lugide.
    pub fn extensions_dir(&mut self, directory: impl Into<String>) -> &mut Self {
        self.extensions_dir = Some(directory.into());
        self
    }

    /// Access the global editor options builder.
    pub fn options(&mut self) -> &mut OptionsBuilder {
        &mut self.options
    }

    /// Access the buffer-local default overrides builder.
    pub fn buffer_options(&mut self) -> &mut LocalOptionsBuilder {
        &mut self.buffer_options
    }

    /// Access the window-local default overrides builder.
    pub fn window_options(&mut self) -> &mut LocalOptionsBuilder {
        &mut self.window_options
    }

    /// Access the built-in statusline customization builder.
    pub fn statusline(&mut self) -> &mut StatuslineBuilder {
        &mut self.statusline
    }

    /// Access the native UI component builders (key hints, cmdline, search,
    /// notifications, popups, floating terminal).
    pub fn ui(&mut self) -> &mut UiBuilder {
        &mut self.ui
    }

    /// Add a recursive mapping for `mode`.
    pub fn map(&mut self, mode: Mode, lhs: impl Into<KeySequence>, action: Action) -> &mut Self {
        self.map_keys(mode, lhs, action.to_notation(), true)
    }

    /// Add a non-recursive mapping for `mode`.
    pub fn noremap(
        &mut self,
        mode: Mode,
        lhs: impl Into<KeySequence>,
        action: Action,
    ) -> &mut Self {
        self.map_keys(mode, lhs, action.to_notation(), false)
    }

    /// Add a mapping with an arbitrary key-notation right-hand side.
    pub fn map_keys(
        &mut self,
        mode: Mode,
        lhs: impl Into<KeySequence>,
        rhs: impl Into<KeySequence>,
        recursive: bool,
    ) -> &mut Self {
        let lhs = lhs.into().into_string();
        let rhs = rhs.into().into_string();
        self.add_mapping(mode, lhs, rhs, recursive);
        self
    }

    fn add_mapping(&mut self, mode: Mode, lhs: String, rhs: String, recursive: bool) {
        let mode_name = mode.as_str().to_string();
        if lhs.is_empty() {
            self.errors.push(ConfigError::InvalidMapping {
                mode: mode_name,
                lhs,
                reason: "left-hand side must not be empty".to_string(),
            });
            return;
        }
        if let Some(reason) = key_notation_error(&lhs) {
            self.errors.push(ConfigError::InvalidMapping {
                mode: mode_name,
                lhs,
                reason: format!("invalid left-hand side key notation: {reason}"),
            });
            return;
        }
        if let Some(reason) = key_notation_error(&rhs) {
            self.errors.push(ConfigError::InvalidMapping {
                mode: mode_name,
                lhs,
                reason: format!("invalid right-hand side key notation '{rhs}': {reason}"),
            });
            return;
        }
        self.mappings.push(MappingEntry {
            mode,
            lhs,
            rhs,
            recursive,
        });
    }

    /// Validate the accumulated configuration and return any errors.
    pub fn validate(&self) -> Result<(), ConfigError> {
        let mut errors = Vec::new();
        for error in self.collect_errors() {
            flatten_error(&mut errors, error);
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(combine_errors(errors))
        }
    }

    fn collect_errors(&self) -> Vec<ConfigError> {
        let mut errors = self.errors.clone();
        if self.leader.is_empty() {
            errors.push(ConfigError::InvalidLeader {
                value: self.leader.clone(),
                reason: "leader must not be empty".to_string(),
            });
        } else if let Some(reason) = key_notation_error(&self.leader) {
            errors.push(ConfigError::InvalidLeader {
                value: self.leader.clone(),
                reason,
            });
        }
        if let Err(error) = self.options.validate() {
            errors.push(error);
        }
        if let Err(error) = self.buffer_options.validate() {
            errors.push(error);
        }
        if let Err(error) = self.window_options.validate() {
            errors.push(error);
        }
        if let Err(reason) = self.statusline.validate() {
            errors.push(ConfigError::InvalidStatusline(reason));
        }
        if let Err(reason) = self.ui.validate() {
            errors.push(ConfigError::InvalidUi(reason));
        }
        errors
    }

    fn snapshot_json(&self) -> String {
        let mut output = String::new();
        output.push_str("{\"api_version\":");
        output.push_str(&CONFIG_API_VERSION.to_string());
        output.push_str(",\"leader\":");
        push_json_string(&mut output, &self.leader);
        output.push_str(",\"timeoutlen\":");
        output.push_str(&self.timeoutlen.to_string());
        output.push_str(",\"extensions_dir\":");
        match &self.extensions_dir {
            Some(directory) => push_json_string(&mut output, directory),
            None => output.push_str("null"),
        }
        output.push_str(",\"options\":");
        self.options.write_json(&mut output);
        output.push_str(",\"buffer_options\":");
        self.buffer_options.write_json(&mut output);
        output.push_str(",\"window_options\":");
        self.window_options.write_json(&mut output);
        output.push_str(",\"mappings\":[");
        for (index, mapping) in self.mappings.iter().enumerate() {
            if index > 0 {
                output.push(',');
            }
            output.push_str("{\"mode\":");
            push_json_string(&mut output, mapping.mode.as_str());
            output.push_str(",\"lhs\":");
            push_json_string(&mut output, &mapping.lhs);
            output.push_str(",\"rhs\":");
            push_json_string(&mut output, &mapping.rhs);
            output.push_str(",\"recursive\":");
            output.push_str(bool_text(mapping.recursive));
            output.push('}');
        }
        output.push_str("],\"statusline\":");
        self.statusline.write_json(&mut output);
        output.push_str(",\"ui\":");
        self.ui.write_json(&mut output);
        output.push('}');
        output
    }
}

impl KeySequence {
    fn into_string(self) -> String {
        self.0
    }
}

fn bool_text(value: bool) -> &'static str {
    if value {
        "true"
    } else {
        "false"
    }
}

fn push_json_key(output: &mut String, first: &mut bool, name: &str) {
    if !*first {
        output.push(',');
    } else {
        *first = false;
    }
    output.push('"');
    output.push_str(name);
    output.push_str("\":");
}

fn push_json_string(output: &mut String, value: &str) {
    output.push('"');
    for ch in value.chars() {
        match ch {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            '\u{08}' => output.push_str("\\b"),
            '\u{0c}' => output.push_str("\\f"),
            ch if (ch as u32) < 0x20 => {
                let code = ch as u32;
                output.push_str("\\u00");
                output.push(hex_digit((code >> 4) & 0xf));
                output.push(hex_digit(code & 0xf));
            }
            ch => output.push(ch),
        }
    }
    output.push('"');
}

fn hex_digit(value: u32) -> char {
    match value {
        0..=9 => (b'0' + value as u8) as char,
        10..=15 => (b'a' + (value as u8 - 10)) as char,
        _ => '0',
    }
}

fn flatten_error(errors: &mut Vec<ConfigError>, error: ConfigError) {
    match error {
        ConfigError::Multiple(inner) => {
            for item in inner {
                flatten_error(errors, item);
            }
        }
        other => errors.push(other),
    }
}

fn combine_errors(mut errors: Vec<ConfigError>) -> ConfigError {
    if errors.len() == 1 {
        errors.remove(0)
    } else {
        ConfigError::Multiple(errors)
    }
}

/// Run a configuration function, validate the result and write one strict
/// versioned JSON snapshot to stdout.
///
/// Stdout is reserved for the snapshot; diagnostics are returned as an error
/// so the caller can print them to stderr and exit non-zero.
pub fn run(
    configure: fn(&mut ConfigBuilder) -> Result<(), ConfigError>,
) -> Result<(), ConfigError> {
    let mut builder = ConfigBuilder::new();
    let mut errors = Vec::new();
    if let Err(error) = configure(&mut builder) {
        flatten_error(&mut errors, error);
    }
    if let Err(error) = builder.validate() {
        flatten_error(&mut errors, error);
    }
    if !errors.is_empty() {
        return Err(combine_errors(errors));
    }
    let snapshot = builder.snapshot_json();
    let mut stdout = std::io::stdout().lock();
    writeln!(stdout, "{snapshot}").map_err(|error| ConfigError::Output(error.to_string()))?;
    stdout
        .flush()
        .map_err(|error| ConfigError::Output(error.to_string()))?;
    Ok(())
}

/// Common imports for configuration projects.
pub mod prelude {
    pub use crate::{
        api_version, run, Action, CmdlineUiBuilder, ConfigBuilder, ConfigError, Key,
        KeyHintsUiBuilder, KeySequence, LocalOptionsBuilder, Mode, NotificationsUiBuilder,
        OptionsBuilder, PopupUiBuilder, SearchUiBuilder, StatuslineBuilder, StatuslineComponent,
        StatuslineCondition, StatuslineSection, TerminalUiBuilder, UiBuilder, CONFIG_API_VERSION,
        SUPPORTED_API_VERSION,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_emit_complete_productive_snapshot() {
        let mut builder = ConfigBuilder::new();
        builder.map(Mode::Normal, "<Leader>w", Action::Write);
        assert!(builder.validate().is_ok());
        let snapshot = builder.snapshot_json();
        assert!(snapshot.contains("\"leader\":\"<Space>\""));
        assert!(snapshot.contains("\"number\":true"));
        assert!(snapshot.contains("\"relativenumber\":true"));
        assert!(snapshot.contains("\"tabstop\":4"));
        assert!(snapshot.contains("\"syntax\":true"));
        assert!(snapshot.contains("\"foldenable\":true"));
        assert!(snapshot.contains("\"showmatch\":true"));
        assert!(snapshot.contains("\"keyhint\":true"));
        assert!(snapshot.contains("\"statusline\":{\"enabled\":true"));
        assert!(snapshot.contains("\"ui\":{\"keyhints\":{\"enabled\":true,\"transparent\":true"));
        assert!(snapshot.contains("\"terminal\":{\"width_percent\":80,\"height_percent\":80"));
        assert!(snapshot.contains("\"notifications\":{\"enabled\":true,\"position\":\"top_right\""));
        assert!(snapshot.contains("\"max_width_percent\":45"));
        assert!(snapshot.contains("\"finder\":{\"width_percent\":88,\"height_percent\":85"));
        for marker in [
            "\"keyhints\":{\"enabled\":true,\"transparent\":true,\"border\":\"rounded\",\"border_color\":\"lightcyan\"",
            "\"cmdline\":{\"enabled\":true,\"position\":\"top\"",
            "\"finder\":{\"width_percent\":88,\"height_percent\":85,\"min_width\":40,\"min_height\":10,\"border\":\"rounded\",\"border_color\":\"lightcyan\"",
            "\"terminal\":{\"width_percent\":80,\"height_percent\":80,\"min_width\":32,\"min_height\":8,\"border\":\"rounded\",\"border_color\":\"lightcyan\"",
        ] {
            assert!(snapshot.contains(marker), "missing default UI marker {marker}");
        }
        for id in ["mode", "filename", "filetype", "position", "progress"] {
            assert!(snapshot.contains(&format!("\"id\":\"{id}\"")));
        }
    }

    #[test]
    fn statusline_builder_customizes_components_sections_conditions_and_style() {
        let mut builder = ConfigBuilder::new();
        let mut condition = StatuslineCondition::new();
        condition
            .mode(Mode::Normal)
            .buffer_kind("file")
            .only_if_modified();
        builder
            .statusline()
            .separator(" | ")
            .section_gap("   ")
            .accent("#ff8800")
            .muted("gray")
            .mode_colors(false)
            .disable("path")
            .order(&["mode", "directory", "filename"])
            .component(
                StatuslineComponent::new("custom")
                    .section(StatuslineSection::Right)
                    .icon("*")
                    .custom_text("work")
                    .condition(condition),
            );
        assert!(builder.validate().is_ok());
        let snapshot = builder.snapshot_json();
        assert!(snapshot.contains("\"component_separator\":\" | \""));
        assert!(snapshot.contains("\"accent\":\"#ff8800\""));
        assert!(snapshot.contains("\"mode_colors\":false"));
        assert!(snapshot.contains("\"id\":\"path\",\"enabled\":false"));
        assert!(snapshot.contains("\"id\":\"custom\""));
        assert!(snapshot.contains("\"custom_text\":\"work\""));
        assert!(snapshot.contains("\"only_if_modified\":true"));
        // Invalid colors and custom components without text are rejected.
        builder.statusline().accent("not-a-color");
        assert!(builder.validate().is_err());
        let mut bad = ConfigBuilder::new();
        bad.statusline()
            .component(StatuslineComponent::new("missing"));
        assert!(bad.validate().is_err());
    }

    #[test]
    fn ui_builder_customizes_components_positions_styles_and_notifications() {
        let mut builder = ConfigBuilder::new();
        builder
            .ui()
            .keyhints()
            .transparent(false)
            .border("double")
            .key_color("magenta")
            .background("#202030")
            .max_height(10);
        builder
            .ui()
            .cmdline()
            .position("center")
            .width_percent(70)
            .show_completion(false)
            .completion_rows(4);
        builder
            .ui()
            .search()
            .position("top")
            .show_count(false)
            .incremental(false);
        builder
            .ui()
            .notifications()
            .position("bottom_left")
            .max_visible(2)
            .duration_ms(1200)
            .error_duration_ms(0)
            .persist_errors(false)
            .dismiss_on_escape(false)
            .spacing(0)
            .width(36)
            .max_width_percent(50)
            .level_colors("cyan", "green", "yellow", "red");
        builder
            .ui()
            .popup()
            .border("single")
            .selection_colors("white", "magenta");
        builder
            .ui()
            .terminal()
            .width_percent(60)
            .height_percent(65)
            .min_width(40)
            .min_height(10)
            .border("double")
            .transparent();
        builder
            .ui()
            .finder()
            .width_percent(90)
            .height_percent(82)
            .min_width(44)
            .min_height(12)
            .preview(false)
            .preview_width_percent(50)
            .border("single")
            .border_color("magenta");
        assert!(builder.validate().is_ok());
        let snapshot = builder.snapshot_json();
        assert!(snapshot.contains("\"transparent\":false"));
        assert!(snapshot.contains("\"border\":\"double\""));
        assert!(snapshot.contains("\"max_height\":10"));
        assert!(snapshot.contains("\"position\":\"center\""));
        assert!(snapshot.contains("\"show_completion\":false"));
        assert!(snapshot.contains("\"incremental\":false"));
        assert!(snapshot.contains("\"position\":\"bottom_left\""));
        assert!(snapshot.contains("\"duration_ms\":1200"));
        assert!(snapshot.contains("\"persist_errors\":false"));
        assert!(snapshot.contains("\"selection_background\":\"magenta\""));
        assert!(snapshot.contains("\"width_percent\":60"));
        assert!(snapshot.contains("\"max_width_percent\":50"));
        assert!(snapshot.contains("\"finder\":{\"width_percent\":90,\"height_percent\":82"));
        assert!(snapshot.contains("\"preview\":false"));
        assert!(snapshot.contains("\"background\":null"));

        let mut bad = ConfigBuilder::new();
        bad.ui().keyhints().border("fancy");
        assert!(bad.validate().is_err());
        let mut bad = ConfigBuilder::new();
        bad.ui().notifications().position("bad");
        assert!(bad.validate().is_err());
        let mut bad = ConfigBuilder::new();
        bad.ui().cmdline().min_width(20).max_width(10);
        assert!(bad.validate().is_err());
        let mut bad = ConfigBuilder::new();
        bad.ui().notifications().max_width_percent(5);
        assert!(bad.validate().is_err());
        let mut bad = ConfigBuilder::new();
        bad.ui().finder().preview_width_percent(10);
        assert!(bad.validate().is_err());
        let mut bad = ConfigBuilder::new();
        bad.ui().finder().width_percent(20);
        assert!(bad.validate().is_err());
    }

    #[test]
    fn minimal_override_changes_only_requested_options() {
        let mut builder = ConfigBuilder::new();
        builder
            .options()
            .syntax(false)
            .foldenable(false)
            .showmatch(false)
            .keyhint(false)
            .tabstop(2);
        builder.buffer_options().foldenable(false);
        assert!(builder.validate().is_ok());
        let snapshot = builder.snapshot_json();
        assert!(snapshot.contains("\"tabstop\":2"));
        assert!(snapshot.contains("\"syntax\":false"));
        assert!(snapshot.contains("\"foldenable\":false"));
        assert!(snapshot.contains("\"buffer_options\":{\"foldenable\":false}"));
    }

    #[test]
    fn new_typed_actions_map_to_ex_commands() {
        assert_eq!(Action::FindFiles.to_notation(), ":FindFiles<CR>");
        assert_eq!(Action::FindBuffers.to_notation(), ":FindBuffers<CR>");
        assert_eq!(Action::FindRecent.to_notation(), ":FindRecent<CR>");
        assert_eq!(
            Action::FindDirectories.to_notation(),
            ":FindDirectories<CR>"
        );
        assert_eq!(Action::OpenDirectory.to_notation(), ":Directory<CR>");
        assert_eq!(Action::Messages.to_notation(), ":Messages<CR>");
    }
}
