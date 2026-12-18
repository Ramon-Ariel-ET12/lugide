//! Which-key style keymap hint computation derived from the live mapping registry
//! and native editor prefixes.

use crate::editor::{Operator, Pending};
use crate::{Editor, Mode};
use lugide_input::{format_key_event, format_keys, KeyEvent, MapMode, Mapping, MappingEngine};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyHintEntry {
    /// Next key to press from the current pending prefix (already formatted).
    pub next_key: String,
    /// Full left-hand side after the pending prefix.
    pub remaining: String,
    /// Human description (mapping description or RHS display).
    pub description: String,
    /// True when pressing this key opens a nested mapping group.
    pub group: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyHintState {
    pub mode: MapMode,
    pub prefix: String,
    pub entries: Vec<KeyHintEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MappingConflict {
    pub mode: MapMode,
    pub first: String,
    pub second: String,
    pub reason: String,
}

/// Compute hints for the current pending key prefix using actual mappings.
/// Returns `None` when there is no pending prefix or no mapping can match it.
pub fn compute_key_hints(
    mode: MapMode,
    pending: &[KeyEvent],
    mappings: &[Mapping],
) -> Option<KeyHintState> {
    if pending.is_empty() {
        return None;
    }
    let mut candidates: Vec<&Mapping> = mappings
        .iter()
        .filter(|mapping| {
            mapping.mode == mode
                && mapping.lhs.len() > pending.len()
                && mapping.lhs.starts_with(pending)
        })
        .collect();
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by_key(|mapping| format_keys(&mapping.lhs));

    let mut groups: BTreeMap<String, Vec<&Mapping>> = BTreeMap::new();
    for mapping in candidates {
        let next_key = format_key_event(&mapping.lhs[pending.len()]);
        groups.entry(next_key).or_default().push(mapping);
    }
    let mut entries = Vec::new();
    for (next_key, group) in groups {
        let exact = group
            .iter()
            .copied()
            .find(|mapping| mapping.lhs.len() == pending.len() + 1);
        let has_deeper = group
            .iter()
            .any(|mapping| mapping.lhs.len() > pending.len() + 1);
        if let Some(mapping) = exact {
            entries.push(KeyHintEntry {
                next_key: next_key.clone(),
                remaining: format_keys(&mapping.lhs[pending.len()..]),
                description: mapping_description(mapping),
                group: has_deeper,
            });
        } else {
            let first = group[0];
            let owned_descriptions: Vec<String> = group
                .iter()
                .map(|mapping| mapping_description_owned(mapping))
                .collect();
            let descriptions: Vec<&str> = owned_descriptions.iter().map(String::as_str).collect();
            let description = format!("+{}", group_label(&descriptions));
            entries.push(KeyHintEntry {
                next_key,
                remaining: format_keys(&first.lhs[pending.len()..]),
                description,
                group: true,
            });
        }
    }
    if entries.is_empty() {
        return None;
    }
    Some(KeyHintState {
        mode,
        prefix: format_keys(pending),
        entries,
    })
}

/// Native editor root-level bindings that are dispatched directly by the
/// editor rather than through `MappingEngine`. This single catalogue backs both
/// the root discovery catalogue and (for prefix continuations) the pending
/// operator/prefix hints below, so native discovery is not maintained as a
/// separate renderer-only list.
struct NativeRootBinding {
    mode: MapMode,
    key: &'static str,
    description: &'static str,
    group: bool,
}

const NORMAL_NATIVE_ROOT: &[NativeRootBinding] = &[
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "<C-w>",
        description: "Window management",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "g",
        description: "g motions",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "z",
        description: "Viewport and folds",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "d",
        description: "Delete operator",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "c",
        description: "Change operator",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "y",
        description: "Yank operator",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "\"",
        description: "Register prefix",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "f",
        description: "Find character forward",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "F",
        description: "Find character backward",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "t",
        description: "Till character forward",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "T",
        description: "Till character backward",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "r",
        description: "Replace character",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "q",
        description: "Record macro",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "@",
        description: "Replay macro",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "v",
        description: "Enter Visual mode",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "V",
        description: "Enter Visual line mode",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "<C-v>",
        description: "Enter Visual block mode",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "i",
        description: "Insert before cursor",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "I",
        description: "Insert at first non-blank",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "a",
        description: "Insert after cursor",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "A",
        description: "Insert at line end",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "o",
        description: "Open line below",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "O",
        description: "Open line above",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "R",
        description: "Replace mode",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "x",
        description: "Delete character",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "X",
        description: "Delete character before",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "s",
        description: "Substitute character",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "p",
        description: "Paste after",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "P",
        description: "Paste before",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "u",
        description: "Undo",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "<C-r>",
        description: "Redo",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: ":",
        description: "Command line",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "/",
        description: "Search forward",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "?",
        description: "Search backward",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "n",
        description: "Repeat search",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "N",
        description: "Repeat search backward",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "*",
        description: "Search word forward",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "#",
        description: "Search word backward",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: ".",
        description: "Repeat last change",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "J",
        description: "Join lines",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "Y",
        description: "Yank to end of line",
        group: false,
    },
];

const VISUAL_NATIVE_ROOT: &[NativeRootBinding] = &[
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "g",
        description: "g motions",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "\"",
        description: "Register prefix",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "f",
        description: "Find character forward",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "F",
        description: "Find character backward",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "t",
        description: "Till character forward",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "T",
        description: "Till character backward",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "i",
        description: "Inside text object",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "a",
        description: "Around text object",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "r",
        description: "Replace character",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "z",
        description: "Center cursor",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "v",
        description: "Visual character mode",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "V",
        description: "Visual line mode",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "<C-v>",
        description: "Visual block mode",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "o",
        description: "Swap selection end",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "O",
        description: "Swap block corner",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "d",
        description: "Delete selection",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "x",
        description: "Delete selection",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "c",
        description: "Change selection",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "s",
        description: "Change selection",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "y",
        description: "Yank selection",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "p",
        description: "Paste over selection",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "P",
        description: "Paste before selection",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "~",
        description: "Toggle case",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: ":",
        description: "Command line for selection",
        group: false,
    },
];

const INSERT_NATIVE_ROOT: &[NativeRootBinding] = &[
    NativeRootBinding {
        mode: MapMode::Insert,
        key: "<C-r>",
        description: "Insert register",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Insert,
        key: "<C-w>",
        description: "Delete word backward",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Insert,
        key: "<C-u>",
        description: "Delete to line start",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Insert,
        key: "<C-h>",
        description: "Move left",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Insert,
        key: "<C-j>",
        description: "Move down",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Insert,
        key: "<C-k>",
        description: "Move up",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Insert,
        key: "<C-c>",
        description: "Exit insert mode",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Insert,
        key: "<C-[>",
        description: "Exit insert mode",
        group: false,
    },
];

const GLOBAL_NATIVE_ROOT: &[NativeRootBinding] = &[NativeRootBinding {
    mode: MapMode::Normal,
    key: "<C-\\>",
    description: "Toggle floating terminal",
    group: false,
}];

fn native_root_bindings(mode: MapMode) -> Vec<(&'static str, &'static str, bool)> {
    let table = match mode {
        MapMode::Normal => NORMAL_NATIVE_ROOT,
        MapMode::Visual => VISUAL_NATIVE_ROOT,
        MapMode::Insert => INSERT_NATIVE_ROOT,
        MapMode::Cmdline | MapMode::Terminal => &[],
    };
    let mut out: Vec<(&'static str, &'static str, bool)> = table
        .iter()
        .filter(|binding| binding.mode == mode)
        .map(|binding| (binding.key, binding.description, binding.group))
        .collect();
    // The global terminal toggle is an application shortcut in every mode;
    // built-ins also register it in the mapping registry. Discovery adds the
    // native fallback and deduplicates when the registry exposes the same key.
    out.push((
        GLOBAL_NATIVE_ROOT[0].key,
        GLOBAL_NATIVE_ROOT[0].description,
        GLOBAL_NATIVE_ROOT[0].group,
    ));
    out
}

/// Native root-level bindings applicable in `mode`, formatted as hint entries.
/// Used by the unified discovery interface and directly testable without a
/// renderer.
pub fn native_root_key_hints(mode: MapMode) -> Vec<KeyHintEntry> {
    native_root_bindings(mode)
        .into_iter()
        .map(|(key, description, group)| KeyHintEntry {
            next_key: key.to_string(),
            remaining: key.to_string(),
            description: description.to_string(),
            group,
        })
        .collect()
}

/// Root Which-Key catalogue: all effective top-level keys for the current mode,
/// merging the live MappingEngine effective mappings with native editor root
/// bindings. Effective registered mappings take precedence for the same key
/// (single deduplicated entry); native entries fill keys not registered.
pub fn compute_root_key_hints(mode: MapMode, mappings: &[Mapping]) -> Option<KeyHintState> {
    compute_root_key_hints_with_leader(mode, mappings, None)
}

/// Variant that labels the configured leader group accurately at the root.
pub fn compute_root_key_hints_with_leader(
    mode: MapMode,
    mappings: &[Mapping],
    leader: Option<KeyEvent>,
) -> Option<KeyHintState> {
    let mut entries: BTreeMap<String, KeyHintEntry> = BTreeMap::new();
    let mut native_groups: BTreeMap<String, (String, bool)> = BTreeMap::new();
    for entry in native_root_key_hints(mode) {
        native_groups.insert(
            entry.next_key.clone(),
            (entry.description.clone(), entry.group),
        );
        entries.insert(entry.next_key.clone(), entry);
    }

    let mut candidates: Vec<&Mapping> = mappings
        .iter()
        .filter(|mapping| mapping.mode == mode && !mapping.lhs.is_empty())
        .collect();
    candidates.sort_by_key(|mapping| format_keys(&mapping.lhs));
    let mut groups: BTreeMap<String, Vec<&Mapping>> = BTreeMap::new();
    for mapping in candidates {
        let next_key = format_key_event(&mapping.lhs[0]);
        groups.entry(next_key).or_default().push(mapping);
    }
    for (next_key, group) in groups {
        let exact = group.iter().copied().find(|mapping| mapping.lhs.len() == 1);
        let has_deeper = group.iter().any(|mapping| mapping.lhs.len() > 1);
        let mapping_entry = if let Some(mapping) = exact {
            KeyHintEntry {
                next_key: next_key.clone(),
                remaining: format_keys(&mapping.lhs),
                description: mapping_description(mapping),
                group: has_deeper,
            }
        } else {
            let first = group[0];
            let owned: Vec<String> = group
                .iter()
                .map(|mapping| mapping_description_owned(mapping))
                .collect();
            let descriptions: Vec<&str> = owned.iter().map(String::as_str).collect();
            let is_leader = leader.is_some_and(|key| key == first.lhs[0]);
            let description = if is_leader {
                "Leader mappings".to_string()
            } else if let Some((native_description, true)) = native_groups.get(&next_key) {
                // Keep the accurate native group label when a user mapping
                // layers extra continuations under an existing native prefix.
                native_description.clone()
            } else {
                format!("+{}", group_label(&descriptions))
            };
            KeyHintEntry {
                next_key: next_key.clone(),
                remaining: format_keys(&first.lhs),
                description,
                group: true,
            }
        };
        // Effective mapping wins for this key, avoiding duplicates between
        // native discovery and registered layers.
        entries.insert(next_key, mapping_entry);
    }

    if entries.is_empty() {
        return None;
    }
    Some(KeyHintState {
        mode,
        prefix: "(root)".to_string(),
        entries: entries.into_values().collect(),
    })
}

fn editor_map_mode(editor: &Editor) -> MapMode {
    match editor.mode() {
        Mode::Normal => MapMode::Normal,
        Mode::Visual(_) => MapMode::Visual,
        Mode::Insert | Mode::Replace => MapMode::Insert,
        Mode::CommandLine => MapMode::Cmdline,
        Mode::Terminal => MapMode::Terminal,
    }
}

/// Unified Which-Key discovery entry point used by the app and tests.
///
/// It consumes the actual effective `MappingEngine` registry plus the native
/// editor prefix/root discovery source, with no renderer-side mapping list.
/// - a pending mapping sequence shows its live registered continuations;
/// - an active native prefix/operator shows its native continuations;
/// - the root view (after Backspace rewinds everything) shows the complete
///   applicable root catalogue for the current mode.
pub fn discover_key_hints(
    editor: &Editor,
    mappings: &MappingEngine,
    root_view: bool,
) -> Option<KeyHintState> {
    let mode = editor_map_mode(editor);
    if !mappings.pending_keys().is_empty() && mappings.pending_mode() == Some(mode) {
        if let Some(hints) = compute_key_hints(mode, mappings.pending_keys(), mappings.mappings()) {
            return Some(hints);
        }
    }
    if let Some(native) = compute_editor_key_hints(editor) {
        return Some(native);
    }
    if root_view {
        return compute_root_key_hints_with_leader(mode, mappings.mappings(), mappings.leader());
    }
    None
}

fn mapping_description_owned(mapping: &Mapping) -> String {
    mapping
        .description
        .clone()
        .unwrap_or_else(|| format_keys(&mapping.rhs))
}

fn mapping_description(mapping: &Mapping) -> String {
    mapping_description_owned(mapping)
}

fn group_label(descriptions: &[&str]) -> String {
    let mut words: Option<Vec<String>> = None;
    for desc in descriptions {
        let own: Vec<String> = desc
            .split_whitespace()
            .map(|word| word.to_ascii_lowercase())
            .collect();
        words = Some(match words {
            None => own,
            Some(existing) => {
                let mut common = Vec::new();
                for (a, b) in existing.iter().zip(own.iter()) {
                    if a == b {
                        common.push(a.clone());
                    } else {
                        break;
                    }
                }
                common
            }
        });
    }
    let common = words.unwrap_or_default();
    if common.is_empty() {
        "group".to_string()
    } else {
        common.join(" ")
    }
}

fn native_entry(key: &str, description: &str) -> KeyHintEntry {
    KeyHintEntry {
        next_key: key.to_string(),
        remaining: key.to_string(),
        description: description.to_string(),
        group: false,
    }
}

fn native_hints(mode: MapMode, prefix: Vec<KeyEvent>, entries: Vec<KeyHintEntry>) -> KeyHintState {
    KeyHintState {
        mode,
        prefix: format_keys(&prefix),
        entries,
    }
}

fn operator_char(operator: Operator) -> char {
    match operator {
        Operator::Delete => 'd',
        Operator::Change => 'c',
        Operator::Yank => 'y',
    }
}

fn operator_pending_entries(operator: Operator) -> Vec<KeyHintEntry> {
    let op = operator_char(operator);
    let line_desc = match operator {
        Operator::Delete => "Delete line",
        Operator::Change => "Change line",
        Operator::Yank => "Yank line",
    };
    vec![
        native_entry(&op.to_string(), line_desc),
        native_entry("w", "Word forward"),
        native_entry("W", "WORD forward"),
        native_entry("b", "Word backward"),
        native_entry("B", "WORD backward"),
        native_entry("e", "Word end"),
        native_entry("E", "WORD end"),
        native_entry("0", "Line start"),
        native_entry("^", "First non-blank"),
        native_entry("$", "Line end"),
        native_entry("h", "Character left"),
        native_entry("j", "Line down"),
        native_entry("k", "Line up"),
        native_entry("l", "Character right"),
        native_entry("G", "Go to line"),
        native_entry("H", "Screen top"),
        native_entry("M", "Screen middle"),
        native_entry("L", "Screen bottom"),
        native_entry("{", "Paragraph backward"),
        native_entry("}", "Paragraph forward"),
        native_entry("i", "Inside text object"),
        native_entry("a", "Around text object"),
        native_entry("g", "g motions"),
        native_entry("f", "Find character forward"),
        native_entry("F", "Find character backward"),
        native_entry("t", "Till character forward"),
        native_entry("T", "Till character backward"),
        native_entry(";", "Repeat find"),
        native_entry(",", "Repeat find reversed"),
    ]
}

fn text_object_entries() -> Vec<KeyHintEntry> {
    vec![
        native_entry("w", "Word"),
        native_entry("\"", "Double-quoted string"),
        native_entry("'", "Single-quoted string"),
        native_entry("`", "Backtick string"),
        native_entry("(", "Parentheses"),
        native_entry(")", "Parentheses"),
        native_entry("b", "Parentheses"),
        native_entry("[", "Brackets"),
        native_entry("]", "Brackets"),
        native_entry("{", "Braces"),
        native_entry("}", "Braces"),
        native_entry("B", "Braces"),
        native_entry("<", "Angle brackets"),
        native_entry(">", "Angle brackets"),
    ]
}

fn window_pending_entries() -> Vec<KeyHintEntry> {
    vec![
        native_entry("w", "Next window"),
        native_entry("p", "Previous window"),
        native_entry("h", "Focus left"),
        native_entry("j", "Focus down"),
        native_entry("k", "Focus up"),
        native_entry("l", "Focus right"),
        native_entry("c", "Close window"),
        native_entry("q", "Close window"),
        native_entry("o", "Close other windows"),
        native_entry("s", "Split horizontally"),
        native_entry("v", "Split vertically"),
        native_entry("+", "Increase height"),
        native_entry("-", "Decrease height"),
        native_entry(">", "Increase width"),
        native_entry("<", "Decrease width"),
        native_entry("=", "Equalize windows"),
        native_entry("Left", "Focus left"),
        native_entry("Right", "Focus right"),
        native_entry("Up", "Focus up"),
        native_entry("Down", "Focus down"),
    ]
}

fn g_pending_entries(visual: bool) -> Vec<KeyHintEntry> {
    if visual {
        vec![native_entry("g", "Go to first line / count")]
    } else {
        vec![
            native_entry("g", "Go to first line / count"),
            native_entry("J", "Join lines without space"),
            native_entry("j", "Move down visual row"),
            native_entry("k", "Move up visual row"),
        ]
    }
}

fn z_pending_entries(fold_enabled: bool) -> Vec<KeyHintEntry> {
    let mut entries = vec![
        native_entry("z", "Center cursor"),
        native_entry("t", "Scroll cursor to top"),
        native_entry("b", "Scroll cursor to bottom"),
    ];
    if fold_enabled {
        entries.extend([
            native_entry("a", "Toggle fold"),
            native_entry("o", "Open fold"),
            native_entry("c", "Close fold"),
            native_entry("R", "Open all folds"),
            native_entry("M", "Close all folds"),
            native_entry("j", "Next fold"),
            native_entry("k", "Previous fold"),
        ]);
    }
    entries
}

/// Compute key hints for native editor prefixes that are not custom mappings.
///
/// Covers window management (`Ctrl+w`), `g`/`z` prefixes, operator-pending
/// motions/text objects, text-object selection, and insert register selection.
/// Standalone keys with no continuation return `None`.
pub fn compute_editor_key_hints(editor: &Editor) -> Option<KeyHintState> {
    let mode = match editor.mode() {
        Mode::Normal => MapMode::Normal,
        Mode::Visual(_) => MapMode::Visual,
        Mode::Insert | Mode::Replace => MapMode::Insert,
        Mode::CommandLine => MapMode::Cmdline,
        Mode::Terminal => MapMode::Terminal,
    };
    let fold_enabled = editor
        .effective_options(editor.active_window_id())
        .foldenable;
    let operator = editor.input.operator.as_ref().map(|pending| pending.op);
    match &editor.input.pending {
        Pending::Window => Some(native_hints(
            MapMode::Normal,
            vec![KeyEvent::ctrl('w')],
            window_pending_entries(),
        )),
        Pending::G => {
            let visual = matches!(editor.mode(), Mode::Visual(_));
            let mut prefix = Vec::new();
            if let Some(op) = operator {
                prefix.push(KeyEvent::char(operator_char(op)));
            }
            prefix.push(KeyEvent::char('g'));
            Some(native_hints(mode, prefix, g_pending_entries(visual)))
        }
        Pending::Z => Some(native_hints(
            MapMode::Normal,
            vec![KeyEvent::char('z')],
            z_pending_entries(fold_enabled),
        )),
        Pending::InsertRegister => Some(native_hints(
            MapMode::Insert,
            vec![KeyEvent::ctrl('r')],
            vec![
                native_entry("a-z", "Insert named register"),
                native_entry("0-9", "Insert numbered register"),
                native_entry("+", "Insert system clipboard"),
                native_entry("*", "Insert selection clipboard"),
            ],
        )),
        Pending::TextObject { around } => {
            let mut prefix = Vec::new();
            if let Some(op) = operator {
                prefix.push(KeyEvent::char(operator_char(op)));
            }
            prefix.push(KeyEvent::char(if *around { 'a' } else { 'i' }));
            Some(native_hints(mode, prefix, text_object_entries()))
        }
        Pending::Find { forward, till } => {
            let find_key = match (*forward, *till) {
                (true, false) => 'f',
                (false, false) => 'F',
                (true, true) => 't',
                (false, true) => 'T',
            };
            let mut prefix = Vec::new();
            if let Some(op) = operator {
                prefix.push(KeyEvent::char(operator_char(op)));
            }
            prefix.push(KeyEvent::char(find_key));
            let description = match (*forward, *till) {
                (true, false) => "Type a character to find forward",
                (false, false) => "Type a character to find backward",
                (true, true) => "Type a character to find before",
                (false, true) => "Type a character to find after",
            };
            Some(native_hints(
                mode,
                prefix,
                vec![native_entry("<char>", description)],
            ))
        }
        Pending::ReplaceChar => Some(native_hints(
            mode,
            vec![KeyEvent::char('r')],
            vec![native_entry("<char>", "Replacement character")],
        )),
        Pending::Register => Some(native_hints(
            mode,
            vec![KeyEvent::char('"')],
            vec![
                native_entry("a-z", "Named register"),
                native_entry("A-Z", "Append to named register"),
                native_entry("0-9", "Numbered register"),
                native_entry("+", "System clipboard register"),
                native_entry("*", "Selection clipboard register"),
                native_entry("_", "Black-hole register"),
                native_entry("-", "Small-delete register"),
                native_entry("\"", "Unnamed register"),
            ],
        )),
        Pending::MacroRecord => Some(native_hints(
            MapMode::Normal,
            vec![KeyEvent::char('q')],
            vec![native_entry("a-z", "Record macro in register")],
        )),
        Pending::MacroReplay => Some(native_hints(
            MapMode::Normal,
            vec![KeyEvent::char('@')],
            vec![
                native_entry("a-z", "Replay macro from register"),
                native_entry("@", "Repeat most recent macro"),
            ],
        )),
        Pending::TerminalEscape => None,
        Pending::None => operator.map(|op| {
            native_hints(
                MapMode::Normal,
                vec![KeyEvent::char(operator_char(op))],
                operator_pending_entries(op),
            )
        }),
    }
}

/// Compute hints for the current pending key prefix using actual mappings.
/// Returns `None` when there is no pending prefix or no mapping can match it.
pub fn find_mapping_conflicts(mappings: &[Mapping]) -> Vec<MappingConflict> {
    let mut conflicts = Vec::new();
    for (i, first) in mappings.iter().enumerate() {
        for second in mappings.iter().skip(i + 1) {
            if first.mode != second.mode {
                continue;
            }
            if first.lhs == second.lhs {
                conflicts.push(MappingConflict {
                    mode: first.mode,
                    first: format_keys(&first.lhs),
                    second: format_keys(&second.lhs),
                    reason: "duplicate mapping".to_string(),
                });
            } else if first.lhs.starts_with(&second.lhs) || second.lhs.starts_with(&first.lhs) {
                let (short, long) = if first.lhs.len() < second.lhs.len() {
                    (&first.lhs, &second.lhs)
                } else {
                    (&second.lhs, &first.lhs)
                };
                if long.starts_with(short) && long.len() > short.len() {
                    conflicts.push(MappingConflict {
                        mode: first.mode,
                        first: format_keys(short),
                        second: format_keys(long),
                        reason: "longer mapping waits after shorter complete mapping".to_string(),
                    });
                }
            }
        }
    }
    conflicts
}

#[cfg(test)]
mod tests {
    use super::*;
    use lugide_config::Options;
    use lugide_input::{KeyCode, KeyEvent};

    fn mapping(mode: MapMode, lhs: &str, rhs: &str, desc: &str) -> Mapping {
        Mapping {
            mode,
            lhs: lhs.chars().map(KeyEvent::char).collect(),
            rhs: rhs.chars().map(KeyEvent::char).collect(),
            recursive: false,
            description: Some(desc.to_string()),
            builtin: true,
        }
    }

    #[test]
    fn hints_come_from_live_mappings_and_group_nested_prefixes() {
        let mappings = vec![
            mapping(MapMode::Normal, " ff", ":FindFiles<CR>", "Find files"),
            mapping(
                MapMode::Normal,
                " fb",
                ":FindBuffers<CR>",
                "Find open buffers",
            ),
            mapping(
                MapMode::Normal,
                " ?",
                ":Keymaps<CR>",
                "Show available keymaps",
            ),
        ];
        let hints = compute_key_hints(MapMode::Normal, &[KeyEvent::char(' ')], &mappings).unwrap();
        assert_eq!(hints.entries.len(), 2);
        assert_eq!(hints.entries[0].next_key, "?");
        assert!(!hints.entries[0].group);
        assert_eq!(hints.entries[1].next_key, "f");
        assert!(hints.entries[1].group);
        assert_eq!(hints.entries[1].description, "+find");

        let nested = compute_key_hints(
            MapMode::Normal,
            &[KeyEvent::char(' '), KeyEvent::char('f')],
            &mappings,
        )
        .unwrap();
        assert_eq!(nested.entries.len(), 2);
        let files = nested
            .entries
            .iter()
            .find(|entry| entry.next_key == "f")
            .expect("files entry");
        assert_eq!(files.description, "Find files");
        let buffers = nested
            .entries
            .iter()
            .find(|entry| entry.next_key == "b")
            .expect("buffers entry");
        assert_eq!(buffers.description, "Find open buffers");
    }

    #[test]
    fn hints_are_mode_aware_and_ignore_unrelated_prefixes() {
        let mappings = vec![
            mapping(MapMode::Normal, " ff", ":FindFiles<CR>", "Find files"),
            mapping(MapMode::Insert, "jk", "<Esc>", "Leave insert"),
        ];
        assert!(compute_key_hints(MapMode::Insert, &[KeyEvent::char(' ')], &mappings).is_none());
        assert!(compute_key_hints(MapMode::Visual, &[KeyEvent::char(' ')], &mappings).is_none());
        assert!(compute_key_hints(MapMode::Normal, &[], &mappings).is_none());
    }

    #[test]
    fn conflict_detection_finds_duplicates_and_prefixes() {
        let mappings = vec![
            mapping(MapMode::Normal, " ff", ":w<CR>", "save"),
            mapping(MapMode::Normal, " ff", ":q<CR>", "quit"),
            mapping(MapMode::Normal, " f", ":w<CR>", "short"),
        ];
        let conflicts = find_mapping_conflicts(&mappings);
        assert!(conflicts.iter().any(|c| c.reason.contains("duplicate")));
        assert!(conflicts
            .iter()
            .any(|c| c.reason.contains("longer mapping waits")));
    }
    fn keys(spec: &str) -> Vec<KeyEvent> {
        lugide_input::parse_key_notation(spec, Some(KeyEvent::char(' '))).unwrap()
    }

    #[test]
    fn root_catalogue_merges_native_and_effective_registry_without_duplicates() {
        let mut engine = MappingEngine::new();
        engine
            .set_builtin_mapping(
                MapMode::Normal,
                keys("<Space>ff"),
                keys(":FindFiles<CR>"),
                false,
                "Find files",
            )
            .unwrap();
        engine
            .set_builtin_mapping(
                MapMode::Normal,
                keys("<C-\\>"),
                keys(":TerminalToggle<CR>"),
                false,
                "Toggle floating terminal",
            )
            .unwrap();
        let editor = Editor::new(Options::default(), std::env::temp_dir());
        let root = discover_key_hints(&editor, &engine, true).expect("root catalogue");
        assert_eq!(root.prefix, "(root)");
        let mut keys_seen = std::collections::HashSet::new();
        for entry in &root.entries {
            assert!(
                keys_seen.insert(entry.next_key.clone()),
                "duplicate root entry {}",
                entry.next_key
            );
        }
        for required in ["<Space>", "<C-w>", "g", "z", "v", "d", "c", "y", "<C-\\>"] {
            assert!(
                root.entries.iter().any(|entry| entry.next_key == required),
                "missing root entry {required}: {:?}",
                root.entries
            );
        }
        let visual = root.entries.iter().find(|e| e.next_key == "v").unwrap();
        assert!(!visual.group, "standalone v must not be a prefix group");
        assert!(visual.description.to_lowercase().contains("visual"));
        let leader = root
            .entries
            .iter()
            .find(|e| e.next_key == "<Space>")
            .unwrap();
        assert!(leader.group);
        // Every effective registry root key is represented exactly once.
        let mut registry_roots = std::collections::BTreeSet::new();
        for mapping in engine
            .mappings()
            .iter()
            .filter(|m| m.mode == MapMode::Normal)
        {
            registry_roots.insert(format_key_event(&mapping.lhs[0]));
        }
        for key in registry_roots {
            assert!(keys_seen.contains(&key), "registry root {key} missing");
        }

        // Native discovery alone (no registered mappings) is still complete.
        let empty_engine = MappingEngine::new();
        let root = discover_key_hints(&editor, &empty_engine, true).expect("native root");
        assert!(root.entries.iter().any(|e| e.next_key == "<C-w>"));
        assert!(root.entries.iter().any(|e| e.next_key == "v"));
        assert!(root.entries.iter().any(|e| e.next_key == "g"));
    }

    #[test]
    fn root_catalogue_consumes_all_registered_layers_and_removes_them_live() {
        let mut engine = MappingEngine::new();
        engine.set_leader(Some(KeyEvent::char(';')));
        let editor = Editor::new(Options::default(), std::env::temp_dir());

        // Runtime mapping under the configured leader.
        let runtime_lhs = engine.parse_keys("<Leader>r").unwrap();
        engine
            .set_mapping_with_origin(
                MapMode::Normal,
                runtime_lhs.clone(),
                engine.parse_keys(":echo runtime<CR>").unwrap(),
                false,
                Some("Runtime action".to_string()),
                lugide_input::MappingOrigin::Runtime,
            )
            .unwrap();
        // Config mapping.
        let config_lhs = engine.parse_keys("<Leader>c").unwrap();
        engine
            .set_config_mapping(
                MapMode::Normal,
                config_lhs.clone(),
                engine.parse_keys(":echo config<CR>").unwrap(),
                false,
                Some("Config action".to_string()),
            )
            .unwrap();
        // Extension mapping.
        let ext_lhs = engine.parse_keys("<Leader>x").unwrap();
        engine
            .set_extension_mapping(
                "demo",
                MapMode::Normal,
                ext_lhs.clone(),
                engine.parse_keys(":echo extension<CR>").unwrap(),
                false,
                Some("Extension: demo".to_string()),
            )
            .unwrap();
        // User mapping adding a new root group.
        let user_lhs = engine.parse_keys(",q").unwrap();
        engine
            .set_mapping_with_description(
                MapMode::Normal,
                user_lhs.clone(),
                engine.parse_keys(":echo user<CR>").unwrap(),
                false,
                Some("User action".to_string()),
            )
            .unwrap();

        let root = discover_key_hints(&editor, &engine, true).unwrap();
        assert!(root.entries.iter().any(|e| e.next_key == ";" && e.group));
        assert!(!root.entries.iter().any(|e| e.next_key == "<Space>"));
        assert!(root.entries.iter().any(|e| e.next_key == "," && e.group));
        assert_eq!(root.entries.iter().filter(|e| e.next_key == ";").count(), 1);
        // Pending leader hints expose every registered layer's continuation.
        engine.resolve(
            MapMode::Normal,
            KeyEvent::char(';'),
            std::time::Instant::now(),
        );
        let hints = discover_key_hints(&editor, &engine, false).unwrap();
        assert_eq!(hints.prefix, ";");
        for key in ["r", "c", "x"] {
            assert!(
                hints.entries.iter().any(|e| e.next_key == key),
                "missing {key}: {:?}",
                hints.entries
            );
        }
        assert!(hints
            .entries
            .iter()
            .any(|e| e.next_key == "r" && e.description == "Runtime action"));
        assert!(hints
            .entries
            .iter()
            .any(|e| e.next_key == "c" && e.description == "Config action"));
        assert!(hints
            .entries
            .iter()
            .any(|e| e.next_key == "x" && e.description == "Extension: demo"));

        // Removing runtime/extension mappings updates discovery live.
        engine.clear_pending();
        engine.remove_mapping(MapMode::Normal, &runtime_lhs);
        engine.remove_extension_mappings(Some("demo"));
        let root = discover_key_hints(&editor, &engine, true).unwrap();
        engine.resolve(
            MapMode::Normal,
            KeyEvent::char(';'),
            std::time::Instant::now(),
        );
        let hints = discover_key_hints(&editor, &engine, false).unwrap();
        assert!(!hints.entries.iter().any(|e| e.next_key == "r"));
        assert!(!hints.entries.iter().any(|e| e.next_key == "x"));
        assert!(hints.entries.iter().any(|e| e.next_key == "c"));
        // Native groups survive mapping removal; user group remains.
        assert!(root.entries.iter().any(|e| e.next_key == "<C-w>"));
        assert!(root.entries.iter().any(|e| e.next_key == ","));
    }

    #[test]
    fn root_catalogue_is_mode_aware_and_exact_mapping_overrides_native_entry_once() {
        let mut engine = MappingEngine::new();
        // Exact user mapping on v overrides the native standalone v entry once.
        engine
            .set_mapping_with_description(
                MapMode::Normal,
                vec![KeyEvent::char('v')],
                keys(":echo visual<CR>"),
                false,
                Some("Custom visual".to_string()),
            )
            .unwrap();
        // Insert mapping.
        engine
            .set_mapping_with_description(
                MapMode::Insert,
                keys("jk"),
                keys("<Esc>"),
                false,
                Some("Leave insert".to_string()),
            )
            .unwrap();
        // Cmdline mapping.
        engine
            .set_mapping_with_description(
                MapMode::Cmdline,
                keys("zz"),
                keys("<Esc>"),
                false,
                Some("Cancel command".to_string()),
            )
            .unwrap();
        let mut editor = Editor::new(Options::default(), std::env::temp_dir());
        let normal = discover_key_hints(&editor, &engine, true).unwrap();
        assert_eq!(normal.mode, MapMode::Normal);
        let v_entries: Vec<_> = normal
            .entries
            .iter()
            .filter(|e| e.next_key == "v")
            .collect();
        assert_eq!(v_entries.len(), 1);
        assert_eq!(v_entries[0].description, "Custom visual");
        assert!(!v_entries[0].group);

        editor.handle_key(KeyEvent::char('i'));
        let insert = discover_key_hints(&editor, &engine, true).unwrap();
        assert_eq!(insert.mode, MapMode::Insert);
        assert!(insert.entries.iter().any(|e| e.next_key == "j" && e.group));
        assert!(insert.entries.iter().any(|e| e.next_key == "<C-r>"));
        assert!(!insert.entries.iter().any(|e| e.next_key == "g"));

        editor.handle_key(KeyEvent::plain(KeyCode::Esc));
        editor.handle_key(KeyEvent::char('v'));
        let visual = discover_key_hints(&editor, &engine, true).unwrap();
        assert_eq!(visual.mode, MapMode::Visual);
        assert!(visual.entries.iter().any(|e| e.next_key == "g"));
        assert!(visual.entries.iter().any(|e| e.next_key == "v"));
        assert!(!visual.entries.iter().any(|e| e.next_key == "<C-w>"));

        editor.handle_key(KeyEvent::plain(KeyCode::Esc));
        editor.handle_key(KeyEvent::char(':'));
        let cmdline = discover_key_hints(&editor, &engine, true).unwrap();
        assert_eq!(cmdline.mode, MapMode::Cmdline);
        assert!(cmdline.entries.iter().any(|e| e.next_key == "z"));
        assert!(cmdline.entries.iter().any(|e| e.next_key == "<C-\\>"));
    }

    #[test]
    fn native_prefix_navigation_and_mode_change_are_discovered_from_real_editor_state() {
        let mut engine = MappingEngine::new();
        engine
            .set_builtin_mapping(
                MapMode::Normal,
                keys("<Space>ff"),
                keys(":FindFiles<CR>"),
                false,
                "Find files",
            )
            .unwrap();
        let mut editor = Editor::new(Options::default(), std::env::temp_dir());
        // Native g prefix and its continuations.
        editor.handle_key(KeyEvent::char('g'));
        let hints = discover_key_hints(&editor, &engine, false).expect("g hints");
        assert_eq!(hints.prefix, "g");
        assert!(hints.entries.iter().any(|e| e.next_key == "g"));
        assert!(editor.rewind_native_prefix());
        assert!(!editor.has_active_native_sequence());
        // Native Ctrl-w prefix and its continuations.
        editor.handle_key(KeyEvent::ctrl('w'));
        let hints = discover_key_hints(&editor, &engine, false).expect("C-w hints");
        assert_eq!(hints.prefix, "<C-w>");
        assert!(hints.entries.iter().any(|e| e.next_key == "s"));
        assert!(editor.rewind_native_prefix());

        // Operator-pending hints and count-only rewind.
        editor.handle_key(KeyEvent::char('d'));
        let hints = discover_key_hints(&editor, &engine, false).expect("operator hints");
        assert_eq!(hints.prefix, "d");
        assert!(hints.entries.iter().any(|e| e.next_key == "i"));
        assert!(editor.rewind_native_prefix());

        editor.handle_key(KeyEvent::char('3'));
        assert!(editor.has_active_native_sequence());
        assert!(editor.rewind_native_prefix());
        assert!(!editor.has_active_native_sequence());

        // Mode change: Insert pending mapping must not be discovered as Normal.
        let now = std::time::Instant::now();
        editor.handle_key(KeyEvent::char('i'));
        engine
            .set_mapping_with_description(
                MapMode::Insert,
                keys("jk"),
                keys("<Esc>"),
                false,
                Some("Leave insert".to_string()),
            )
            .unwrap();
        assert_eq!(
            engine.resolve(MapMode::Insert, KeyEvent::char('j'), now),
            lugide_input::Resolution::Pending
        );
        // A stale mode mismatch must never forward Backspace.
        assert_eq!(
            engine.resolve(MapMode::Normal, KeyEvent::plain(KeyCode::Backspace), now),
            lugide_input::Resolution::Rewound
        );
        assert!(engine.pending_keys().is_empty());
    }
}
