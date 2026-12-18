//! Which-key style keymap hint computation derived exclusively from the live
//! effective mapping registry, filtered by the current typed mapping context.

use crate::editor::{Operator, Pending};
use crate::native_bindings::register_native_bindings;
use crate::{Editor, Mode};
use lugide_input::{
    format_key_event, format_keys, KeyEvent, MapMode, Mapping, MappingBufferType, MappingContext,
    MappingEngine, MappingSurface,
};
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
            Some(previous) => previous
                .iter()
                .zip(own.iter())
                .take_while(|(a, b)| a == b)
                .map(|(a, _)| a.clone())
                .collect(),
        });
    }
    let common = words.unwrap_or_default();
    if common.is_empty() {
        descriptions
            .first()
            .map(|description| description.to_ascii_lowercase())
            .unwrap_or_default()
    } else {
        common.join(" ")
    }
}

fn better_exact(candidate: &&Mapping, current: &&Mapping) -> bool {
    let candidate_key = (!candidate.native, candidate.context.specificity());
    let current_key = (!current.native, current.context.specificity());
    candidate_key > current_key
}

fn hints_for_prefix(
    mode: MapMode,
    pending: &[KeyEvent],
    mappings: &[Mapping],
    context: &MappingContext,
    prompt_hints: &[(String, String)],
) -> Option<KeyHintState> {
    if pending.is_empty() {
        return None;
    }
    let mut candidates: Vec<&Mapping> = mappings
        .iter()
        .filter(|mapping| {
            mapping.mode == mode
                && mapping.context.matches(context)
                && mapping.lhs.len() > pending.len()
                && mapping.lhs.starts_with(pending)
        })
        .collect();
    candidates.sort_by_key(|mapping| format_keys(&mapping.lhs));

    let mut groups: BTreeMap<String, Vec<&Mapping>> = BTreeMap::new();
    for mapping in candidates {
        let next_key = format_key_event(&mapping.lhs[pending.len()]);
        groups.entry(next_key).or_default().push(mapping);
    }
    let mut entries = Vec::new();
    for (next_key, group) in groups {
        let exact_candidates: Vec<&Mapping> = group
            .iter()
            .copied()
            .filter(|mapping| mapping.lhs.len() == pending.len() + 1)
            .collect();
        let exact =
            exact_candidates
                .iter()
                .copied()
                .fold(None, |best: Option<&Mapping>, candidate| match best {
                    Some(current) if !better_exact(&candidate, &current) => Some(current),
                    _ => Some(candidate),
                });
        let has_deeper = group
            .iter()
            .any(|mapping| mapping.lhs.len() > pending.len() + 1);
        if let Some(mapping) = exact {
            entries.push(KeyHintEntry {
                next_key: next_key.clone(),
                remaining: format_keys(&mapping.lhs[pending.len()..]),
                description: mapping_description(mapping),
                group: mapping.group || has_deeper,
            });
        } else {
            let first = group[0];
            let owned_descriptions: Vec<String> = group
                .iter()
                .map(|mapping| mapping_description_owned(mapping))
                .collect();
            let descriptions: Vec<&str> = owned_descriptions.iter().map(String::as_str).collect();
            entries.push(KeyHintEntry {
                next_key,
                remaining: format_keys(&first.lhs[pending.len()..]),
                description: format!("+{}", group_label(&descriptions)),
                group: true,
            });
        }
    }
    for (key, description) in prompt_hints {
        if entries.iter().any(|entry| entry.next_key == *key) {
            continue;
        }
        entries.push(KeyHintEntry {
            next_key: key.clone(),
            remaining: key.clone(),
            description: description.clone(),
            group: false,
        });
    }
    if entries.is_empty() {
        return None;
    }
    entries.sort_by(|a, b| a.next_key.cmp(&b.next_key));
    Some(KeyHintState {
        mode,
        prefix: format_keys(pending),
        entries,
    })
}

/// Compute hints for a pending key prefix against all mappings in `mode`.
pub fn compute_key_hints(
    mode: MapMode,
    pending: &[KeyEvent],
    mappings: &[Mapping],
) -> Option<KeyHintState> {
    hints_for_prefix(mode, pending, mappings, &MappingContext::default(), &[])
}

/// Context-filtered variant used by actual Which-Key discovery.
pub fn compute_key_hints_with_context(
    mode: MapMode,
    pending: &[KeyEvent],
    mappings: &[Mapping],
    context: &MappingContext,
) -> Option<KeyHintState> {
    hints_for_prefix(mode, pending, mappings, context, &[])
}

/// Root Which-Key catalogue: all effective top-level keys for the current mode,
/// derived from the live registry (native descriptors, builtins, config,
/// runtime, and extension mappings), deduplicated by first key.
pub fn compute_root_key_hints(mode: MapMode, mappings: &[Mapping]) -> Option<KeyHintState> {
    compute_root_key_hints_with_leader(mode, mappings, None)
}

pub fn compute_root_key_hints_with_leader(
    mode: MapMode,
    mappings: &[Mapping],
    leader: Option<KeyEvent>,
) -> Option<KeyHintState> {
    let mut entries: BTreeMap<String, KeyHintEntry> = BTreeMap::new();
    let mut candidates: Vec<(usize, &Mapping)> = mappings
        .iter()
        .enumerate()
        .filter(|(_, mapping)| mapping.mode == mode && !mapping.lhs.is_empty())
        .collect();
    candidates.sort_by_key(|(_, mapping)| format_keys(&mapping.lhs));
    let mut groups: BTreeMap<String, Vec<&Mapping>> = BTreeMap::new();
    for (_, mapping) in candidates {
        let next_key = format_key_event(&mapping.lhs[0]);
        groups.entry(next_key).or_default().push(mapping);
    }
    for (next_key, group) in groups {
        let exact_candidates: Vec<&Mapping> = group
            .iter()
            .copied()
            .filter(|mapping| mapping.lhs.len() == 1)
            .collect();
        let exact =
            exact_candidates
                .iter()
                .copied()
                .fold(None, |best: Option<&Mapping>, candidate| match best {
                    Some(current) if !better_exact(&candidate, &current) => Some(current),
                    _ => Some(candidate),
                });
        let has_deeper = group.iter().any(|mapping| mapping.lhs.len() > 1);
        let mapping_entry = if let Some(mapping) = exact {
            KeyHintEntry {
                next_key: next_key.clone(),
                remaining: format_keys(&mapping.lhs),
                description: mapping_description(mapping),
                group: mapping.group || has_deeper,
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

pub fn compute_root_key_hints_with_context(
    mode: MapMode,
    mappings: &MappingEngine,
    leader: Option<KeyEvent>,
    context: &MappingContext,
) -> Option<KeyHintState> {
    let filtered: Vec<Mapping> = mappings
        .mappings()
        .iter()
        .filter(|mapping| mapping.context.matches(context))
        .cloned()
        .collect();
    // Re-run root grouping while keeping leader association through the
    // original registry lookup.
    let mut entries: BTreeMap<String, KeyHintEntry> = BTreeMap::new();
    let mut groups: BTreeMap<String, Vec<&Mapping>> = BTreeMap::new();
    for mapping in &filtered {
        if mapping.mode != mode || mapping.lhs.is_empty() {
            continue;
        }
        let next_key = format_key_event(&mapping.lhs[0]);
        groups.entry(next_key).or_default().push(mapping);
    }
    for (next_key, group) in groups {
        let exact = group
            .iter()
            .copied()
            .filter(|mapping| mapping.lhs.len() == 1)
            .fold(None, |best: Option<&Mapping>, candidate| match best {
                Some(current) if !better_exact(&candidate, &current) => Some(current),
                _ => Some(candidate),
            });
        let has_deeper = group.iter().any(|mapping| mapping.lhs.len() > 1);
        let entry = if let Some(mapping) = exact {
            KeyHintEntry {
                next_key: next_key.clone(),
                remaining: format_keys(&mapping.lhs),
                description: mapping_description(mapping),
                group: mapping.group || has_deeper,
            }
        } else {
            let first = group[0];
            let owned: Vec<String> = group
                .iter()
                .map(|mapping| mapping_description_owned(mapping))
                .collect();
            let descriptions: Vec<&str> = owned.iter().map(String::as_str).collect();
            let is_leader = leader.is_some_and(|key| key == first.lhs[0]);
            KeyHintEntry {
                next_key: next_key.clone(),
                remaining: format_keys(&first.lhs),
                description: if is_leader {
                    "Leader mappings".to_string()
                } else {
                    format!("+{}", group_label(&descriptions))
                },
                group: true,
            }
        };
        entries.insert(next_key, entry);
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

/// Typed context derived from the live editor/buffer state.
pub fn mapping_context_for_editor(editor: &Editor) -> MappingContext {
    let buffer = editor.active_buffer();
    let buffer_type = if buffer.is_directory() {
        MappingBufferType::Directory
    } else if buffer.terminal_id().is_some() {
        MappingBufferType::Terminal
    } else {
        MappingBufferType::Text
    };
    let surface = if editor.mode() == Mode::Terminal && editor.floating_terminal().is_some() {
        MappingSurface::FloatingTerminal
    } else if buffer.is_directory() {
        MappingSurface::Explorer
    } else if buffer.terminal_id().is_some() {
        MappingSurface::Terminal
    } else {
        MappingSurface::Editor
    };
    let fold_enabled = editor
        .effective_options(editor.active_window_id())
        .foldenable;
    MappingContext {
        buffer_type: Some(buffer_type),
        filetype: buffer
            .is_text()
            .then(|| buffer.language().name().to_string()),
        surface: Some(surface),
        buffer_id: Some(buffer.id()),
        fold_enabled: Some(fold_enabled),
    }
}

fn operator_char(operator: Operator) -> char {
    match operator {
        Operator::Delete => 'd',
        Operator::Change => 'c',
        Operator::Yank => 'y',
    }
}

fn native_prefix_state(editor: &Editor) -> Option<(MapMode, Vec<KeyEvent>)> {
    let mode = editor_map_mode(editor);
    let operator_prefix = || {
        editor
            .input
            .operator
            .as_ref()
            .map(|pending| vec![KeyEvent::char(operator_char(pending.op))])
            .unwrap_or_default()
    };
    match &editor.input.pending {
        Pending::Window => Some((MapMode::Normal, vec![KeyEvent::ctrl('w')])),
        Pending::G => {
            let mut prefix = operator_prefix();
            prefix.push(KeyEvent::char('g'));
            Some((mode, prefix))
        }
        Pending::Z => Some((mode, vec![KeyEvent::char('z')])),
        Pending::InsertRegister => Some((MapMode::Insert, vec![KeyEvent::ctrl('r')])),
        Pending::TextObject { around } => {
            let mut prefix = operator_prefix();
            prefix.push(KeyEvent::char(if *around { 'a' } else { 'i' }));
            Some((mode, prefix))
        }
        Pending::Find { forward, till } => {
            let mut prefix = operator_prefix();
            let key = match (*forward, *till) {
                (true, false) => 'f',
                (false, false) => 'F',
                (true, true) => 't',
                (false, true) => 'T',
            };
            prefix.push(KeyEvent::char(key));
            Some((mode, prefix))
        }
        Pending::ReplaceChar => Some((mode, vec![KeyEvent::char('r')])),
        Pending::Register => Some((mode, vec![KeyEvent::char('"')])),
        Pending::MacroRecord => Some((MapMode::Normal, vec![KeyEvent::char('q')])),
        Pending::MacroReplay => Some((MapMode::Normal, vec![KeyEvent::char('@')])),
        Pending::TerminalEscape => None,
        Pending::None => {
            let operator = editor.input.operator.as_ref()?;
            Some((
                MapMode::Normal,
                vec![KeyEvent::char(operator_char(operator.op))],
            ))
        }
    }
}

fn hints_for_editor_prefix(
    editor: &Editor,
    mappings: &MappingEngine,
    context: &MappingContext,
) -> Option<KeyHintState> {
    let native_state = native_prefix_state(editor);
    let mode = native_state
        .as_ref()
        .map(|(mode, _)| *mode)
        .unwrap_or_else(|| editor_map_mode(editor));
    let empty = Vec::new();
    let prefix = if let Some((_, prefix)) = &native_state {
        prefix
    } else if !mappings.pending_keys().is_empty() && mappings.pending_mode() == Some(mode) {
        mappings.pending_keys()
    } else {
        &empty
    };
    if prefix.is_empty() {
        return None;
    }
    let prompt_hints = mappings.prompt_hints_for(mode, prefix, context);
    hints_for_prefix(mode, prefix, mappings.mappings(), context, &prompt_hints)
}

/// Compute hints for native editor prefixes using the default native registry.
/// Kept for callers/tests that do not hold an application `MappingEngine`.
pub fn compute_editor_key_hints(editor: &Editor) -> Option<KeyHintState> {
    let mut engine = MappingEngine::new();
    register_native_bindings(&mut engine);
    let context = mapping_context_for_editor(editor);
    hints_for_editor_prefix(editor, &engine, &context)
}

/// Unified Which-Key discovery for the current editor context.
pub fn discover_key_hints(
    editor: &Editor,
    mappings: &MappingEngine,
    root_view: bool,
) -> Option<KeyHintState> {
    let context = mapping_context_for_editor(editor);
    discover_key_hints_with_context(editor, mappings, root_view, &context)
}

/// Context-aware Which-Key discovery used by the application (where UI
/// surfaces such as Finder/Overlay/Prompt add typed context).
pub fn discover_key_hints_with_context(
    editor: &Editor,
    mappings: &MappingEngine,
    root_view: bool,
    context: &MappingContext,
) -> Option<KeyHintState> {
    if let Some(hints) = hints_for_editor_prefix(editor, mappings, context) {
        return Some(hints);
    }
    if root_view {
        let mode = editor_map_mode(editor);
        return compute_root_key_hints_with_context(mode, mappings, mappings.leader(), context);
    }
    None
}

/// Detect duplicate or prefix-overlapping user mappings. Native descriptors are
/// registry metadata for native handlers and intentionally share keys across
/// contexts, so they are excluded from conflict reporting.
pub fn find_mapping_conflicts(mappings: &[Mapping]) -> Vec<MappingConflict> {
    let user: Vec<&Mapping> = mappings.iter().filter(|mapping| !mapping.native).collect();
    let mut conflicts = Vec::new();
    for (i, first) in user.iter().enumerate() {
        for second in user.iter().skip(i + 1) {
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
            native: false,
            group: false,
            context: MappingContext::default(),
            origin: lugide_input::MappingOrigin::Builtin,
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
        register_native_bindings(&mut engine);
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
        let editor_context = mapping_context_for_editor(&editor);
        let mut registry_roots = std::collections::BTreeSet::new();
        for mapping in engine
            .mappings()
            .iter()
            .filter(|m| m.mode == MapMode::Normal && m.context.matches(&editor_context))
        {
            registry_roots.insert(format_key_event(&mapping.lhs[0]));
        }
        for key in registry_roots {
            assert!(keys_seen.contains(&key), "registry root {key} missing");
        }

        // Native discovery comes from the registered native catalogue.
        let mut native_engine = MappingEngine::new();
        register_native_bindings(&mut native_engine);
        let root = discover_key_hints(&editor, &native_engine, true).expect("native root");
        assert!(root.entries.iter().any(|e| e.next_key == "<C-w>"));
        assert!(root.entries.iter().any(|e| e.next_key == "v"));
        assert!(root.entries.iter().any(|e| e.next_key == "g"));
    }

    #[test]
    fn root_catalogue_consumes_all_registered_layers_and_removes_them_live() {
        let mut engine = MappingEngine::new();
        register_native_bindings(&mut engine);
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
        register_native_bindings(&mut engine);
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
        register_native_bindings(&mut engine);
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
