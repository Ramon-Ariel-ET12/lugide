# Keymap hints and messages

## Which-key hints

When `keyhint` is enabled (default) and a valid incomplete prefix is pending,
Lugide renders a full-width panel spanning the terminal width directly above the global statusline.
It is a polished keybinding guide, not a small centered popup, and it keeps a
transparent background by default: foreground text only, with no opaque filled
surface.

- Hints are discovered from two live sources merged through one discovery
  interface (`lugide_core::keyhints::discover_key_hints`) and consumed directly
  by the app/renderer without a separate renderer-side mapping list:
  - the effective `MappingEngine` registry: built-in defaults, `.rs`
    configuration mappings, runtime `:map`/`:unmap`, and extension mappings.
    Provenance (`Builtin`/`Config`/`Extension`/`Runtime`) is tracked by the
    engine so overrides, rebuilds, and extension reloads resolve ownership
    correctly;
  - native editor root bindings and prefixes that are dispatched directly by
    the editor: `Ctrl-w` window management, `g` and `z` prefixes, operator
    groups `d`/`c`/`y` (then motions and `i`/`a` text objects), Visual `g`,
    Insert `Ctrl-r` register selection, parameter prompts (`"` registers,
    `f`/`F`/`t`/`T` character lookup, `r` replace character, `q` macro record,
    `@` macro replay), global `Ctrl-\`, and standalone root actions such as
    `v` (Visual mode). Parameter prompts show a compact continuation hint
    (for example `<char>` or register groups) rather than every character.
  Nothing is invented to fill groups; every displayed next key is an actual
  native or registered continuation. Effective registered mappings take
  precedence for the same key, preventing duplicates.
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
- **Root catalogue:** once the pending sequence has been rewound to empty, the
  panel shows the complete applicable root-level catalogue for the current
  mode, not just Leader. It includes Leader (using the configured leader key),
  every other registered root mapping/group from the effective registry
  (user/config/runtime/extension), native mapping groups (`<C-w>`, `g`, `z`,
  `d`, `c`, `y`, parameter groups), standalone native bindings such as `v`
  (without fabricating prefix trees for leaves), and the global terminal
  toggle. Entries are deduplicated by next key with accurate descriptions and
  ownership. The root view is display-only: the next key is not consumed and
  dispatches normally, so pressing `<C-w>`, `g`, `d`, or `v` from the root view
  enters the real native prefix/mode and shows its continuations where
  applicable.
- **Backspace rewinds:** while a mapping or native prefix is active, plain
  `Backspace` removes the last pending key instead of being forwarded to the
  editor or terminal, recomputes the available mappings, and can be repeated
  through arbitrary depth down to the complete root mapping catalogue.
  Once the sequence is empty, the next key is handled normally—including
  `Backspace`—so normal editing behavior is preserved. This works in Normal,
  Insert, Visual, Command-line, and Terminal mappings as well as native
  operator/text-object prefixes and count-only prefixes. A stale prefix from
  another mode is cleared on mode change and never forwards Backspace.
- **Determinism:** an exact mapping dispatches immediately, even if it is also
  a prefix of a longer mapping; a non-exact prefix waits indefinitely for the
  next key. No timeout is used to guess intent. `timeoutlen` remains accepted
  in configuration snapshots for compatibility but does not hide or flush
  pending mappings.
- Descriptions come from built-in mapping metadata and native binding
  descriptions, mapping RHS display for user mappings, and extension
  names/descriptions for extension mappings. Ownership is tracked explicitly in
  the mapping registry, never inferred only from description text.
- The panel adapts to terminal width/height by rearranging entries into a
  multi-column grid, dropping/truncating descriptions on narrow widths, and
  showing `+N more` if there are more entries than fit. Resizing redraws the
  panel at the new full width. `config.ui().keyhints()` controls `enabled`,
  `transparent`, border, colors, background, and `max_height`.
- `:map`, `:unmap`, `:mapclear`, configuration rebuilds (including leader
  changes), mode changes, and extension loading/unloading/reloading update
  hints immediately. The root catalogue is computed from live state each
  frame; there is no cached incomplete mapping list.

Conflict detection checks exact duplicate mappings and prefix-shadowing (a
complete mapping that is also a prefix of a longer mapping). Adding a runtime
mapping that conflicts emits a warning notification with both key sequences and
the reason; execution remains deterministic (exact mapping wins).

`<Leader>?` or `:Keymaps` opens a full keymap list overlay with mode, keys, and
description/RHS.

### Limitations

- Hints show next-key groups/catalogue entries, not a rendered key tree with
  arbitrary custom grouping.
- Built-in descriptions exist for default mappings; runtime `:map` mappings
  show their RHS unless registered with a description by an extension.
- Native bindings are exposed from one core native binding catalogue covering
  keys the editor actually handles; parameter prompts show a compact
  `<char>`/register-group hint instead of every possible character. There is
  no arbitrary key tree or `<expr>` mapping condition support.

## Notification and message history

Every notification/status message becomes a native stacked notification and is
recorded in a bounded in-memory history (see [Native UI](UI.md)):

- Levels: info, success, warning, and error; each has configurable colors.
- Notifications render in the top region (default top-right), use compact
  content-sized cards capped at 45% of the viewport width (`max_width_percent`),
  wrap long/multiline text naturally, coalesce repeats, and preserve full text.
  Only when text cannot physically fit the viewport is an explicit
  `+N more lines (see :messages)` notice shown. Only the single native
  notification renderer exists; there is no legacy bottom status row.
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
- `:messages clear` clears history and visible notifications.
- The global statusline shows editor/terminal context (including macro
  recording); full and older messages remain accessible through notifications
  and `:messages`. There is no separate legacy notification/status row beneath
  the statusline.
- History is session-only and not persisted to disk.
