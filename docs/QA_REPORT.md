# Lugide QA Report

## Scope and environment

This milestone added native Tree-sitter syntax/folding, Oil-style directory
buffers, nucleo fuzzy finder, macros, clipboard integration, which-key hints,
notification history, wrapping-aware navigation, multicursor editing, complete
built-in defaults, and associated Rust configuration/UI/extension regression
checks. Validation covered:

- `cargo test --workspace` (all unit/integration tests)
- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- `cargo build --workspace --release --locked`
- `./scripts/tmux_qa.sh` (isolated tmux end-to-end application QA)
- Direct Kitty graphics regression and direct Kitty syntax-color screenshot
- Extension workspace load regression (`examples/extensions/lugide-example`)
- Config init/rebuild and legacy TOML migration in isolated XDG directories

Environment: Linux Wayland, rustc/cargo 1.100.1, tmux 3.8a, kitty 0.51.1.

## Automated test results

| Suite | Result | Coverage |
|---|---:|---|
| `lugide-syntax` tests (5 files) | 43 passed | detection (14 languages + extras/shebang/filenames/content), highlights, folds, incremental edits, Unicode/error tolerance |
| `lugide-fs` tests | 9 passed | directory model/render/parse round-trip, create/rename/move/copy/delete/recursive policy, collisions/invalid/unsafe symlink validation, staging rollback |
| `lugide-finder` tests | 7 passed | async collection/cancellation, hidden/.gitignore, nucleo ranking, Unicode indices, nonblocking large sets |
| `lugide-clipboard` tests | 6 passed | mock copy/paste, error propagation, provider ordering, OSC 52 UTF-8/tmux wrapping/size cap, queue bound/shutdown |
| `lugide-core` unit tests | 10 passed | notification history dedup/bounds/errors, wrap navigation metrics/vertical movement, keyhint grouping/modes/conflicts |
| `lugide-core` integration features | 8 passed | macros (record/play/count/@@/recursion/undo), multicursor selection/replacement/Unicode/undo, directory full workflow + confirm + copy + hidden/open/navigation, syntax highlight + folds + fold nav, clipboard `+` registers/visual, message history/clear, wrapping j/Ctrl-D/resize, smart indent/dedent |
| `lugide-tui` tests | 3 passed | keyhint popup rendering/clipping, finder popup rendering/empty state, matching bracket pair |
| `lugide` binary tests | 2 passed | default leader mappings/keyhints from registry, user mapping override of builtin |
| `lugide-config` / SDK tests | 6 passed | productive default options, new option canonical names/overrides, legacy snapshot defaults, SDK snapshot output, typed actions |
| Doc tests | 1 passed | config SDK example |

No tests were skipped. Total workspace test count: 95 passed, 0 failed.

## tmux end-to-end QA

`scripts/tmux_qa.sh` uses isolated tmux server socket `lugide-qa-e2e` with
`-f /dev/null`, temp HOME/XDG/workspace, headless clipboard environment (unset
`DISPLAY`/`WAYLAND_DISPLAY`/SSH/TMUX variables), and a cleanup trap. It refuses
to reuse an existing socket/server.

**Result: 42 passed, 0 failed, 0 skipped** (release binary rebuilt after the
final multicursor fix).

Check groups:

| Area | Checks | Result |
|---|---|---:|
| Startup/defaults/options | `startup_defaults_no_config`, `options_defaults`, `options_runtime_set` | PASS |
| Syntax/languages/folding | `syntax_highlighting`, `language_detection_required`, `language_detection_extra`, `fold_toggle_hide_reveal`, `fold_commands_zc_zo_zM_zR_zj_zk` | PASS |
| Hints/keymaps/conflicts | `leader_keyhints_popup_nested`, `keymaps_overlay`, `mapping_conflict_warning` | PASS |
| Directory buffers | `directory_open_hidden_default`, `directory_hidden_toggle`, `directory_navigation_l_h`, `directory_open_file_enter`, `directory_create`, `directory_rename`, `directory_move`, `directory_delete_confirm_n_y`, `directory_copy`, `directory_refresh`, `directory_close_esc`, `directory_explicit_path_and_q_close` | PASS |
| Fuzzy finder | `finder_files`, `finder_buffers`, `finder_recent`, `finder_directories` | PASS |
| Macros/multicursor | `macros_record_play_repeat_undo`, `multicursor_ctrl_n_ctrl_p_replace_undo` | PASS |
| Clipboard headless | `clipboard_plus_copy_paste_headless` | PASS |
| Messages/wrapping/resize | `messages_history_and_clear`, `wrapping_j_and_ctrl_du`, `wrapping_resize` | PASS |
| Files/unicode/save | `unicode_and_space_filenames`, `leader_save` | PASS |
| Regression/editability | `substitute_undo_redo`, `splits_and_leader_q`, `buffers_bnext_bprevious`, `terminal_pty_and_escape` | PASS |
| Config/exit | `config_init_starter`, `config_rebuild`, `clean_exit_qa` | PASS |

The script discovered one real multicursor bug during development (multi-character
replacement on the last occurrence used post-edit coordinates and produced
`REP bar RPE`); the cursor coordinate mapping was fixed to capture pre-edit
offsets and the script now passes. Other earlier script assumptions fixed
during integration: Escape+next-key coalescing in raw terminal automation
(small key delays), ANSI 256-color inspection for `38;5;5` keyword color (not
just SGR 35), nested messages overlay scroll, and rustup environment
propagation under isolated HOME.

## Regression and manual coverage

- **Extension load**: copied `examples/extensions` into isolated XDG, fixed SDK
  path, rebuilt headless; startup reported `Extensions loaded: lugide-example`.
- **Config migration**: legacy TOML with leader/timeout/options/mappings and new
  options converted via `:LugideMigrateConfig`, `config.toml` preserved,
  generated Rust project compiled/applied via `:LugideRebuild`, snapshot created.
- **Direct Kitty graphics regression**: launched release Lugide directly in
  Kitty 0.51.1; `:terminal` emitted a 32x32 raw Kitty image (multi-chunk
  forwarding was also exercised in the earlier milestone QA). Screenshot pixel
  analysis before close found 1,326 red image pixels; after closing the terminal
  split the red image pixels were 0 (cleanup verified).
- **Direct Kitty syntax screenshot**: `main.rs` rendered with Rust status
  indicator and colored tokens (keyword/function/string/gutter styles) in a
  1920x1080 Wayland screenshot.
- **tmux passthrough/graphics**: regression covered by prior direct Kitty +
  isolated tmux QA in the repository history; not modified by this milestone's
  rendering changes beyond preserving graphics placement flow. Current script
  explicitly leaves `allow-passthrough off` and treats graphics as separate QA.

## Clipboard platform coverage

- Unit-tested: mock provider round-trip, failure/error reporting, OSC 52 UTF-8
  base64 encoding, tmux DCS wrapping, 100,000-byte cap, provider selection from
  env hints, bounded queue, shutdown.
- Headless tmux scripted test: `"+yy` emits OSC 52 copy without touching the
  system clipboard; `"+p` reports `clipboard provider is not supported: OSC 52
  paste is not reliably supported` and leaves the buffer unchanged.
- Native `arboard` provider (Wayland data-control enabled) was compiled and
  code-inspected on Linux. Live native system clipboard copy/paste was **not**
  run to avoid altering the user's clipboard; Windows/macOS native clipboard
  behavior was not tested in this environment.
- Insert `<C-r>+` clipboard insertion remains a documented limitation.

## Keymap verification matrix

See [KEYMAP_MATRIX.md](KEYMAP_MATRIX.md). It contains every new default mapping,
leader prefix/nested hints/cancellation/conflict checks, directory context
mappings, macros/multicursor/folding keys, finder/command-line/terminal keys,
and existing regression mappings with results.

## Known QA gaps / limitations

- No Windows/macOS native clipboard or graphics host was available; OSC 52 and
  mock providers are verified headlessly.
- Kitty graphics direct verification used a raw 32x32 image rendering/cleanup
  smoke, not every protocol feature (Unicode placeholders and animations are
  documented unsupported).
- Disk-full save failure was not injected; filesystem error handling was tested
  via read-only files/directories, collisions, concurrent changes, and fs
  rollback tests.
- iTerm2 graphics path was not interactively tested in iTerm2.
- Extension search-provider RPC and rich extension context actions remain
  deferred; extension command/mapping/event/notification/edit flows and
  transactional rebuild regressions were verified.

## Result summary

| Area | Passed | Failed | Skipped | Notes |
|---|---:|---:|---:|---|
| Rust unit/integration/doc tests | 95 | 0 | 0 | workspace-wide |
| tmux scripted checks | 42 | 0 | 0 | isolated server, headless env |
| Direct Kitty graphics regression | PASS | 0 | 0 | image rendered/removed |
| Direct Kitty syntax color check | PASS | 0 | 0 | screenshot |
| Extension load regression | PASS | 0 | 0 | example workspace |
| Config migration/rebuild | PASS | 0 | 0 | isolated XDG |
| Native system clipboard (live) | NOT RUN | — | — | mock + OSC 52 verified; no user clipboard touched |
| iTerm2 inline images | NOT RUN | — | — | documented env-hinted path |
