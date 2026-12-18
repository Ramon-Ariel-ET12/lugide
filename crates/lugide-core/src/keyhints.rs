//! Which-key style keymap hint computation derived from the live mapping registry
//! and native editor prefixes.

use crate::editor::{Operator, Pending};
use crate::{Editor, Mode};
use lugide_input::{format_key_event, format_keys, KeyEvent, MapMode, Mapping};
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

/// Root Which-Key view used after rewinding a pending sequence back to empty.
/// Lists every top-level key with an active mapping in the current mode.
pub fn compute_root_key_hints(mode: MapMode, mappings: &[Mapping]) -> Option<KeyHintState> {
    let mut candidates: Vec<&Mapping> = mappings
        .iter()
        .filter(|mapping| mapping.mode == mode && !mapping.lhs.is_empty())
        .collect();
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by_key(|mapping| format_keys(&mapping.lhs));
    let mut groups: BTreeMap<String, Vec<&Mapping>> = BTreeMap::new();
    for mapping in candidates {
        let next_key = format_key_event(&mapping.lhs[0]);
        groups.entry(next_key).or_default().push(mapping);
    }
    let mut entries = Vec::new();
    for (next_key, group) in groups {
        let exact = group.iter().copied().find(|mapping| mapping.lhs.len() == 1);
        let has_deeper = group.iter().any(|mapping| mapping.lhs.len() > 1);
        if let Some(mapping) = exact {
            entries.push(KeyHintEntry {
                next_key,
                remaining: format_keys(&mapping.lhs),
                description: mapping_description(mapping),
                group: has_deeper,
            });
        } else {
            let first = group[0];
            let owned: Vec<String> = group
                .iter()
                .map(|mapping| mapping_description_owned(mapping))
                .collect();
            let descriptions: Vec<&str> = owned.iter().map(String::as_str).collect();
            entries.push(KeyHintEntry {
                next_key,
                remaining: format_keys(&first.lhs),
                description: format!("+{}", group_label(&descriptions)),
                group: true,
            });
        }
    }
    if entries.is_empty() {
        return None;
    }
    Some(KeyHintState {
        mode,
        prefix: "(root)".to_string(),
        entries,
    })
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
                if matches!(first.lhs.as_slice(), _)
                    && long.starts_with(short)
                    && long.len() > short.len()
                {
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
    use lugide_input::KeyEvent;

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
}
