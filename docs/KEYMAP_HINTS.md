# Keymap hints and messages

## Which-key hints

When `keyhint` is enabled (default) and a valid incomplete prefix is pending,
Lugide renders a full-width, bottom-anchored panel spanning the terminal width.
It is a polished keybinding guide, not a small centered popup, and it keeps a
transparent background by default: foreground text only, with no opaque filled
surface.

- Hints are discovered from two real sources and merged consistently:
  - the live `MappingEngine` registry: built-in defaults, runtime `:map`,
    Rust-configuration mappings, and extension mappings;
  - native editor prefixes that are not registered as custom mappings:
    `Ctrl-w` window management, `g` and `z` prefixes, operator-pending motions
    and text objects (`d`, `c`, `y`, then `i`/`a`), Visual `g`, Insert
    `Ctrl-r` register selection, plus parameter prompts (`"` registers,
    `f`/`F`/`t`/`T` character lookup, `r` replace character, `q` macro record,
    `@` macro replay) shown as a compact continuation hint (for example
    `<char>` or register groups) rather than listing every possible character.
  Nothing is invented to fill groups; every displayed next key is an actual
  native or registered continuation.
- The panel header shows the current mode, the pending prefix, and the number
  of available next keys. Rows show the next key, its description, and a `▸`
  marker for nested groups whose continuations appear after pressing that key.
- Examples: `Ctrl-w` shows native window-management continuations (`w p h j k
  l c q o s v + - > < =` and arrows), `g` shows `g/J/j/k`, `z` shows viewport
  and fold commands, and `<Space>` shows the actual leader mappings.
- **Persistence:** once shown, the panel never disappears because of an idle
  pause or `timeoutlen`. It remains visible for as long as the user is
  completing a valid, incomplete mapping sequence. It is dismissed only when
  the mapping completes and its action is dispatched, when the user presses
  `Esc` (or `Ctrl-C`) to cancel, or when the wrong key abandons the pending
  prefix and it is flushed normally. An ordinary standalone key with no valid
  continuation never opens the panel.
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
  panel at the new full width. `config.ui().keyhints()` controls `enabled`,
  `transparent`, border, colors, background, and `max_height`.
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
- Native prefix entries are curated to keys the editor actually handles;
  parameter prompts show a compact `<char>`/register-group hint instead of
  every possible character. There is no arbitrary key tree or `<expr>` mapping
  condition support.

## Notification and message history

Every notification/status message becomes a native stacked notification and is
recorded in a bounded in-memory history (see [Native UI](UI.md)):

- Levels: info, success, warning, and error; each has configurable colors.
- Notifications stack in a configurable corner (default top-right), wrap long
  text, coalesce repeats, and preserve full text. Visual truncation beyond
  eight wrapped lines shows `+N more lines (see :messages)`.
- Non-error notifications expire after `duration_ms` (default 4000 ms); by
  default errors persist until `Esc` dismisses them or history is cleared.
  Disable persistence or change `error_duration_ms` in Rust config.
- Up to 500 history entries; full history evicts the oldest non-error entry
  first so errors are not silently lost.
- Consecutive identical messages within the same level/text coalesce into one
  entry with a repeat count (`(xN)`), avoiding spam.
- Each entry records sequence, timestamp (UTC HH:MM:SS), severity
  (`INFO`/`SUCCESS`/`WARN`/`ERROR`), and full text (multiline preserved).
- `:messages` opens the full history in a centered scrollable panel; long
  lines wrap so nothing is clipped (`j`/`k`, arrows, `PageUp`/`PageDown`,
  `g`/`G`, `q`/`Esc` close).
- `:messages clear` clears history, visible notifications, and the status row.
- The bottom row continues to show the latest status/error summary; full and
  older messages remain accessible through notifications and `:messages`.
- History is session-only and not persisted to disk.
