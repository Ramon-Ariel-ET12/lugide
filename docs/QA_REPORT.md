# Lugide QA Report

## Scope and environment

This validation covers the UX and architecture corrections milestone:

- persistent full-width bottom which-key/keymap panel (no inactivity timeout,
  deterministic exact/prefix handling, live registry synchronization);
- completed Oil-style directory buffers (metadata columns, creation/deletion/
  moves, unsaved-edit guards, discard, transactional failures);
- lualine-style segmented default statusline with Rust configuration overrides;
- centered native floating terminal toggled by `Ctrl-\` from Normal and Terminal
  modes, preserving the same shell process across hide/reopen, with separate
  close and predictable restart after exit.

Validation ran on Linux Wayland with rustc/cargo 1.100.1, tmux 3.8a, kitty 0.51.1:

- `cargo test --workspace` — **111 passed, 0 failed**
- `cargo fmt --all -- --check` — PASS
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` — PASS
- `cargo build --workspace --release --locked` — PASS
- `./scripts/tmux_qa.sh` — **58 passed, 0 failed, 0 skipped**
- `cargo check --workspace --all-features` — PASS
- Extension workspace check/load was revalidated in the earlier milestone QA
  (no extension protocol changes beyond mapping descriptions were made).

## Automated test results

| Suite | Result | New/updated coverage |
|---|---:|---|
| `lugide-input` unit tests | 2 passed | Pending prefixes never expire; exact mapping wins deterministically over longer prefix; Esc cancels pending without forwarding; normal Esc unaffected |
| `lugide-core` unit tests | 10 passed | Existing message/wrap/keyhint/conflict tests |
| `lugide-core` feature integration tests | 11 passed | New: Oil directory startup/discard/collision/invalid-path preservation; floating terminal toggle lifecycle, ex commands, statusline model; statusline model for file/directory/terminal/search/selection/readonly/modified; directory metadata columns; existing macro/multicursor/syntax/clipboard/wrap tests |
| `lugide-tui` tests | 8 passed | New: full-width bottom keyhint panel corners/width at 20/40/80/120 widths + tiny clipping; segmented default statusline render across file/modified/readonly/search/selection/directory/terminal contexts; narrow statusline adaptation and config overrides/order/conditions/custom component; floating terminal geometry min/max/center/resize; directory icon/size/permissions/mtime columns and narrow fallback |
| `lugide` app tests | 5 passed | Default registry hints; config/extension nested hints; prefix persistence >60s simulated with Esc cancellation; `<C-\>` mappings in Normal/Terminal; terminal Ex mapping dispatch; built-in override |
| `lugide-fs` tests | 9 passed | Metadata field population/display (icon, size, permissions, mtime), entry line lookup, existing collision/invalid/readonly/rollback tests |
| `lugide-finder` tests | 7 passed | Existing finder tests |
| `lugide-syntax` tests | 43 passed | Existing syntax tests |
| `lugide-clipboard` tests | 6 passed | Existing clipboard tests |
| `lugide-config` / SDK tests | 5 + 4 passed | Default statusline components; validation of colors/custom components/conditions; snapshot parsing of SDK statusline JSON; SDK builder customization/order/conditions/custom component; legacy snapshot defaults |
| Doc test | 1 passed | Config SDK example |

Total: **111 passed, 0 failed, 0 ignored**.

## tmux end-to-end QA (`scripts/tmux_qa.sh`)

Isolated server `lugide-qa-e2e`, `-f /dev/null`, temp HOME/XDG/workspace/tmp,
`SHELL=/bin/sh`, headless clipboard/terminal environment, cleanup trap; refuses
to reuse an existing socket.

**Result: 58 passed, 0 failed, 0 skipped.**

### Keymap panel (5 checks)

- `leader_keyhints_bottom_panel_persistent`: pressed Space; verified full-width
  bottom border line length 140 and description content; waited 1.4 s and
  verified still visible; pressed `f`; verified nested `<Space>f` panel; waited
  1.4 s again; pressed `f` and verified the real file finder opened; tested
  explicit Esc cancellation after another >1 s pause.
- `keyhint_resize_layout`: kept panel open while resizing 140x40 -> 90x25 ->
  140x40; verified full-width border 90 columns with right corner and restored
  state.
- `keymaps_overlay`, `mapping_conflict_warning`: unchanged regression plus new
  `<C-\>` mapping listed.
- `config_mapping_hint_dispatch`: after editing the isolated Rust config project
  with `config.noremap(Mode::Normal, "<Leader>z", Action::Messages)`, rebuilt
  and verified `<Leader>z` appeared in the live keyhint panel and opened the
  Messages overlay.

### Directory buffers (15 checks)

`directory_open_hidden_default`, `directory_columns` (icons, sizes, permission
bits, modification dates), `directory_hidden_toggle`, `directory_navigation_l_h`,
`directory_open_file_enter`, `directory_create`, `directory_create_dir` (new
`created_dir_qa/` line), `directory_rename`, `directory_move`,
`directory_delete_confirm_n_y`, `directory_copy`, `directory_refresh`,
`directory_discard_and_guard` (E37 blocks navigation with pending edits; `:e!`
discards without filesystem changes), `directory_close_esc`,
`directory_explicit_path_and_q_close`.

Automated tests additionally cover startup with a directory argument, deleting
a line, creating files/directories, collisions/invalid paths preserving pending
edits, permission failures, readonly detection, symlink traversal rejection,
recursive delete policy, rollback, and direct copy/move/create/delete APIs.

### Statusline (2 tmux checks + unit/TUI tests)

- `startup_defaults_no_config`: verifies default segmented components (`NORMAL`,
  filename, `plain`, cursor, `100%`, `UTF-8`, `LF`, `│`) without config files.
- `statusline_updates`: modified `[+]` marker appears and clears after undo;
  `/beta [2]` search count appears and hides after `:nohlsearch`; Visual mode
  and selection info appear.
- `statusline_narrow_resize`: resize 140x40 -> 60x20 -> 140x40 keeps mode and
  filename readable and restores full components (including `UTF-8`).
- Directory and terminal statuslines verified in their respective tmux checks
  (`[dir]` with selected metadata; `TERMINAL` + `[Terminal]` + terminal panel).
- `config_statusline_customization`: edited the `.rs` config with
  `separator(" | ").accent("magenta").disable("path").disable("encoding").add_custom("custom", "WORK", StatuslineSection::Right)`,
  rebuilt, and verified the custom separator, disabled encoding component, and
  custom `WORK` component rendered (accent color config validation covered by
  unit/snapshot tests).

### Floating terminal (9 checks)

- `terminal_float_open_normal`: `Ctrl-\` in Normal opens centered floating panel
  with border, title, `TERMINAL`, statusline/footer.
- `terminal_float_shell_io`: interactive shell variable and output in panel.
- `terminal_float_hide_from_terminal_mode`: `Ctrl-\` in Terminal hides panel,
  returns Normal, preserves process.
- `terminal_float_reopen_preserves_state`: reopen retains prior scrollback/
  output.
- `terminal_float_same_process`: repeated toggles keep the same shell PID and
  no duplicate child shell processes.
- `terminal_float_resize_geometry`: real `stty size` output matched panel
  geometry at 140x40 (`24 96`), 90x25 (`13 61`), and restored 140x40.
- `terminal_float_exit_restart`: exiting the shell leaves the exited panel
  visible in Normal mode; hide then reopen starts a fresh shell with a new PID.
- `terminal_float_close_separate`: hide preserves process; `:TerminalClose`
  terminates/removes panel separately.
- `terminal_ex_command_floating`: `:terminal echo ...; sleep 20` opens floating
  command terminal and closes via `:TerminalClose`.

### Regression checks

Startup/options (3), syntax/languages/folding (7), finders (4), macros (1),
multicursor (1), clipboard headless (1), messages (1), wrapping/resize (2),
Unicode/space/save (2), substitute/undo (1), splits/buffers (2), config
init/rebuild (2), clean exit (1): all PASS.

## Clipboard platform coverage

- Unit-tested: mock round-trip, provider error propagation/order, OSC 52 UTF-8/
  tmux wrapping/size cap, bounded queue/shutdown (6 tests).
- Headless tmux: `"+yy` emits OSC 52 without touching system clipboard; `"+p`
  reports unsupported paste and leaves buffer intact.
- Native `arboard` provider compiled on Linux with Wayland data-control; live
  native clipboard paste/copy was **not** run to avoid altering the user's
  clipboard. Windows/macOS native clipboard was not tested.
- Insert `<C-r>+` remains unsupported (documented).

## Keymap verification matrix

See [KEYMAP_MATRIX.md](KEYMAP_MATRIX.md). All rows are PASS, including new
`Ctrl-\`, persistent keyhint panel/resize, `.rs` mapping hint dispatch,
directory guard/create-dir/columns, statusline context, and floating terminal
lifecycle.

## Known limitations / untested platforms

- Terminal floating layout is the only built-in terminal layout; numbered
  terminal mappings are not added yet (manager is instance-keyed for future
  config). Very small terminals below 12x5 usable area show no floating panel.
- Statusline has no Git/LSP/diagnostics (not implemented in Lugide), no arbitrary
  Lua/Vimscript expressions; custom components are typed Rust static text with
  conditions. ANSI color themes depend on host terminal palette; `#rrggbb`
  colors require truecolor support.
- Keymap hints have no arbitrary custom grouping trees or `<expr>` conditions.
- Windows/macOS native clipboard and iTerm2 live graphics were not tested; Kitty
  graphics regression from the prior milestone remains unchanged (no graphics
  protocol code modified in this milestone).
- No interactive native clipboard or graphics host check was re-run here; this
  milestone validated terminal geometry and text UI rigorously through tmux,
  unit/integration tests, and Cargo checks.
