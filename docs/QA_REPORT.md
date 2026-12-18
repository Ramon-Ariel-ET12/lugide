# Lugide QA Report

## Scope

This validation covers the spatial-navigation, notification, Finder, Esc,
Which-Key, folding, jump-movement, and scrolloff milestone while preserving all
prior native UI, border, terminal, config, and editing guarantees:

- **geometry-based window navigation**: `Ctrl-W h/j/k/l`/arrows compute
  candidates from actual post-border/post-separator `WindowRect`s, require
  strict directional placement, prefer positive orthogonal overlap and nearest
  facing-edge distance, use the active cursor's orthogonal screen coordinate and
  layout order as deterministic tie-breakers, retain focus at boundaries, and
  work after gap-aware resize, `Ctrl-W x` slot swap, and window close; tests
  cover 2-pane, T-shaped, cross/unequal quadrants, full-height cursor-aligned
  selection, partial/no overlap, narrow and deeply split layouts;
- **notification policy**: structured `NotificationClass` (`UserFacing`,
  `UiTransition`, `InternalDiagnostic`); only user-facing events create toasts
  and enter the user-visible `:messages` log. Floating terminal open, hide,
  reopen, close, normal exit status 0, launch-failure double-exit, terminal
  titles, and extension host logs are retained as structured internal history
  without toast noise; real errors, mapping conflicts, spawn/write/resize
  failures, and nonzero terminal exits remain visible warnings/errors;
- **Finder path formatting**: one authoritative
  `format_path`/`PathFormatContext` used by Files, Directories, GitFiles, Grep,
  Buffers, Recent, and preview titles: workspace-relative first, `~/` outside
  workspace, absolute otherwise; lexical normalization, `/` separators, spaces
  and prefix-sibling safety; each path displayed once with separate metadata;
- **Finder live grep and preview**: native `SearchPattern` semantics
  (`\<`, `\>`, `\c`, `\C`, editor `ignorecase`/`smartcase`), centered
  whitespace-preserving snippets with mapped highlight indices, invalid-regex
  diagnostics, model/published-query separation hiding stale rows and gating
  Enter, session result limits, location-focused preview scans up to 2 MiB,
  automatic horizontal preview scroll around the selected match, and
  open-at-line/column;
- **Esc cancellation**: centralized clean cancellation for pending mapping
  prefixes at any depth, native prefixes/operators/counts/registers, macro
  record/replay (no more `E354` on cancel), command/search prompts, Finder,
  Overlay, Confirm, and the display-only Which-Key root view (consumed at the
  top boundary without leaking to Insert/Visual), while preserving Normal/
  Visual/Insert clean-state behavior and distinct Backspace rewind;
- **removal of the redundant `<Leader>?` / `:Keymaps` panel**: default mapping,
  Ex command/aliases, `EditorAction::ShowKeymaps`, rendering/overlay path,
  config-SDK `Action::Keymaps`, help and docs references removed;
- **context-aware, registry-driven Which-Key**: typed `MappingContext` (mode,
  text/directory/terminal buffer type, filetype, buffer id, editor/explorer/
  finder/overlay/prompt/floating-terminal surface, fold availability),
  context-aware registration APIs, one native binding/prompt catalogue
  registered through `MappingEngine` (`set_native_mapping`,
  `set_native_prompt`), and registry-only hint discovery with no renderer-side
  or keyhints-side hardcoded list; live updates on focus/buffer/filetype/mode/
  runtime/config/extension/leader changes and no duplicates;
- **folding state and presentation**: collapse state decoupled from viewport;
  scrolling never mutates fold state; renderer and core clamp a viewport top
  inside a closed fold back to its header and never render hidden lines; fold
  identities remap across edits and undo/redo and validate against syntax folds;
  nested folds remain independently closed; distinct bold bright placeholder
  `▸ [folded: N lines]` plus header summary; hidden lines skipped by movement;
- **Shift jump movement**: `H/J/K/L` and Shift+arrows move by configurable
  `jumpstep` (default 5) in Normal/Visual, clamping boundaries, skipping closed
  folds, extending Visual selections without dropping anchors, configurable via
  `:set jumpstep` and Rust SDK; Insert uppercase text is untouched; crossterm
  and raw CSI modified arrows (`ESC[1;2A` etc.) preserve modifiers; conventional
  screen motions preserved on `gH`/`gM`/`gL`/`M`, join preserved on `gJ`/
  `g<C-j>`;
- **comfortable scrolling**: configurable `scrolloff` (default 5 lines) and
  `sidescrolloff` (default 2 columns) applied in core across Normal/Visual/
  jump/half-page/page/wrap/fold movement and resize, measured in rendered rows
  including wrapped lines and fold placeholder rows, with safe clamping for
  short/narrow viewports and independent per-window state;
- all prior guarantees re-verified: single global statusline, visible
  lightcyan/gray default borders and focus distinction, editor split separator
  borders, Finder two-column preview, terminal 80% lifecycle, Which-Key
  persistence/rewind/root dispatch/transparency, notification layout, config
  rebuilds, and directory buffers.

## Automated test results

Commands actually executed on Linux/Wayland with rustc/cargo 1.100.1, tmux 3.8a:

- `cargo fmt --all -- --check` — PASS
- `cargo test --workspace --no-fail-fast` — **171 passed, 0 failed**
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` — PASS
- `cargo check --workspace --all-features --locked` — PASS
- `cargo build --workspace --release --locked` — PASS
- `cargo check --manifest-path examples/extensions/Cargo.toml` — PASS
- `scripts/tmux_qa.sh` against fresh release binary — **100 passed, 0 failed,
  0 skipped**

### Test breakdown (171)

| Suite | Passed | Coverage highlights |
|---|---:|---|
| `lugide` app unit tests | 14 | Global terminal shortcut across modes/override; Finder/terminal dispatch; mapping audit; default leader hints; prefix persistence/Esc; exact vs prefix; native prefix discovery; Backspace rewind Leader/f/root; root catalogue syncs modes/registry/leader/native navigation; **contextual registry-driven Which-Key matrix (explorer/source/visual/insert/floating/finder/filetype/buffer/runtime/extension), no duplicate entries, no hardcoded list, Leader+? and :Keymaps removed** |
| `lugide-input` | 7 | Pending prefixes never expire; exact wins; Esc cancels; Backspace rewinds arbitrary depth; rewind in all modes; mode mutation invalidates stale prefixes; stale cross-mode Backspace consumed; provenance tracking/extension cleanup; **context metadata matching, native descriptor/prompt registry, origin-preserving APIs** |
| `lugide-core` unit | 19 | Notifications coalescing/expiry/persisted errors; keyhints grouping/conflicts; wrapping; statusline; messages; terminal lifecycle; complete registry root catalogue/native prefix discovery; **spatial neighbor scoring (direction-only, overlap, distance, cursor tie-break, no-overlap fallback; T/quadrant/unequal/full-height cases)**; buffer/fold helpers |
| `lugide-core` feature tests | 23 | Native hints; global terminal modes; command completion/incremental search; notification history; **terminal transition silent logging vs real warnings/errors**; open-at; terminal exit focus; macros/multicursor/directory/statusline/wrapping; **spatial navigation with irregular splits, resize, swap, close, narrow layout**; **folding stability across scroll/resize/focus/edit/undo/redo and nested expand**; **Esc cancellation across 14 pending native/operator/macro/register/prompt states with no errors/stale state**; **Shift jump config/folds/Visual/Insert literal text**; **scrolloff/sidescrolloff across movement/folds/wrap/resize/splits/short viewports** |
| `lugide-ex` | 3 | `FindFiles` works, `FindFile` remains Unknown; completion; `:FindGrep`/`:FindGitFiles`/`:FindCommands` parsing; `:Keymaps` removed |
| `lugide-finder` | 14 | Provider/session ranking/cancellation; live grep smartcase/ignore/binary/limits/highlights; bounded preview/syntax/focus/CRLF/binary/missing/empty; latest-wins async preview; stale rejection; **path formatter workspace/home/absolute priority, lexical normalization, spaces, symlinks, prefix siblings, missing root**; **provider metadata/no duplicate paths and GitFiles active-workspace formatting**; **search flags/word boundaries/options, centered long snippet highlight mapping, whitespace snippets, invalid regex error, session limit enforcement, >128 KiB location-focused preview** |
| `lugide-tui` | 20 | Transparent full-width keyhint panel; prompts/completion/feedback/disabled fallback/custom border/background; two-column finder preview/focus/marker/highlights; notifications 45% cap/compact/wrap/no overlap/custom/disabled; overlay/confirm; Card header/body/footer/focus; LayoutManager/statusline; default lightcyan/gray borders + focus; editor split separators/focus/resize; floating geometry; statusline; directory metadata; **folded rendering indicator/count/summary style and top-inside-fold scroll safety**; **long preview line auto-horizontal scroll + selected-match highlight**; **raw CSI and crossterm Shift+arrow modifier decoding** |
| `lugide-config` | 7 | UI defaults/validation/scoped customization/snapshot compatibility; **default scrolloff=5, sidescrolloff=2, jumpstep=5 and option set/query/override round-trip** |
| `lugide-config-sdk` | 5 | Complete default snapshot incl. 80% terminal/45% notifications/finder/rounded borders; typed UI/options builders; invalid builder rejection |
| `lugide-fs` | 9 | Directory model/plan/rollback/errors regressions |
| `lugide-syntax` | 43 | Detection/folding/highlights/incremental regressions |
| `lugide-clipboard` | 6 | OSC 52/provider/worker regressions |
| Doc test | 1 | SDK example compiles/runs |

## tmux end-to-end QA (`scripts/tmux_qa.sh`)

Isolated server `lugide-qa-e2e`, `-f /dev/null`, temp HOME/XDG/workspace/tmp,
`SHELL=/bin/sh`, headless clipboard/graphics, cleanup trap; refuses to reuse an
existing socket. Ran against fresh `target/release/lugide`: **100 passed, 0
failed, 0 skipped**.

New checks in this milestone (all prior 92 checks also retained and passing):

- `spatial_window_navigation_geometry`: irregular 3-pane layout
  (`recent_target.txt` top-left, `finder_target.txt` top-right, `scratch.txt`
  full-width bottom); Right/Left/Up/Down checked against real statusline active
  filenames, Left/Right from full-width bottom stayed put, `Ctrl-W x` swap moved
  the active slot and Left followed the new geometry, `:only` restored state.
- `fold_state_scroll_resize_stability`: `fold_scroll.rs` closed with `zc`
  rendered `▸ [folded:` and hid `hidden_secret_*`; PageDown, resize
  140x40→100x26→140x40 kept the fold closed and the hidden body unrendered;
  `zo` on the header revealed the body.
- `shift_jump_and_scrolloff_margins`: `long_preview.txt` `J` jumped to `6:1`,
  raw CSI Shift+Down (`1b 5b 31 3b 32 42`) jumped to `11:1`, `K` returned;
  Visual `J` extended to `11:1`; Insert `HJKL` remained literal text and undo
  restored; 40 `j` moves kept line 41 within row 34 with scrolloff=5 and
  scrolled the top; 40 `k` moves restored top context at `1:1`.
- `which_key_explorer_context`: directory buffer `:Directory nested` + Leader
  pending + Backspace root showed explorer mappings
  (`Rename selected entry`, `Copy selected entry`, `Create new entry`) without
  source-buffer `Delete operator`/Visual mappings.
- `esc_cancels_pending_prefixes_cleanly`: `g`+Esc, `di`+Esc, macro `q`+Esc, and
  Leader+Esc cancelled without mapping errors, `E354`/invalid register messages,
  or stale Which-Key panel.
- `leader_question_panel_removed`: `<Leader>?` no longer opens any Keymaps panel
  or mapping; `:Keymaps` reports `E492: Not an editor command: Keymaps`.
- `finder_grep_invalid_regex_error`: `(` query in `:FindGrep` displayed
  `Regex error:` and Esc closed finder.
- `finder_grep_long_line_match_preview`: 260-column prefix + `needle_far_match`
  fixture appeared in grep results/preview with the selected match visible,
  and Enter opened `far_match.txt` at the match.
- `terminal_transition_notifications_silent`: opening, hiding, and closing the
  floating terminal emitted no `Floating terminal …` toasts; nonzero exit
  warning test still passed.

Also re-verified: default options (`scrolloff=5`, `sidescrolloff=2`,
`jumpstep=5`), full-width persistent keyhints/resize/root catalogue/native
dispatch, dynamic runtime mapping sync, Insert-prefix Backspace rewind and
double-Esc Insert exit (root Which-Key first, then Insert), all finder sources
and live grep, directory buffers, macros/multicursor/clipboard/messages,
wrapping/resize, statusline, splits/borders, floating terminal lifecycle and
geometry, config rebuild, and clean `:qa!` exit.

## Remaining limitations verified honestly

- Live grep walks the workspace on a cancellable worker and publishes results
  after the walk completes (no incremental batch streaming); stale generations
  are rejected and keep editor input responsive.
- Preview location scanning raises the read budget to 2 MiB when focusing a
  grep match; larger files beyond that bound still truncate/clamp. Horizontal
  preview scrolling is automatic around the selected match, not free scrolling.
- Path formatting is lexical (no symlink resolution/canonicalization); non-UTF-8
  path components are lossy.
- Finder offers one result per matching line (all occurrences highlighted in
  preview/snippet), not one row per occurrence.
- Native editor behaviour is registered as descriptors/prompts in the mapping
  registry for contextual discovery while native handlers dispatch the action;
  explicit user/config/runtime/extension mappings for the same keys resolve
  first. Arbitrary custom grouping trees and `<expr>` conditions remain absent.
- Fold state is syntax-range based and remaps line shifts/validates after edits;
  manual folds and cross-session fold persistence remain unimplemented.
- `H/J/K/L` jump defaults intentionally differ from Vim/Neovim `H`/`J`/`L`
  semantics; `gH`/`gM`/`gL`/`M` preserve screen motions and `gJ`/`g<C-j>`
  preserve joining.
