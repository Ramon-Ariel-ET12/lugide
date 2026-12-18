//! Keyboard event types, key notation parsing, and the mode-aware mapping engine.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::time::Instant;
use thiserror::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyCode {
    Char(char),
    Enter,
    Esc,
    Tab,
    BackTab,
    Backspace,
    Delete,
    Insert,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    F(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KeyEvent {
    pub code: KeyCode,
    pub modifiers: Modifiers,
}

impl KeyEvent {
    pub fn char(ch: char) -> Self {
        Self {
            code: KeyCode::Char(ch),
            modifiers: Modifiers::default(),
        }
    }

    pub fn ctrl(ch: char) -> Self {
        Self {
            code: KeyCode::Char(ch),
            modifiers: Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
        }
    }

    pub fn alt(ch: char) -> Self {
        Self {
            code: KeyCode::Char(ch),
            modifiers: Modifiers {
                alt: true,
                ..Modifiers::default()
            },
        }
    }

    pub fn plain(code: KeyCode) -> Self {
        Self {
            code,
            modifiers: Modifiers::default(),
        }
    }

    pub fn is_ctrl(&self, ch: char) -> bool {
        self.modifiers.ctrl && self.code == KeyCode::Char(ch) && !self.modifiers.alt
    }

    /// Encode this key as bytes to send to a PTY (xterm-style defaults).
    pub fn to_terminal_bytes(&self) -> Vec<u8> {
        match self.code {
            KeyCode::Char(ch) => encode_char(ch, self.modifiers),
            code => encode_special(code, self.modifiers),
        }
    }

    pub fn display(&self) -> String {
        format_key_event(self)
    }
}

fn control_byte(ch: char) -> Option<u8> {
    if ch.is_ascii_alphabetic() || matches!(ch, '@' | '[' | '\\' | ']' | '^' | '_') {
        Some((ch as u8) & 0x1f)
    } else if ch == ' ' {
        Some(0)
    } else if ch == '?' {
        Some(0x7f)
    } else {
        None
    }
}

fn encode_char(ch: char, modifiers: Modifiers) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(4);
    if modifiers.alt {
        bytes.push(0x1b);
    }
    if modifiers.ctrl {
        if let Some(control) = control_byte(ch) {
            bytes.push(control);
            return bytes;
        }
    }
    let mut buf = [0u8; 4];
    bytes.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
    bytes
}

fn modified_special(code: KeyCode, modifiers: Modifiers) -> Option<Vec<u8>> {
    let modifier =
        1 + u8::from(modifiers.shift) + u8::from(modifiers.alt) * 2 + u8::from(modifiers.ctrl) * 4;
    if modifier == 1 {
        return None;
    }
    let sequence = match code {
        KeyCode::Up => format!("\x1b[1;{modifier}A"),
        KeyCode::Down => format!("\x1b[1;{modifier}B"),
        KeyCode::Right => format!("\x1b[1;{modifier}C"),
        KeyCode::Left => format!("\x1b[1;{modifier}D"),
        KeyCode::Home => format!("\x1b[1;{modifier}H"),
        KeyCode::End => format!("\x1b[1;{modifier}F"),
        KeyCode::Insert => format!("\x1b[2;{modifier}~"),
        KeyCode::Delete => format!("\x1b[3;{modifier}~"),
        KeyCode::PageUp => format!("\x1b[5;{modifier}~"),
        KeyCode::PageDown => format!("\x1b[6;{modifier}~"),
        KeyCode::F(1) => format!("\x1b[1;{modifier}P"),
        KeyCode::F(2) => format!("\x1b[1;{modifier}Q"),
        KeyCode::F(3) => format!("\x1b[1;{modifier}R"),
        KeyCode::F(4) => format!("\x1b[1;{modifier}S"),
        KeyCode::F(5) => format!("\x1b[15;{modifier}~"),
        KeyCode::F(6) => format!("\x1b[17;{modifier}~"),
        KeyCode::F(7) => format!("\x1b[18;{modifier}~"),
        KeyCode::F(8) => format!("\x1b[19;{modifier}~"),
        KeyCode::F(9) => format!("\x1b[20;{modifier}~"),
        KeyCode::F(10) => format!("\x1b[21;{modifier}~"),
        KeyCode::F(11) => format!("\x1b[23;{modifier}~"),
        KeyCode::F(12) => format!("\x1b[24;{modifier}~"),
        _ => return None,
    };
    Some(sequence.into_bytes())
}

fn base_special(code: KeyCode) -> Vec<u8> {
    match code {
        KeyCode::Enter => vec![b'\r'],
        KeyCode::Esc => vec![0x1b],
        KeyCode::Tab => vec![b'\t'],
        KeyCode::BackTab => b"\x1b[Z".to_vec(),
        KeyCode::Backspace => vec![0x7f],
        KeyCode::Delete => b"\x1b[3~".to_vec(),
        KeyCode::Insert => b"\x1b[2~".to_vec(),
        KeyCode::Up => b"\x1b[A".to_vec(),
        KeyCode::Down => b"\x1b[B".to_vec(),
        KeyCode::Right => b"\x1b[C".to_vec(),
        KeyCode::Left => b"\x1b[D".to_vec(),
        KeyCode::Home => b"\x1b[H".to_vec(),
        KeyCode::End => b"\x1b[F".to_vec(),
        KeyCode::PageUp => b"\x1b[5~".to_vec(),
        KeyCode::PageDown => b"\x1b[6~".to_vec(),
        KeyCode::F(1) => b"\x1bOP".to_vec(),
        KeyCode::F(2) => b"\x1bOQ".to_vec(),
        KeyCode::F(3) => b"\x1bOR".to_vec(),
        KeyCode::F(4) => b"\x1bOS".to_vec(),
        KeyCode::F(5) => b"\x1b[15~".to_vec(),
        KeyCode::F(6) => b"\x1b[17~".to_vec(),
        KeyCode::F(7) => b"\x1b[18~".to_vec(),
        KeyCode::F(8) => b"\x1b[19~".to_vec(),
        KeyCode::F(9) => b"\x1b[20~".to_vec(),
        KeyCode::F(10) => b"\x1b[21~".to_vec(),
        KeyCode::F(11) => b"\x1b[23~".to_vec(),
        KeyCode::F(12) => b"\x1b[24~".to_vec(),
        KeyCode::F(n) => format!("\x1b[{n}~").into_bytes(),
        KeyCode::Char(ch) => {
            let mut buf = [0u8; 4];
            ch.encode_utf8(&mut buf).as_bytes().to_vec()
        }
    }
}

fn encode_special(code: KeyCode, modifiers: Modifiers) -> Vec<u8> {
    if code == KeyCode::Tab && modifiers.shift {
        let mut bytes = Vec::new();
        if modifiers.ctrl || modifiers.alt {
            bytes.push(0x1b);
        }
        bytes.extend_from_slice(b"\x1b[Z");
        return bytes;
    }
    if modifiers.ctrl || modifiers.alt || modifiers.shift {
        if let Some(sequence) = modified_special(code, modifiers) {
            return sequence;
        }
        let mut bytes = Vec::new();
        if modifiers.ctrl || modifiers.alt {
            bytes.push(0x1b);
        }
        bytes.extend_from_slice(&base_special(code));
        return bytes;
    }
    base_special(code)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MapMode {
    Normal,
    Visual,
    Cmdline,
    Insert,
    Terminal,
}

/// Provenance of a mapping in the effective registry. Ownership matters for
/// configuration rebuilds, extension reloads, and display metadata; it is not
/// inferred from human-readable descriptions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MappingOrigin {
    Builtin,
    Config,
    Extension(String),
    Runtime,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mapping {
    pub mode: MapMode,
    pub lhs: Vec<KeyEvent>,
    pub rhs: Vec<KeyEvent>,
    pub recursive: bool,
    /// Human-readable description used by keymap hints and `:map` listings.
    pub description: Option<String>,
    /// True for application-provided default mappings (overridable by user config).
    pub builtin: bool,
}

#[derive(Debug, Clone)]
pub struct MappingEngine {
    mappings: Vec<Mapping>,
    origins: HashMap<(MapMode, Vec<KeyEvent>), MappingOrigin>,
    leader: Option<KeyEvent>,
    timeout_ms: u64,
    pending: Vec<KeyEvent>,
    pending_mode: Option<MapMode>,
}

impl Default for MappingEngine {
    fn default() -> Self {
        Self {
            mappings: Vec::new(),
            origins: HashMap::new(),
            leader: Some(KeyEvent::char(' ')),
            timeout_ms: 1000,
            pending: Vec::new(),
            pending_mode: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// No mapping and no pending prefix; the caller should handle the key directly.
    Unmatched,
    /// More keys are required to decide (prefix of a mapping). Pending
    /// sequences never expire on an inactivity timer.
    Pending,
    /// The pending sequence was explicitly cancelled (for example with Esc).
    Cancelled,
    /// Backspace consumed as Which-Key navigation: the last pending key was
    /// removed without forwarding anything to the editor/terminal.
    Rewound,
    /// Resolved key events to feed to the editor/terminal, in order.
    Emit(Vec<KeyEvent>),
}

impl MappingEngine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Retained for compatibility with existing configuration snapshots.
    /// Pending mapping prefixes are deterministic and never expire by time.
    pub fn set_timeout_ms(&mut self, ms: u64) {
        self.timeout_ms = ms;
    }

    pub fn timeout_ms(&self) -> u64 {
        self.timeout_ms
    }

    pub fn set_leader(&mut self, key: Option<KeyEvent>) {
        self.leader = key;
    }

    pub fn leader(&self) -> Option<KeyEvent> {
        self.leader
    }

    /// Parse key notation using the engine's configured leader.
    pub fn parse_keys(&self, spec: &str) -> Result<Vec<KeyEvent>, InputError> {
        parse_key_notation(spec, self.leader())
    }

    pub fn set_mapping(
        &mut self,
        mode: MapMode,
        lhs: Vec<KeyEvent>,
        rhs: Vec<KeyEvent>,
        recursive: bool,
    ) -> Result<(), InputError> {
        self.set_mapping_with_description(mode, lhs, rhs, recursive, None)
    }

    /// Insert or replace a mapping with an optional human description.
    pub fn set_mapping_with_description(
        &mut self,
        mode: MapMode,
        lhs: Vec<KeyEvent>,
        rhs: Vec<KeyEvent>,
        recursive: bool,
        description: Option<String>,
    ) -> Result<(), InputError> {
        if lhs.is_empty() {
            return Err(InputError::InvalidMapping(
                "empty left-hand side".to_string(),
            ));
        }
        self.set_mapping_with_origin(
            mode,
            lhs,
            rhs,
            recursive,
            description,
            MappingOrigin::Runtime,
        )
    }

    /// Insert or replace an effective mapping with explicit provenance.
    /// The last registration for a given (mode, lhs) wins; pending prefixes are
    /// normalized against the resulting effective registry.
    pub fn set_mapping_with_origin(
        &mut self,
        mode: MapMode,
        lhs: Vec<KeyEvent>,
        rhs: Vec<KeyEvent>,
        recursive: bool,
        description: Option<String>,
        origin: MappingOrigin,
    ) -> Result<(), InputError> {
        if lhs.is_empty() {
            return Err(InputError::InvalidMapping(
                "empty left-hand side".to_string(),
            ));
        }
        let builtin = matches!(origin, MappingOrigin::Builtin);
        let origin_key = (mode, lhs.clone());
        let mapping = Mapping {
            mode,
            lhs,
            rhs,
            recursive,
            description,
            builtin,
        };
        let existing = self
            .mappings
            .iter()
            .position(|m| m.mode == mapping.mode && m.lhs == mapping.lhs);
        match existing {
            Some(index) => self.mappings[index] = mapping,
            None => self.mappings.push(mapping),
        }
        self.origins.insert(origin_key, origin);
        self.normalize_pending();
        Ok(())
    }

    /// Register a mapping from the Rust configuration snapshot.
    pub fn set_config_mapping(
        &mut self,
        mode: MapMode,
        lhs: Vec<KeyEvent>,
        rhs: Vec<KeyEvent>,
        recursive: bool,
        description: Option<String>,
    ) -> Result<(), InputError> {
        self.set_mapping_with_origin(
            mode,
            lhs,
            rhs,
            recursive,
            description,
            MappingOrigin::Config,
        )
    }

    /// Register a mapping owned by an extension. Extensions must not replace
    /// explicit built-in/config/runtime mappings; callers decide conflicts.
    pub fn set_extension_mapping(
        &mut self,
        owner: impl Into<String>,
        mode: MapMode,
        lhs: Vec<KeyEvent>,
        rhs: Vec<KeyEvent>,
        recursive: bool,
        description: Option<String>,
    ) -> Result<(), InputError> {
        self.set_mapping_with_origin(
            mode,
            lhs,
            rhs,
            recursive,
            description,
            MappingOrigin::Extension(owner.into()),
        )
    }

    /// Insert or replace an application-provided default mapping with a description.
    /// User mappings added later overwrite defaults with the same mode and lhs.
    pub fn set_builtin_mapping(
        &mut self,
        mode: MapMode,
        lhs: Vec<KeyEvent>,
        rhs: Vec<KeyEvent>,
        recursive: bool,
        description: impl Into<String>,
    ) -> Result<(), InputError> {
        self.set_mapping_with_origin(
            mode,
            lhs,
            rhs,
            recursive,
            Some(description.into()),
            MappingOrigin::Builtin,
        )
    }

    /// Remove extension-owned mappings (all extensions, or just `owner`).
    /// Explicit built-in/config/runtime mappings are left untouched.
    pub fn remove_extension_mappings(&mut self, owner: Option<&str>) -> usize {
        let mut remove_keys = Vec::new();
        for mapping in &self.mappings {
            let Some(origin) = self.origins.get(&(mapping.mode, mapping.lhs.clone())) else {
                continue;
            };
            if let MappingOrigin::Extension(recorded) = origin {
                if owner.is_none_or(|target| target == recorded) {
                    remove_keys.push((mapping.mode, mapping.lhs.clone()));
                }
            }
        }
        if remove_keys.is_empty() {
            return 0;
        }
        self.mappings.retain(|mapping| {
            !remove_keys
                .iter()
                .any(|(mode, lhs)| *mode == mapping.mode && *lhs == mapping.lhs)
        });
        for key in &remove_keys {
            self.origins.remove(key);
        }
        self.normalize_pending();
        remove_keys.len()
    }

    /// Provenance of an effective mapping in this engine.
    pub fn mapping_origin(&self, mode: MapMode, lhs: &[KeyEvent]) -> Option<MappingOrigin> {
        self.origins.get(&(mode, lhs.to_vec())).cloned()
    }

    /// Provenance for a `Mapping` returned by `mappings()`.
    pub fn origin(&self, mapping: &Mapping) -> MappingOrigin {
        self.mapping_origin(mapping.mode, &mapping.lhs)
            .unwrap_or(if mapping.builtin {
                MappingOrigin::Builtin
            } else {
                MappingOrigin::Runtime
            })
    }

    pub fn remove_mapping(&mut self, mode: MapMode, lhs: &[KeyEvent]) -> bool {
        if let Some(index) = self
            .mappings
            .iter()
            .position(|m| m.mode == mode && m.lhs.as_slice() == lhs)
        {
            self.mappings.remove(index);
            self.origins.remove(&(mode, lhs.to_vec()));
            self.normalize_pending();
            true
        } else {
            false
        }
    }

    pub fn clear_mappings(&mut self, mode: Option<MapMode>) {
        match mode {
            Some(target) => {
                self.mappings.retain(|m| m.mode != target);
                self.origins.retain(|(m, _), _| *m != target);
                if self.pending_mode == Some(target) {
                    self.clear_pending();
                }
            }
            None => {
                self.mappings.clear();
                self.origins.clear();
                self.clear_pending();
            }
        }
    }

    pub fn mappings(&self) -> &[Mapping] {
        &self.mappings
    }

    fn find_exact(&self, mode: MapMode, keys: &[KeyEvent]) -> Option<Mapping> {
        self.mappings
            .iter()
            .find(|m| m.mode == mode && m.lhs.as_slice() == keys)
            .cloned()
    }

    fn has_prefix(&self, mode: MapMode, prefix: &[KeyEvent]) -> bool {
        self.mappings
            .iter()
            .any(|m| m.mode == mode && m.lhs.len() > prefix.len() && m.lhs.starts_with(prefix))
    }

    fn set_pending(&mut self, mode: MapMode, keys: Vec<KeyEvent>, _now: Instant) {
        self.pending = keys;
        self.pending_mode = Some(mode);
    }

    /// Drop pending keys that no longer resolve to a live prefix after the
    /// registry changed (mapping added/removed/overridden).
    fn normalize_pending(&mut self) {
        if self.pending.is_empty() {
            self.pending_mode = None;
            return;
        }
        let Some(mode) = self.pending_mode else {
            self.clear_pending();
            return;
        };
        while !self.pending.is_empty() && !self.has_prefix(mode, &self.pending) {
            self.pending.pop();
            // If a shorter prefix is itself an exact mapping, pending cannot
            // wait there; drop the whole state so the caller re-resolves.
            if !self.pending.is_empty() && self.find_exact(mode, &self.pending).is_some() {
                self.clear_pending();
                return;
            }
        }
        if self.pending.is_empty() {
            self.pending_mode = None;
        }
    }

    /// Resolve one input key in the given mapping mode.
    ///
    /// Exact mappings dispatch immediately even if they are also prefixes of
    /// longer mappings. A non-exact prefix waits indefinitely for more keys.
    pub fn resolve(&mut self, mode: MapMode, key: KeyEvent, now: Instant) -> Resolution {
        let mut out = Vec::new();
        let mut matched_any = false;

        if self.pending_mode.is_some() && self.pending_mode != Some(mode) {
            let had_pending = !self.pending.is_empty();
            self.clear_pending();
            if had_pending && is_plain_backspace(&key) {
                // A stale prefix from another mode must be rewound/consumed,
                // never forwarded as an editing Backspace.
                return Resolution::Rewound;
            }
        }

        if !self.pending.is_empty() && self.pending_mode == Some(mode) && is_plain_backspace(&key) {
            self.pending.pop();
            while !self.pending.is_empty() && !self.has_prefix(mode, &self.pending) {
                self.pending.pop();
            }
            if self.pending.is_empty() {
                self.pending_mode = None;
            }
            return Resolution::Rewound;
        }

        let mut queue = VecDeque::new();
        queue.push_back(key);
        let mut expansions: u32 = 0;
        const MAX_EXPANSIONS: u32 = 500;

        while let Some(current) = queue.pop_front() {
            let candidate = if self.pending.is_empty() {
                vec![current]
            } else {
                let mut combined = self.pending.clone();
                combined.push(current);
                combined
            };

            if let Some(mapping) = self.find_exact(mode, &candidate) {
                self.pending.clear();
                self.pending_mode = None;
                matched_any = true;
                if mapping.recursive {
                    // A right-hand side that enters Ex command-line mode (`:...`)
                    // must keep its command text literal. Expanding those keys in
                    // the source mode would let Normal-mode mappings (such as a
                    // leader followed by a letter) corrupt the command line.
                    let enters_ex = matches!(mode, MapMode::Normal | MapMode::Visual)
                        && mapping.rhs.first().is_some_and(|key| {
                            matches!(key.code, KeyCode::Char(':'))
                                && !key.modifiers.ctrl
                                && !key.modifiers.alt
                        });
                    expansions = expansions.saturating_add(1);
                    if enters_ex || expansions > MAX_EXPANSIONS {
                        out.extend(mapping.rhs);
                    } else {
                        for rhs_key in mapping.rhs.iter().rev() {
                            queue.push_front(*rhs_key);
                        }
                    }
                } else {
                    out.extend(mapping.rhs);
                }
                continue;
            }

            if self.has_prefix(mode, &candidate) {
                self.set_pending(mode, candidate, now);
                continue;
            }

            if !self.pending.is_empty() {
                let is_explicit_cancel = matches!(key.code, KeyCode::Esc)
                    || (key.modifiers.ctrl
                        && !key.modifiers.alt
                        && matches!(key.code, KeyCode::Char('c' | 'C')));
                if is_explicit_cancel {
                    self.clear_pending();
                    return Resolution::Cancelled;
                }
                let pending = std::mem::take(&mut self.pending);
                self.pending_mode = None;
                out.extend(pending);
                queue.push_front(current);
                continue;
            }

            if out.is_empty() && !matched_any {
                return Resolution::Unmatched;
            }
            out.push(current);
        }

        if !self.pending.is_empty() && out.is_empty() {
            return Resolution::Pending;
        }
        if out.is_empty() && !matched_any {
            return Resolution::Unmatched;
        }
        Resolution::Emit(out)
    }

    /// Retained for API compatibility. Pending mapping prefixes are never
    /// flushed by an inactivity timer, so this returns no keys.
    pub fn flush_pending(&mut self, _mode: MapMode, _now: Instant) -> Vec<KeyEvent> {
        Vec::new()
    }

    /// Keys currently buffered as a pending mapping prefix.
    pub fn pending_keys(&self) -> &[KeyEvent] {
        &self.pending
    }

    /// Mode associated with the pending mapping prefix, if any.
    pub fn pending_mode(&self) -> Option<MapMode> {
        self.pending_mode
    }

    /// Kept for API compatibility; pending mappings have no timeout deadline.
    pub fn pending_deadline(&self) -> Option<Instant> {
        None
    }

    /// Discard pending mapping state (e.g. after leaving a mode).
    pub fn clear_pending(&mut self) {
        self.pending.clear();
        self.pending_mode = None;
    }
}

fn is_plain_backspace(key: &KeyEvent) -> bool {
    matches!(key.code, KeyCode::Backspace) && !key.modifiers.ctrl && !key.modifiers.alt
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum InputError {
    #[error("E15: Invalid key name: <{0}>")]
    UnknownKeyName(String),
    #[error("E227: mapping already exists or is invalid: {0}")]
    InvalidMapping(String),
}

fn consume_modifier_prefix(input: &str) -> Option<(Modifiers, &str)> {
    const PREFIXES: [(&str, u8); 8] = [
        ("ctrl-", 1),
        ("shift-", 2),
        ("alt-", 4),
        ("meta-", 4),
        ("c-", 1),
        ("s-", 2),
        ("a-", 4),
        ("m-", 4),
    ];
    for (prefix, bits) in PREFIXES {
        let Some(head) = input.get(..prefix.len()) else {
            continue;
        };
        if !head.eq_ignore_ascii_case(prefix) {
            continue;
        }
        let rest = input.get(prefix.len()..).unwrap_or("");
        let modifiers = Modifiers {
            ctrl: (bits & 1) != 0,
            alt: (bits & 4) != 0,
            shift: (bits & 2) != 0,
        };
        return Some((modifiers, rest));
    }
    None
}

fn single_char(input: &str) -> Option<char> {
    let mut chars = input.chars();
    let ch = chars.next()?;
    if chars.next().is_none() {
        Some(ch)
    } else {
        None
    }
}

fn parse_function_key(lower_name: &str) -> Option<u8> {
    let digits = lower_name.strip_prefix('f')?;
    let number: u8 = digits.parse().ok()?;
    if (1..=12).contains(&number) {
        Some(number)
    } else {
        None
    }
}

fn apply_modifiers(code: KeyCode, modifiers: Modifiers) -> KeyEvent {
    let mut code = code;
    let mut modifiers = modifiers;
    if code == KeyCode::Tab && modifiers.shift {
        code = KeyCode::BackTab;
        modifiers.shift = false;
    }
    if code == KeyCode::BackTab {
        modifiers.shift = false;
    }
    if let KeyCode::Char(mut ch) = code {
        if modifiers.shift {
            ch = ch.to_uppercase().next().unwrap_or(ch);
        }
        if modifiers.ctrl && ch.is_alphabetic() {
            ch = ch.to_lowercase().next().unwrap_or(ch);
        }
        code = KeyCode::Char(ch);
        modifiers.shift = false;
    }
    KeyEvent { code, modifiers }
}

fn parse_angle(inner: &str, leader: Option<KeyEvent>) -> Result<KeyEvent, InputError> {
    if inner.is_empty() {
        return Err(InputError::UnknownKeyName(String::new()));
    }
    let mut rest = inner;
    let mut modifiers = Modifiers::default();
    while let Some((prefix_mods, next)) = consume_modifier_prefix(rest) {
        modifiers.ctrl |= prefix_mods.ctrl;
        modifiers.alt |= prefix_mods.alt;
        modifiers.shift |= prefix_mods.shift;
        rest = next;
    }
    if rest.is_empty() {
        return Err(InputError::UnknownKeyName(inner.to_string()));
    }
    let lower = rest.to_ascii_lowercase();
    let code = match lower.as_str() {
        "esc" | "escape" => KeyCode::Esc,
        "cr" | "enter" | "return" => KeyCode::Enter,
        "space" => KeyCode::Char(' '),
        "tab" => KeyCode::Tab,
        "bs" | "backspace" => KeyCode::Backspace,
        "del" | "delete" => KeyCode::Delete,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" | "pgup" => KeyCode::PageUp,
        "pagedown" | "pgdown" | "pgdn" => KeyCode::PageDown,
        "insert" | "ins" => KeyCode::Insert,
        "lt" => KeyCode::Char('<'),
        "bar" => KeyCode::Char('|'),
        "leader" => {
            let Some(leader_key) = leader else {
                return Err(InputError::UnknownKeyName("Leader".to_string()));
            };
            let combined = Modifiers {
                ctrl: leader_key.modifiers.ctrl || modifiers.ctrl,
                alt: leader_key.modifiers.alt || modifiers.alt,
                shift: leader_key.modifiers.shift || modifiers.shift,
            };
            return Ok(apply_modifiers(leader_key.code, combined));
        }
        _ => {
            if let Some(function) = parse_function_key(&lower) {
                KeyCode::F(function)
            } else if let Some(ch) = single_char(rest) {
                KeyCode::Char(ch)
            } else {
                return Err(InputError::UnknownKeyName(inner.to_string()));
            }
        }
    };
    Ok(apply_modifiers(code, modifiers))
}

pub fn parse_key_notation(
    spec: &str,
    leader: Option<KeyEvent>,
) -> Result<Vec<KeyEvent>, InputError> {
    let mut keys = Vec::new();
    let mut rest = spec;
    while let Some(ch) = rest.chars().next() {
        if ch == '<' {
            let after = rest.get(1..).unwrap_or("");
            if let Some((inner, tail)) = after.split_once('>') {
                keys.push(parse_angle(inner, leader)?);
                rest = tail;
            } else {
                keys.push(KeyEvent::char('<'));
                rest = after;
            }
        } else {
            keys.push(KeyEvent::char(ch));
            rest = rest.get(ch.len_utf8()..).unwrap_or("");
        }
    }
    Ok(keys)
}

fn format_modifiers(modifiers: Modifiers, include_shift: bool) -> String {
    let mut out = String::new();
    if modifiers.ctrl {
        out.push_str("C-");
    }
    if include_shift && modifiers.shift {
        out.push_str("S-");
    }
    if modifiers.alt {
        out.push_str("A-");
    }
    out
}

fn format_char_event(ch: char, modifiers: Modifiers) -> String {
    let modifier_text = format_modifiers(modifiers, modifiers.shift);
    let needs_name = ch == ' ' || ch == '<';
    if modifier_text.is_empty() && !needs_name {
        return ch.to_string();
    }
    let base = match ch {
        ' ' => "Space".to_string(),
        '<' => "lt".to_string(),
        other => other.to_string(),
    };
    format!("<{modifier_text}{base}>")
}

fn special_key_name(code: KeyCode) -> Option<(String, bool)> {
    match code {
        KeyCode::Enter => Some(("CR".to_string(), false)),
        KeyCode::Esc => Some(("Esc".to_string(), false)),
        KeyCode::Tab => Some(("Tab".to_string(), false)),
        KeyCode::BackTab => Some(("Tab".to_string(), true)),
        KeyCode::Backspace => Some(("BS".to_string(), false)),
        KeyCode::Delete => Some(("Del".to_string(), false)),
        KeyCode::Insert => Some(("Insert".to_string(), false)),
        KeyCode::Up => Some(("Up".to_string(), false)),
        KeyCode::Down => Some(("Down".to_string(), false)),
        KeyCode::Left => Some(("Left".to_string(), false)),
        KeyCode::Right => Some(("Right".to_string(), false)),
        KeyCode::Home => Some(("Home".to_string(), false)),
        KeyCode::End => Some(("End".to_string(), false)),
        KeyCode::PageUp => Some(("PageUp".to_string(), false)),
        KeyCode::PageDown => Some(("PageDown".to_string(), false)),
        KeyCode::F(n) => Some((format!("F{n}"), false)),
        KeyCode::Char(_) => None,
    }
}

pub fn format_key_event(key: &KeyEvent) -> String {
    if let KeyCode::Char(ch) = key.code {
        return format_char_event(ch, key.modifiers);
    }
    let Some((base, implicit_shift)) = special_key_name(key.code) else {
        return String::new();
    };
    let modifiers = format_modifiers(key.modifiers, key.modifiers.shift || implicit_shift);
    format!("<{modifiers}{base}>")
}

pub fn format_keys(keys: &[KeyEvent]) -> String {
    keys.iter().map(format_key_event).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn keys(spec: &str) -> Vec<KeyEvent> {
        parse_key_notation(spec, Some(KeyEvent::char(' '))).unwrap()
    }

    #[test]
    fn pending_prefix_never_expires_and_exact_mapping_wins_deterministically() {
        let mut engine = MappingEngine::new();
        engine.set_timeout_ms(10);
        engine
            .set_mapping(MapMode::Normal, keys(" go"), keys(":echo go<CR>"), false)
            .unwrap();
        engine
            .set_mapping(MapMode::Normal, keys(" gol"), keys(":echo gol<CR>"), false)
            .unwrap();
        let start = Instant::now();
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char(' '), start),
            Resolution::Pending
        );
        // Far beyond the old timeout, the prefix stays pending.
        let later = start + Duration::from_secs(30);
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char('g'), start),
            Resolution::Pending
        );
        assert!(engine.flush_pending(MapMode::Normal, later).is_empty());
        assert_eq!(engine.pending_keys(), &keys(" g")[..]);
        // Exact mapping ' go' commits immediately; it is also a prefix of ' gol'.
        let resolved = engine.resolve(MapMode::Normal, KeyEvent::char('o'), later);
        assert_eq!(resolved, Resolution::Emit(keys(":echo go<CR>")));
        assert!(engine.pending_keys().is_empty());
    }

    #[test]
    fn escape_cancels_pending_prefix_without_forwarding() {
        let mut engine = MappingEngine::new();
        engine
            .set_mapping(MapMode::Normal, keys(" ff"), keys(":w<CR>"), false)
            .unwrap();
        let now = Instant::now();
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char(' '), now),
            Resolution::Pending
        );
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::plain(KeyCode::Esc), now),
            Resolution::Cancelled
        );
        assert!(engine.pending_keys().is_empty());
        // Esc with no pending prefix remains a normal key.
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::plain(KeyCode::Esc), now),
            Resolution::Unmatched
        );
    }

    #[test]
    fn backspace_rewinds_pending_prefixes_and_preserves_normal_backspace() {
        let mut engine = MappingEngine::new();
        engine
            .set_mapping(MapMode::Normal, keys(" ff"), keys(":w<CR>"), false)
            .unwrap();
        engine
            .set_mapping(MapMode::Normal, keys(" fg"), keys(":q<CR>"), false)
            .unwrap();
        let now = Instant::now();
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char(' '), now),
            Resolution::Pending
        );
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char('f'), now),
            Resolution::Pending
        );
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::plain(KeyCode::Backspace), now),
            Resolution::Rewound
        );
        assert_eq!(engine.pending_keys(), &keys(" ")[..]);
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::plain(KeyCode::Backspace), now),
            Resolution::Rewound
        );
        assert!(engine.pending_keys().is_empty());
        assert_eq!(engine.pending_mode(), None);
        // Backspace with no active prefix is a normal key again.
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::plain(KeyCode::Backspace), now),
            Resolution::Unmatched
        );
    }

    #[test]
    fn backspace_rewinds_pending_mappings_in_every_mode_and_never_forwards_keys() {
        let now = Instant::now();
        for mode in [
            MapMode::Normal,
            MapMode::Insert,
            MapMode::Visual,
            MapMode::Cmdline,
            MapMode::Terminal,
        ] {
            let mut engine = MappingEngine::new();
            engine
                .set_mapping(mode, keys("jk"), keys("<Esc>"), false)
                .unwrap();
            assert_eq!(
                engine.resolve(mode, KeyEvent::char('j'), now),
                Resolution::Pending
            );
            assert_eq!(
                engine.resolve(mode, KeyEvent::plain(KeyCode::Backspace), now),
                Resolution::Rewound
            );
            assert!(engine.pending_keys().is_empty());
            // Now that no prefix is active, Backspace is ordinary input again.
            assert_eq!(
                engine.resolve(mode, KeyEvent::plain(KeyCode::Backspace), now),
                Resolution::Unmatched
            );
        }
    }

    #[test]
    fn mapping_removal_drops_only_invalidated_pending_prefixes() {
        let mut engine = MappingEngine::new();
        engine
            .set_mapping(MapMode::Normal, keys(" ff"), keys(":w<CR>"), false)
            .unwrap();
        engine
            .set_mapping(MapMode::Normal, keys(" fg"), keys(":q<CR>"), false)
            .unwrap();
        let now = Instant::now();
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::char(' '), now),
            Resolution::Pending
        );
        engine.remove_mapping(MapMode::Normal, &keys(" fg"));
        assert_eq!(engine.pending_keys(), &keys(" ")[..]);
        engine.remove_mapping(MapMode::Normal, &keys(" ff"));
        assert!(engine.pending_keys().is_empty());
    }
    #[test]
    fn stale_mode_backspace_is_rewound_not_forwarded() {
        let mut engine = MappingEngine::new();
        engine
            .set_mapping(MapMode::Insert, keys("jk"), keys("<Esc>"), false)
            .unwrap();
        let now = Instant::now();
        assert_eq!(
            engine.resolve(MapMode::Insert, KeyEvent::char('j'), now),
            Resolution::Pending
        );
        // A key resolved in the wrong mode clears the stale prefix and a
        // Backspace must be consumed, never forwarded as editing input.
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::plain(KeyCode::Backspace), now),
            Resolution::Rewound
        );
        assert!(engine.pending_keys().is_empty());
        assert_eq!(engine.pending_mode(), None);
    }

    #[test]
    fn mapping_origin_tracks_layers_and_extension_cleanup_preserves_others() {
        let mut engine = MappingEngine::new();
        engine
            .set_builtin_mapping(
                MapMode::Normal,
                keys("gx"),
                keys(":echo builtin<CR>"),
                false,
                "Builtin",
            )
            .unwrap();
        engine
            .set_config_mapping(
                MapMode::Normal,
                keys("cy"),
                keys(":echo config<CR>"),
                false,
                Some("Config".to_string()),
            )
            .unwrap();
        engine
            .set_mapping_with_description(
                MapMode::Normal,
                keys("rz"),
                keys(":echo runtime<CR>"),
                false,
                Some("Runtime".to_string()),
            )
            .unwrap();
        engine
            .set_extension_mapping(
                "demo",
                MapMode::Normal,
                keys("ex"),
                keys(":echo ext<CR>"),
                false,
                Some("Extension: demo".to_string()),
            )
            .unwrap();
        engine
            .set_extension_mapping(
                "other",
                MapMode::Normal,
                keys("oy"),
                keys(":echo other<CR>"),
                false,
                Some("Extension: other".to_string()),
            )
            .unwrap();
        let origin = |engine: &MappingEngine, lhs: &str| {
            engine
                .mappings()
                .iter()
                .find(|m| m.mode == MapMode::Normal && format_keys(&m.lhs) == lhs)
                .and_then(|m| engine.mapping_origin(m.mode, &m.lhs))
        };
        assert_eq!(origin(&engine, "gx"), Some(MappingOrigin::Builtin));
        assert_eq!(origin(&engine, "cy"), Some(MappingOrigin::Config));
        assert_eq!(origin(&engine, "rz"), Some(MappingOrigin::Runtime));
        assert_eq!(
            origin(&engine, "ex"),
            Some(MappingOrigin::Extension("demo".to_string()))
        );
        assert_eq!(
            origin(&engine, "oy"),
            Some(MappingOrigin::Extension("other".to_string()))
        );

        // Removing only the demo extension keeps the other extension and all
        // explicit layers.
        assert_eq!(engine.remove_extension_mappings(Some("demo")), 1);
        assert_eq!(origin(&engine, "ex"), None);
        assert_eq!(
            origin(&engine, "oy"),
            Some(MappingOrigin::Extension("other".to_string()))
        );
        assert_eq!(origin(&engine, "gx"), Some(MappingOrigin::Builtin));
        assert_eq!(origin(&engine, "cy"), Some(MappingOrigin::Config));
        assert_eq!(origin(&engine, "rz"), Some(MappingOrigin::Runtime));

        // Removing all extensions keeps builtin/config/runtime effective.
        assert_eq!(engine.remove_extension_mappings(None), 1);
        assert_eq!(origin(&engine, "oy"), None);
        assert_eq!(origin(&engine, "gx"), Some(MappingOrigin::Builtin));
        assert_eq!(origin(&engine, "cy"), Some(MappingOrigin::Config));
        assert_eq!(origin(&engine, "rz"), Some(MappingOrigin::Runtime));
    }
}
