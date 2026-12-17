# Keymap hints and messages

## Which-key hints

When `keyhint` is enabled (default) and a mapping prefix is pending, Lugide
renders a compact which-key popup above the bottom-right of the editor.

- Hints are computed from the live `MappingEngine` registry, never from a
  hardcoded shortcut table.
- Pressing the leader (`Space` by default) shows every mapping starting with
  that prefix, grouped by the next key.
- Nested prefixes show the next level (for example press `Space` then `f` to
  see file/buffer/recent/directory finder mappings) and include the mapping's
  description.
- Descriptions come from built-in mapping metadata, mapping RHS display for
  user mappings, and extension names/descriptions for extension mappings.
- The popup disappears when the mapping resolves, when the timeout flushes the
  pending keys, or when `keyhint` is off. It handles narrow terminals by
  clipping and showing at most the available rows.
- `timeoutlen` (default 1000 ms) controls how long an ambiguous prefix waits.
  `:map`, `:unmap`, `:mapclear`, and extension reload update hints immediately.

Conflict detection checks exact duplicate mappings and prefix-shadowing (a
complete mapping that is also a prefix of a longer mapping). Adding a runtime
mapping that conflicts emits a warning notification with both key sequences and
the reason.

`<Leader>?` or `:Keymaps` opens a full keymap list overlay with mode, keys, and
description/RHS.

### Limitations

- Hints show next-key groups, not a rendered key tree with arbitrary custom
  grouping.
- Built-in descriptions exist for default mappings; runtime `:map` mappings
  show their RHS unless registered with a description by an extension.
- `<expr>` mapping conditions are not supported.

## Notification and message history

Every notification/status message is recorded in a bounded in-memory history:

- Up to 500 entries; full history evicts the oldest non-error entry first so
  errors are not silently lost.
- Consecutive identical messages within the same level/text coalesce into one
  entry with a repeat count (`(xN)`), avoiding spam.
- Each entry records sequence, timestamp (UTC HH:MM:SS), severity
  (`INFO`/`WARN`/`ERROR`), and text.
- `:messages` opens the history in a scrollable overlay.
- `:messages clear` clears the history and status row.
- The bottom row shows the most recent status/error; errors are also preserved
  in history for later inspection.
- History is session-only and not persisted to disk.
