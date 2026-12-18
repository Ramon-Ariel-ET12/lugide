# Keymap hints and messages

## Which-key hints

When `keyhint` is enabled (default) and a valid incomplete prefix is pending,
Lugide renders a full-width panel spanning the terminal width directly above the global statusline.
It is a polished keybinding guide, not a small centered popup, and it keeps a
transparent background by default: foreground text only, with no opaque filled
surface.

- Hints are discovered exclusively from the effective `MappingEngine` registry
  through `lugide_core::keyhints::discover_key_hints_with_context` and consumed
  by app/renderer without any renderer-side mapping list:
  - `Builtin` mappings (leader finder/save/messages/terminal defaults),
    `.rs` configuration mappings, runtime `:map`/`:unmap`, and extension
    mappings, all with explicit provenance tracked by the registry;
  - native editor descriptors registered through the mapping registration API
    (`set_native_mapping` / `set_native_prompt`) by the app's single native
    catalogue: `Ctrl-W` window management, `g`/`z` prefixes, operator groups
    `d`/`c`/`y` plus motions/text objects, Visual `g`, Insert `Ctrl-R`, jump
    keys/arrows, parameter prompts (`"` registers, `f`/`F`/`t`/`T`, `r`, `q`,
    `@`), global `Ctrl-\\`, and standalone root actions such as `v`.
  Every mapping carries typed `MappingContext` metadata (mapping mode, text/
  directory/terminal buffer type, filetype, buffer id, active surface
  editor/explorer/finder/overlay/prompt/floating terminal, and fold availability).
  Discovery filters by the live context every frame: directory buffers show
  explorer mappings (`h`,`l`,`a`,`d`,`r`,`C`,`R`,`.`,`q`) without source-buffer
  Visual/operator mappings; source buffers show their normal mappings plus
  filetype- and buffer-specific registrations; Visual/Insert modes show their
  own mappings; floating-terminal focus shows terminal/panel mappings.
  Effective registered mappings take precedence for the same key, preventing
  duplicates. Nothing is invented to fill groups.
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
  (user/config/runtime/extension), registered native groups (`<C-w>`, `g`, `z`,
  `d`, `c`, `y`, jump keys, parameter groups), standalone native bindings such
  as `v`, and the global terminal toggle. Entries are filtered by the active
  context and deduplicated by next key with accurate descriptions and
  ownership. The root view is display-only: the next key is not consumed and
  dispatches normally, so pressing `<C-w>`, `g`, `d`, or `v` from the root view
  enters the real native prefix/mode and shows its continuations where
  applicable. `Esc` dismisses the root view as the topmost cancelable surface
  without leaking to the editor; the next key starts fresh.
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

The redundant `<Leader>?` mapping and `:Keymaps`/`:whichkey` overlay command
are removed; Which-Key is the single mapping discovery UI. Pressing the old
`<Leader>?` sequence does not open a mapping panel, and `:Keymaps` reports an
unknown command.

### Limitations

- Hints show next-key groups/catalogue entries, not a rendered key tree with
  arbitrary custom grouping.
- Runtime `:map` mappings show their RHS unless registered with a description
  by an extension; context-aware runtime/extension APIs exist
  (`set_mapping_with_context`, `set_config_mapping_with_context`,
  `set_extension_mapping_with_context`) while the `.rs` SDK mapping builders
  configure global mappings.
- Native behaviour descriptors are registered from one catalogue covering keys
  the editor actually handles; parameter prompts show a compact
  `<char>`/register-group hint instead of every possible character. There is
  no arbitrary key tree or `<expr>` mapping condition support.

## Notification and message history

Messages carry a structured `NotificationClass`: only `UserFacing` events become
stacked toasts and appear in the user-visible `:messages` log. Obvious UI
transitions (`UiTransition`: floating terminal open/hide/reopen/close, normal
exit status 0, launch-failure exit-routing) and `InternalDiagnostic` events
(terminal OSC titles, extension host log lines) remain available in the
in-memory structured history for debugging without toast noise. Real errors,
warnings (including nonzero terminal exit status), failed operations, and
relevant user events remain visible toasts.

Every user-facing message becomes a native stacked notification and is recorded
in bounded in-memory history (see [Native UI](UI.md)):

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
