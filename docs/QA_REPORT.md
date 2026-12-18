# Lugide QA Report

## Scope

This validation covers the native UI system and the follow-up completion fixes:

- one notification renderer (legacy bottom-row notification/status renderer
  removed), compact content-sized notification Cards capped at 45% of viewport
  width, natural wrapping, compact spacing, top-region placement, collision
  avoidance, resize recalculation, dismissal, persistence, and bounded history;
- top-anchored command-line, search, completion, and notification layout managed
  centrally with a reserved global statusline;
- reusable Card rendering (integrated title in top border, padded body,
  separated footer row, visible borders, focused/unfocused styling) and a
  per-frame collision/reservation layout manager;
- **complete Which-Key mapping discovery**: the root catalogue after rewinding
  to the empty prefix shows all applicable root-level registered mappings and
  native bindings for the current mode (Leader, `<C-w>`, `g`, `z`, operator
  groups `d`/`c`/`y`, standalone `v` and other native root entries, user/config/
  runtime/extension mappings), deduplicated with live updates, mode awareness,
  leader changes, accurate ownership provenance, and display-only root pass-
  through so the next key still dispatches normally;
- **visible default panel borders and focus distinction**: every relevant
  default Card (keyhints, command/search, notifications, finder, separately
  bordered preview sub-panel, confirmation, overlay, terminal) has a visible
  rounded colored border with bright `lightcyan` default focus/border color;
  focused panels use bold configured colors while unfocused panels render a
  visible plain gray border (never DIM-only/faded/dark-teal); borders stay
  intact across resize and narrow layouts, and custom Rust border configuration
  remains scoped and honored;
- **editor split pane boundaries**: adjacent split windows reserve one-cell
  separator gaps rendered as box-drawing borders (`│`, `─`, junction glyphs),
  with bold bright active-adjacent segments and visible gray inactive segments;
  focus changes update styling immediately, and cursor/view/wrap/resize geometry
  accounts for separator gaps;
- floating terminal default geometry 80% x 80% of usable viewport (Card chrome
  excluded from PTY content), global `Ctrl-\` toggle, exit code 0 and nonzero
  auto-close/cleanup/focus restoration, hide vs close lifecycle;
- Telescope-style two-column Fuzzy Finder: search input and results left,
  bounded syntax preview right, match/focus highlighting, live grep source with
  context preview and open-at-match-location, git-file and command sources,
  asynchronous latest-wins preview worker, query cancellation, and preview
  scrolling;
- Which-Key Backspace rewind (arbitrary depths, counts, and complete root
  view), native prefix rewind, no accidental text/PTY edits, stale cross-mode
  prefix cleanup, and live synchronization with built-in/runtime/config/
  extension mappings and leader changes;
- exactly one global statusline at the absolute bottom (no per-window or
  per-panel duplicates);
- mapping audit preserving `:FindFiles` / `<Leader>ff` and removing redundant
  leader window mappings/`Find File`.

## Automated test results

Commands actually executed on Linux/Wayland with rustc/cargo 1.100.1, tmux 3.8a:

- `cargo fmt --all -- --check` — PASS
- `cargo test --workspace --no-fail-fast` — **153 passed, 0 failed**
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` — PASS
- `cargo check --workspace --all-features --locked` — PASS
- `cargo build --workspace --release --locked` — PASS
- `cargo check --manifest-path examples/extensions/Cargo.toml` — PASS
- `scripts/tmux_qa.sh` against fresh release binary — **92 passed, 0 failed,
  0 skipped**

### Test breakdown (153)

| Suite | Passed | Coverage highlights |
|---|---:|---|
| `lugide` app unit tests | 13 | Global terminal shortcut across modes/override; Finder/terminal dispatch; mapping audit; default leader hints; prefix persistence/Esc; exact vs prefix; native prefix discovery; **Backspace rewind Leader/f/root with complete catalogue**; **root catalogue syncs modes/registry/leader/native navigation**; **native C-w/g/operator/Visual root flow**; leader rebuild reparse |
| `lugide-input` | 7 | Pending prefixes never expire; exact wins; Esc cancels; Backspace rewinds arbitrary depth and preserves normal Backspace; rewind in all modes; mode mutation invalidates stale prefixes; **stale cross-mode Backspace is consumed, not forwarded**; **explicit origin tracking (`Builtin`/`Config`/`Extension`/`Runtime`) and extension cleanup preserving other layers** |
| `lugide-core` unit | 15 | Notifications coalescing/expiry/persisted errors; keyhints; wrapping; statusline; messages; terminal lifecycle helpers; **root catalogue merges native + live `MappingEngine` effective mappings with no duplicates**; **runtime/config/extension layers appear and disappear live**; **mode-aware root and exact mapping override**; **native prefix navigation, count rewind, mode-change discovery**; conflict detection include prefix-shadowing |
| `lugide-core` feature tests | 17 | Native hints; global terminal modes; command completion/incremental search preview+cancel; notification history/expiry/disable; `open_path_at`/`focus_buffer_at`; terminal exit focus restoration + hidden exit cleanup; macros/multicursor/directory/statusline/wrapping regressions |
| `lugide-ex` | 3 | `FindFiles` works, `FindFile` remains Unknown; completion commands; `:FindGrep`/`:FindGitFiles`/`:FindCommands` parsing + `command_names()` |
| `lugide-finder` | 11 | Provider/session ranking/cancellation; live grep smartcase/ignore/binary/limits/highlight indices; bounded preview/syntax/matches/focus/CRLF/binary/missing/empty/buffer snapshot; latest-wins async preview; query cancellation/stale-generation rejection |
| `lugide-tui` | 16 | Transparent full-width keyhint panel; prompts/completion/feedback/disabled top fallback/custom border/background; two-column finder preview/focus marker/selected-match highlight; notification 45% cap/compact/wrap/no overlap/custom/disabled; overlay/confirm shared Card; Card header/body/footer/focus; LayoutManager statusline reservation/collision/release/resize; single global statusline/no legacy row/terminal no internal statusline; **default lightcyan/gray borders and focus-state updates across keyhints, prompt, notification, finder + preview sub-panel, overlay, confirm, terminal; narrow/resize border safety; custom finder/popup border scoping**; **editor split pane separators, junctions, focus changes, and narrow resize safety**; floating 80% geometry/content sizes; statusline; directory metadata |
| `lugide-config` | 7 | New UI defaults (all panel borders default rounded/not none; top cmdline/search; compact spacing; 45% notification cap; 80% terminal; finder defaults), validation rejection, scoped customization, snapshot compatibility/UI overrides |
| `lugide-config-sdk` | 5 | Complete default snapshot incl. 80% terminal/45% notifications/finder/rounded default borders; typed builders for keyhints/cmdline/search/notifications max width/popup/terminal/finder; invalid builder rejection |
| `lugide-fs` | 9 | Directory model/plan/rollback/errors regressions |
| `lugide-syntax` | 43 | Detection/folding/highlights/incremental regressions |
| `lugide-clipboard` | 6 | OSC 52/provider/worker regressions |
| Doc test | 1 | SDK example compiles/runs |

## tmux end-to-end QA (`scripts/tmux_qa.sh`)

Isolated server `lugide-qa-e2e`, `-f /dev/null`, temp HOME/XDG/workspace/tmp,
`SHELL=/bin/sh`, headless clipboard/graphics, cleanup trap; refuses to reuse an
existing socket. Ran against fresh `target/release/lugide`: **92 passed, 0
failed, 0 skipped**.

### Key hints / Which-Key (17 checks)

- Leader panel full-width bottom-above-statusline, persistent through >1.1 s
  idle pauses, nested `<Space>f` group, continued `<Space>ff` opens finder, Esc
  cancels; resize 140→90→140 reflows panel to exact new width.
- Native `Ctrl-W`, `g`, `z`, operator-pending `d`, Visual `g`, standalone `h`
  hidden; transparent background verified with no background SGR inside panel
  rows (excluding global statusline).
- **Complete root catalogue after Backspace:** `<Space>f` → Backspace → Leader →
  Backspace → root shows `Leader`, `<C-w>`, `g`, `z`, `d`, `c`, `y`, `v` and
  native descriptions; next Backspace dismisses root and keeps text unchanged.
- **Native dispatch from root (display-only):** from root, `Ctrl-W` opens window
  continuations; Backspace returns to root; `g` opens `g` continuations;
  Backspace returns to root; `v` enters Visual mode and dismisses root; `d`
  enters operator-pending hints; Backspace returns to complete root.
- **Root dynamic runtime sync:** `:nnoremap`/`nnoremap <C-k> :Messages<CR>` appears
  as `<C-k>` in root view; after `:nunmap <C-k>` it disappears from root view.
- **Native/operator Backspace rewind:** `di` → `d` → root without editing; Insert
  mapping prefix `jq` Backspace consumed without inserting `j` and Normal text
  unchanged; native `d`/`c`/`y` root groups present.
- Dynamic `<Space>k` runtime mapping sync in Leader view; keymaps overlay and
  mapping conflict warning regressions pass.

### Directory buffers (15 checks)

Existing suite unchanged and passing: hidden default, metadata columns
(icon/name/size/perms/mtime), hidden toggle, `l`/`h`, Enter open file, create
file, create directory (`name/`), rename, cross-dir move, delete confirm n/y,
copy, refresh, unsaved guard E37 + `:e!` discard, Esc close, explicit
`:Directory nested` + `q` close.

### Fuzzy finder / grep / commands (7 checks)

- Existing sources files/buffers/recent/directories pass, including hidden
  exclusion and directory-buffer open.
- **Two-column Telescope UI:** finder rendered header/preview/footer and column
  divider; preview showed selected file contents, updated when moving selection
  (`scratch.txt` ↔ `scratch2.txt`), showed Rust syntax preview for `main.rs`,
  and `PageDown` scrolled an 80-line preview to later lines.
- **Live grep:** `:FindGrep`, query `beta` showed `scratch.txt` + `2:1` +
  `beta two` metadata; preview displayed surrounding context (`alpha one`,
  `beta two`); moving to second result moved focus marker to `▌3 beta three`;
  Enter opened at statusline `3:1`.
- **Commands source:** `:FindCommands` listed Ex commands, filtering
  `messages`, and Enter pre-filled `:messages` in command line.

### Native UI, cards, borders, statusline, and adjacent regressions (21 checks)

- Command popup at top with completion, Tab completion, reflow at 70x20.
- Search popup top with live count, cancellation restoring prior `/beta [2]`.
- Error notification displayed; Esc dismissed; `:messages` retained full error.
- **45% max width + wrapping + compact stack + collision + resize:** long
  unknown-command notification wrapped with full tail visible; card width ≤63
  at 140 cols (45%) and ≤36 at 80 cols (45%); no text on bottom statusline row;
  opening top command popup shifted notification below prompt footer without
  overlap; resizing restored correctly.
- **Single global statusline in splits:** vertical split showed two editor panes
  but exactly one `NORMAL` and one active filename in the bottom statusline row.
- **Card structure + statusline:** Messages overlay rendered integrated
  `╭─ Messages` title, divider `├`/`┤`, footer `j/k scroll`, with global
  statusline still at bottom.
- **Default visible borders + focus distinction (`default_panel_borders_and_focus_distinction`):**
  raw `capture-pane -e` ANSI rows verified visible bright lightcyan (`38;5;14`)
  colored border glyphs for focused cards and notification/default borders, and
  visible gray (`38;5;7`) non-bold/non-faint borders for unfocused Which-Key:
  Which-Key, command prompt, notification, Finder outer Card, Finder preview
  sub-panel (separately bordered and unfocused/gray while outer is focused),
  search popup, confirmation dialog, Messages overlay, floating terminal; all
  focused panels had bold + color, unfocused Which-Key and notification retained
  visible colored borders without bold/faint `DIM`; simultaneous focused command
  prompt + unfocused notification and focused command prompt + unfocused
  Which-Key were distinguishable; Finder borders survived resize 140x40 →
  100x30 → 140x40.
- **Editor split pane borders (`editor_split_panes_visible_borders_and_focus`):**
  `:vs` rendered a visible vertical box-drawing separator between panes with
  focused bright bold `│`; adding `:sp` rendered a horizontal `─` separator and
  junction; after `Ctrl-W j` focus move, the top vertical segment switched to
  visible gray (`38;5;7m│`, not bold) while the active bottom segment switched to
  bright bold lightcyan (`1m38;5;14m│`); focus styling updated immediately and
  `:only` restored one pane.
- `:messages` history/clear regression passes; statusline updates/narrow resize
  pass.
- Adjacent editor regressions in this group: macros, multicursor, clipboard
  headless, wrapping, Unicode/space filenames, save, substitute/undo, splits,
  buffers.

### Floating terminal (16 checks)

- Default centered panel **112x31 at x=14,y=4** on 140x40 (80% of usable
  140x39 viewport; Card border/footer included in panel but excluded from PTY
  content).
- Shell I/O works; hide from Terminal returns Normal; reopen preserves shell
  output; repeated toggles keep same PID and no duplicate children.
- Resize PTY sizes: **27 110** at 140x40 → **15 70** at 90x25 → **27 110**
  restored.
- **Exit code 0** auto-closed/cleaned panel, returned Normal + editor focus;
  reopening created fresh shell PID (**new process**).
- **Nonzero exit code 3** auto-closed panel, showed WARN `status 3`, returned
  editor.
- Hide preserved running process; `:TerminalClose` closed hidden instance;
  `:terminal [cmd]` opens floating command terminal and closes.
- Global `Ctrl-\` from Insert, Visual, operator-pending, Command-line modes
  works; Terminal-mode interception verified by `cat > capture` remaining empty
  (no `0x1c` forwarded) and reopening same instance.
- `.rs` terminal override: 50% double-border panel x=35 w=70 h=19 with **15 68
  PTY body**.

### Config, startup/options, syntax/folds, clean exit (16 checks)

- `:LugideConfigInit`, `:LugideRebuild`, statusline customization, mapping
  hint/dispatch, UI overrides (single-border keyhints, double-border top
  command without completion, search without count, top-left fading
  notifications, 50% terminal), Insert `jk` mapping hint/dispatch all pass.
- Options defaults/runtime set (notifications verified), Rust syntax
  highlighting on/off, 10 language detections, folds 2 checks, macros 1,
  multicursor 1, clipboard headless 1, messages 1, wrapping 2, Unicode/space
  names 1, save 1, substitute/undo 1, splits/native `Ctrl-W q`/single statusline
  1, buffers 1, clean exit 1 all pass.

## Honest limits / untested platforms

- Investigation used three parallel read-only subagents (mapping registration
  API audit, Which-Key navigation audit, border/focus audit). Subagents run in
  read-only PLAN mode in this harness, so all code implementation and
  integration was materialized by the lead; no subagent-written code was claimed.
- Native editor bindings are still dispatched by the core key handlers, and
  Which-Key consumes them through one shared native binding catalogue in
  `lugide_core::keyhints` merged with the effective `MappingEngine` registry
  through `discover_key_hints`. This is a unified discovery interface, not a
  complete dispatch-table refactor; arbitrary custom grouping trees and `<expr>`
  mapping conditions remain unsupported.
- Extension mappings may not overwrite built-in/config/runtime mappings; those
  explicit layers take precedence, and extension reload removes only
  extension-owned mappings. Runtime `:map` entries preserved across a config
  rebuild keep their parsed key events (a leader change while preserving an old
  runtime mapping does not rewrite that runtime mapping's already-parsed LHS;
  built-in/config mappings are reparsed under the new leader).
- Some native root standalone/motion entries are a curated catalogue of actual
  editor-handled bindings rather than every possible Normal-mode leaf command;
  parameter prompts (`f`, `r`, registers, macros) show compact continuation hints.
- Editor splits use one-cell separator walls between adjacent windows (with tee/
  cross junctions), not full frames around every pane or around a single editor
  window; the global statusline remains the only bottom status element.
- Default border color is bright `lightcyan`; unfocused borders use visible ANSI
  gray. Users preferring other palette colors can override each panel's
  `border_color` through the existing Rust UI builders.
- Unfocused border color is a shared visible gray default; users can customize
  each panel's focused `border_color` and `inactive_colors` through the shared
  Card API, but there is no new per-panel `inactive_border_color` Rust config
  field. Explicit `border("none")` still intentionally disables a chosen panel's
  border; defaults are all `rounded`.
- Native UI is not a Lua-driven Noice/Nui clone: no Lua/Vimscript expressions,
  arbitrary routes/filters/component trees, animation framework, or mouse
  dismissal.
- Finder sources: symbols and diagnostics are not provided because there is no
  LSP/diagnostic store (no fabricated data). Preview is bounded (128 KiB/400
  lines default, 512 KiB syntax cap), vertically scrollable only; hidden-file
  toggle and frecency are not implemented. Live grep emits one result per
  matching line with selected occurrence column; all matches are highlighted in
  preview.
- Notification visual truncation only occurs when content physically exceeds
  viewport height (explicit `+N more lines (see :messages)` pointer; full text
  remains in history).
- Command completion covers the first Ex token; preview/incremental search
  highlighting uses the bundled syntax set.
- Built-in floating terminal remains one layout/instance (manager supports
  future numbered instances); no terminal splits. Very small terminals that
  cannot fit a panel hide that panel safely.
- Windows/macOS native clipboard and iTerm2 live graphics were not re-tested on
  this Linux host; native `arboard` live clipboard was not exercised to avoid
  modifying the user clipboard. Kitty/tmux graphics behavior is unchanged from
  the prior validated milestone.
- `#rrggbb` colors require true-color host support; visual color rendering
  depends on the host terminal palette (tmux capture verifies SGR presence/absence
  and text geometry, not subjective color appearance).
