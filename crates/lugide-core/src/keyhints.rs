//! Which-key style keymap hint computation derived from the live mapping registry.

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

/// Detect exact duplicate mappings and prefix-shadowing conflicts.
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
