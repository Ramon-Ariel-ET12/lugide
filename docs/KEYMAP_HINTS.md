# Keymap hints and messages

## Which-key hints

When `keyhint` is enabled (default) and a mapping prefix is pending, Lugide
renders a full-width, bottom-anchored keymap panel spanning the terminal width.
It is a polished keybinding guide, not a small centered popup.

- Hints are computed from the live `MappingEngine` registry, never from a
  hardcoded shortcut table. Built-in, runtime `:map`, Rust-configuration, and
  extension mappings are included automatically.
- The panel header shows the current mode, the pending prefix, and the number
  of available next keys. Rows show the next key, its description, and a `▸`
  marker for nested groups whose continuations appear after pressing that key.
- Pressing the leader (`Space` by default) shows every mapping starting with
  that prefix, grouped by next key. Nested prefixes show the next level (for
  example press `Space` then `f` to see file/buffer/recent/directory finder
  mappings).
- **Persistence:** once shown, the panel never disappears because of an idle
  pause or `timeoutlen`. It remains visible for as long as the user is
  completing a valid, incomplete mapping sequence. It is dismissed only when
  the mapping completes and its action is dispatched, when the user presses
  `Esc` (or `Ctrl-C`) to cancel, or when the wrong key abandons the pending
  prefix and it is flushed normally.
- **Determinism:** an exact mapping dispatches immediately, even if it is also
  a prefix of a longer mapping; a non-exact prefix waits indefinitely for the
  next key. No timeout is used to guess intent. `timeoutlen` remains accepted
  in configuration snapshots for compatibility but does not hide or flush
  pending mappings.
- Descriptions come from built-in mapping metadata, mapping RHS display for
  user mappings, and extension names/descriptions for extension mappings.
- The panel adapts to terminal width/height by rearranging entries into a
  multi-column grid, dropping/truncating descriptions on narrow widths, and
  showing `+N more` if there are more entries than fit. Resizing redraws the
  panel at the new full width.
- `:map`, `:unmap`, `:mapclear`, configuration rebuilds, and extension reloads
  update hints immediately.

Conflict detection checks exact duplicate mappings and prefix-shadowing (a
complete mapping that is also a prefix of a longer mapping). Adding a runtime
mapping that conflicts emits a warning notification with both key sequences and
the reason; execution remains deterministic (exact mapping wins).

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
