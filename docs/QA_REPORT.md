# Lugide QA Report

## Scope and environment

This validation covers the final UX refinements milestone:

- global `Ctrl-\` floating terminal toggle from Normal, Insert, Visual,
  operator-pending, Command-line, and Terminal modes (intercepted before PTY
  forwarding in Terminal mode), 75% width/height default geometry, centering,
  minimum/clamping, live resize, process preservation, and Rust-configurable
  terminal dimensions/style;
- a shared native Rust UI component/layout layer used by command-line and
  search popups, completion suggestions, stacked notifications (info, success,
  warning, error), messages/history, confirmation dialogs, picker/list popups,
  key hints, and the floating terminal, with complete defaults and `.rs`
  overrides;
- registry + native prefix discovery for Which-Key in every relevant mode
  (`<Leader>`, `Ctrl-W`, `g`, `z`, operator-pending/text objects, Visual `g`,
  Insert `Ctrl-R`, config/extension mappings) with a transparent background,
  no inactivity timeout, deterministic exact/prefix handling, and persistence;
- default mapping audit removing standalone `Find File` and redundant
  `<Leader>q` while preserving the requested native fuzzy finder and all native
  window/editing mappings.

Validation ran on Linux Wayland with rustc/cargo 1.100.1, tmux 3.8a, kitty
0.51.1:

- `cargo test --workspace` — **127 passed, 0 failed**
- `cargo fmt --all -- --check` — PASS
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` — PASS
- `cargo build --workspace --release --locked` — PASS
- `scripts/tmux_qa.sh` — **76 passed, 0 failed, 0 skipped**
- `cargo check --workspace --all-features --locked` — PASS
- `cargo check --manifest-path examples/extensions/Cargo.toml` — PASS (earlier
  milestone extension load QA still applies; protocol unchanged beyond mapping
  description metadata)

## Automated test results

| Suite | Result | Coverage highlights |
|---|---:|---|
| `lugide` app unit tests | 8 passed | Default registry hints (no removed leader `q`), prefix persistence >60 s simulated, exact/prefix determinism, Esc cancellation, extension/config nested hints, global terminal shortcut key/mapping across all modes and user override, native prefix discovery across all modes, mapping audit (no `FindFile`/redundant leader entries; fuzzy finder retained) |
| `lugide-input` unit tests | 2 passed | Pending prefixes never expire; exact mapping wins deterministically; Esc cancels pending without forwarding |
| `lugide-ex` unit tests | 2 passed | `FindFiles` works, `FindFile`/`findfile` are Unknown; completion names include messages/TerminalToggle/TerminalClose and never return `FindFile` |
| `lugide-core` unit tests | 11 passed | Existing messages/wrap/keyhints/conflict tests plus notification coalescing/expiry/persisted errors |
| `lugide-core` feature tests | 15 passed | Native prefix hints (`Ctrl-w`, `g`, `z`, operator pending, text objects, Visual, Insert), global terminal toggle from every editor mode, command completion and incremental search preview/cancel/submit + incremental-off, notifications/long multiline message history/dismiss/disable, plus existing macros/multicursor/syntax/clipboard/directory/statusline/wrapping tests |
| `lugide-tui` unit tests | 11 passed | Full-width transparent keyhint panel at 20/40/80/120 widths + clipping + disabled; shared command/search popup with completion, long-input scroll, live count, `?` backward, disabled fallback, custom position/border/background/show_count; notification levels/stack/wrap/narrow/config max_visible/position/border/disabled; overlay + confirm shared double-border config + wrapped long messages; finder; directory metadata columns; floating geometry 75% center/clamp/config; statusline |
| `lugide-config` tests | 7 passed | Default UI config values, validation failures (borders/positions/colors/percent/min-max/durations), snapshot parsing of UI overrides, legacy snapshot defaults, existing statusline/options tests |
| `lugide-config-sdk` tests | 5 passed | Default snapshot emits UI defaults; typed UI builders customize transparent/borders/colors/background/positions/percent/completion/search/notifications/popup/terminal and reject invalid values; existing statusline/options/typed actions tests |
| `lugide-fs` tests | 9 passed | Existing directory metadata/plan/rollback/collision/invalid/readonly tests |
| `lugide-finder` tests | 7 passed | Existing fuzzy finder tests |
| `lugide-syntax` tests | 43 passed | Existing syntax/folding/incremental tests (5 detection + 9 folding + 17 highlights + 12 incremental) |
| `lugide-clipboard` tests | 6 passed | Existing mock/OSC 52/provider/queue tests |
| Doc test | 1 passed | Config SDK example |

Total: **127 passed, 0 failed, 0 ignored**.

## tmux end-to-end QA (`scripts/tmux_qa.sh`)

Isolated server `lugide-qa-e2e`, `-f /dev/null`, temp HOME/XDG/workspace/tmp,
`SHELL=/bin/sh`, headless clipboard/terminal environment, cleanup trap; refuses
to reuse an existing socket.

**Result: 76 passed, 0 failed, 0 skipped.**

### Which-key / keymap panel (11 checks)

- `leader_keyhints_bottom_panel_persistent`: full 140-column bottom panel for
  `<Space>`, persists through >1.9 s of idle pauses at both `<Space>` and nested
  `<Space>f`, continues into the real file finder, Esc cancels.
- `keyhint_resize_layout`: active panel reflows to full 90-column width after
  140x40 -> 90x25 -> 140x40 resize.
- `keyhints_native_ctrl_w`: native `Ctrl-W` continuations appear without any
  registry entry, persist >1.2 s, and `Ctrl-W s` opens a real split.
- `keyhints_native_g`: `g` continuations appear, persist >1.2 s, Esc cancels.
- `keyhints_native_z`: `z` viewport/fold continuations appear, Esc cancels.
- `keyhints_native_operator_pending`: `d` shows motions and `i`/`a` text
  objects; Esc cancels.
- `keyhints_native_visual_prefix`: Visual `g` shows its continuation; Esc
  clears and exits cleanly.
- `keyhints_standalone_hidden`: standalone `h` opens no panel.
- `keyhints_transparent_background`: colored tmux capture of the panel contains
  no background SGR (`48`/`40-47`), only foreground styling.
- `keymaps_overlay`, `mapping_conflict_warning`: registry overlay + override
  conflict warning/removal.

### Native UI, notifications, messages (4 checks + existing messages check)

- `command_popup_completion_and_resize`: command popup shows `:mes` and
  `messages` suggestion; `Tab` completes; resize 140x40 -> 70x20 reflows within
  bounds and restores; Esc closes cleanly.
- `search_popup_feedback_cancel`: search popup shows `/zzz` + `No matches`
  incrementally; Esc restores prior `/beta [2]` state and cursor.
- `notifications_error_dismiss_and_history`: `:notacommand` displays an ERROR
  notification; Esc dismisses it from screen; `:messages` still contains the
  full error; `:messages clear` empties history.
- `messages_history_and_clear` (regression): overlay shows history; clear yields
  `No messages`.
- `.rs` overrides verified in `config_ui_customization`:
  - keyhint single border + magenta key color (`┌─ NORMAL` observed),
  - cmdline `position("center").border("double").show_completion(false)`
    (`╔═ Command` vertically centered, no suggestion list),
  - search `border("single").show_count(false)` (`┌─ Search · /`, no count),
  - notifications `position("bottom_left").duration_ms(1500).persist_errors(false)`
    (error appeared bottom-left and auto-expired; history retained),
  - Insert mapping `jk` hint: `config_insert_mapping_hint_dispatch` showed
    `INSERT · prefix j` and `k` returned to Normal.

### Directory buffers (15 checks)

Existing directory suite unchanged and passing: open hidden default, metadata
columns, hidden toggle, `l`/`h` navigation, Enter open file, create file,
create directory, rename, cross-directory move, delete confirm n/y, copy,
refresh, unsaved guard/discard, close Esc, explicit path/q close. Core/FS tests
also cover collisions, invalid paths, permission failures, rollback, and
transactional pending-edit preservation.

### Floating terminal (19 checks)

- `terminal_float_open_normal`: `Ctrl-\` opens the 75% centered panel: **105x29
  at x=17,y=5** on 140x40 (asserted from screen).
- `terminal_float_shell_io`: interactive shell variable/output.
- `terminal_float_hide_from_terminal_mode`, `terminal_float_reopen_preserves_state`:
  `Ctrl-\` in Terminal hides, preserves process/state, reopens same instance.
- `terminal_float_same_process`: repeated toggles keep the same shell PID and
  no duplicate child shells.
- `terminal_float_resize_geometry`: real `stty size` = **26 103** at 140x40,
  **15 65** at 90x25, **26 103** restored.
- `terminal_float_exit_restart`: exiting shell leaves exited panel; hide/reopen
  restarts fresh process with different PID.
- `terminal_float_close_separate`, `terminal_ex_command_floating`: hide versus
  `:TerminalClose`; `:terminal [cmd]` uses same floating layout.
- `terminal_toggle_insert_mode`, `terminal_toggle_visual_mode`,
  `terminal_toggle_operator_pending_mode`, `terminal_toggle_cmdline_mode`:
  global `Ctrl-\` toggles from each mode and returns cleanly to Normal.
- `terminal_toggle_intercepts_shortcut`: `cat > file` in the terminal; `Ctrl-\`
  hides without forwarding byte `0x1c` (file remains zero bytes), reopens same
  instance.
- `config_terminal_geometry_override`: `.rs` `width_percent(50).height_percent(50).border("double")`
  produces 70x19 panel at x=35 with `╔═ Terminal 1` and 16x68 PTY.
- TUI geometry tests verify 75% defaults, centering, config overrides, 20x10
  clamp to full width + min height, and no-panel below 8x4.

### Regression checks

Startup/options (3), syntax/languages/folding (7), finders (4), macros (1),
multicursor (1), clipboard headless (1), wrapping/resize (2), Unicode/space/save
(2), substitute/undo (1), splits/native `Ctrl-W q` close/buffers (2), strings,
config init/rebuild/statusline (3), clean exit (1): all PASS.

## Mapping audit evidence

- No `FindFile` / `Find File` command, mapping, or Which-Key description:
  exhaustively checked by `lugide-ex` and app mapping audit tests; `findfile`
  and `FindFile` parse as `Unknown`.
- Requested native fuzzy finder retained: `<Leader>ff` ->
  `:FindFiles<CR>`, plus buffer/recent/directory finders and all finder
  tmux/unit tests pass.
- `<Leader>q` removed; no leader mapping duplicates native window management
  (`Ctrl-W c/q/o/s/v/+/-/>/</=`); splits test now closes via native `Ctrl-W q`.
- No duplicate same-mode LHS, duplicate leader actions, or duplicate mapping
  descriptions in defaults.

## Keymap verification matrix

See [KEYMAP_MATRIX.md](KEYMAP_MATRIX.md). All rows are PASS, including native
prefix discovery, transparent panel, mapping audit, UI popups/search/
notifications/messages, terminal global modes/interception/geometry/config, and
existing editing/regression coverage.

## Known limitations / untested platforms

- Native UI is not a Lua-driven Noice/Nui clone: no arbitrary routes/filters/
  component expressions/animations; notifications have 8-line visual cap with a
  clear pointer to full `:messages` history; no mouse dismissal.
- Command completion covers the first command token (not path or argument
  completion).
- Native prefix hints cover curated fixed native prefixes; parameter prompts
  (`f`, registers, counts) are not character-choice hint lists.
- Only one built-in floating terminal layout/instance; no numbered terminal
  mappings yet (manager keyed by instance for future `.rs` config); panel
  hidden below 8x4 available.
- Windows/macOS native clipboard and iTerm2 live graphics were not tested on
  this Linux host; native `arboard` clipboard live copy was not run to avoid
  altering the user clipboard. Kitty graphics behavior is unchanged from the
  prior validated milestone.
- Color appearance depends on host terminal palette/truecolor support; tmux
  capture verifies absence/presence of SGR attributes but cannot validate
  subjective color rendering.
