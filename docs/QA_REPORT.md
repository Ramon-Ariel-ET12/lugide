# Lugide QA Report

## Scope

This validation covers the native UI system overhaul:

- one notification renderer (legacy bottom-row notification/status renderer
  removed), compact content-sized notification Cards capped at 45% of viewport
  width, natural wrapping, compact spacing, top-region placement, collision
  avoidance, resize recalculation, dismissal, persistence, and bounded history;
- top-anchored command-line, search, completion, and notification layout managed
  centrally with a reserved global statusline;
- reusable Card rendering (integrated title in top border, padded body,
  separated footer row, visible borders, focused/unfocused styling) and a
  per-frame collision/reservation layout manager;
- floating terminal default geometry 80% x 80% of usable viewport (Card chrome
  excluded from PTY content), global `Ctrl-\` toggle, exit code 0 and nonzero
  auto-close/cleanup/focus restoration, hide vs close lifecycle;
- Telescope-style two-column Fuzzy Finder: search input and results left,
  bounded syntax preview right, match/focus highlighting, live grep source with
  context preview and open-at-match-location, git-file and command sources,
  asynchronous latest-wins preview worker, query cancellation, and preview
  scrolling;
- Which-Key Backspace rewind (arbitrary depths and root mapping view), native
  prefix rewind, no accidental text/PTY edits, live synchronization with
  built-in/runtime/`.rs`/extension mappings and leader changes;
- exactly one global statusline at the absolute bottom (no per-window or
  per-panel duplicates);
- mapping audit preserving `:FindFiles` / `<Leader>ff` and removing redundant
  leader window mappings/`Find File`.

## Automated test results

Commands actually executed on Linux/Wayland with rustc/cargo 1.100.1, tmux 3.8a:

- `cargo fmt --all -- --check` — PASS
- `cargo test --workspace --no-fail-fast` — **144 passed, 0 failed**
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` — PASS
- `cargo check --workspace --all-features --locked` — PASS
- `cargo build --workspace --release --locked` — PASS
- `cargo check --manifest-path examples/extensions/Cargo.toml` — PASS
- `scripts/tmux_qa.sh` against fresh release binary — **88 passed, 0 failed,
  0 skipped**

### Test breakdown (144)

| Suite | Passed | Coverage highlights |
|---|---:|---|
| `lugide` app unit tests (incl. new UI/mapping tests) | 12 | Global terminal shortcut across modes/override; Finder/terminal dispatch; mapping audit; default leader hints; prefix persistence/Esc; exact vs prefix; native prefix discovery; **Backspace rewind Leader/f/root**; native prefix rewind; registry mutation + leader change live hints |
| `lugide-input` | 5 | Pending prefixes never expire; exact wins; Esc cancels; **Backspace rewinds arbitrary depth and preserves normal Backspace**; **Backspace rewind in Normal/Insert/Visual/Cmdline/Terminal mappings**; mutation invalidates stale pending prefixes |
| `lugide-core` unit | 11 | Notifications coalescing/expiry/persisted errors; keyhints; wrapping; statusline; messages; terminal lifecycle helpers |
| `lugide-core` feature tests | 17 | Native hints; global terminal modes; command completion/incremental search preview+cancel; notification history/expiry/disable; **open_path_at/focus_buffer_at cursor placement**; **terminal exit focus restoration + hidden exit cleanup**; macros/multicursor/directory/statusline/wrapping regressions |
| `lugide-ex` | 3 | `FindFiles` works, `FindFile` remains Unknown; completion commands; **new `:FindGrep`/`:FindGitFiles`/`:FindCommands` parsing + `command_names()`** |
| `lugide-finder` | 11 | Existing provider/session ranking/cancellation; **live grep smartcase/ignore/binary/limits/highlight indices**; **preview bounds/syntax/matches/focus/CRLF/binary/missing/empty/buffer snapshot**; **latest-wins async preview**; **query cancellation/stale-generation rejection** |
| `lugide-tui` | 14 | Transparent full-width keyhint panel above statusline; top command/search prompts/completion/feedback/disabled inline top fallback/custom border/background; **two-column finder preview/focus marker/selected-match highlight**; **notification 45% width cap/compact width/wrap/no overlap/top-left/custom/disabled**; overlay/confirm shared Card double border/wrap; **Card header/body/footer/focus style**; **LayoutManager statusline reservation/collision/release/resize**; **single global statusline + no legacy row + terminal without internal statusline**; floating 80% geometry/content sizes; statusline; directory metadata |
| `lugide-config` | 7 | New UI defaults (`top` cmdline/search, compact spacing, 45% notification cap, 80% terminal, finder defaults), validation rejection, snapshot compatibility/UI overrides |
| `lugide-config-sdk` | 5 | Complete default snapshot incl. 80% terminal/45% notifications/finder; typed builders for keyhints/cmdline/search/notifications max width/popup/terminal/finder; invalid builder rejection |
| `lugide-fs` | 9 | Directory model/plan/rollback/errors regressions |
| `lugide-syntax` | 43 | Detection/folding/highlights/incremental regressions |
| `lugide-clipboard` | 6 | OSC 52/provider/worker regressions |
| Doc test | 1 | SDK example compiles/runs |

## tmux end-to-end QA (`scripts/tmux_qa.sh`)

Isolated server `lugide-qa-e2e`, `-f /dev/null`, temp HOME/XDG/workspace/tmp,
`SHELL=/bin/sh`, headless clipboard/graphics, cleanup trap; refuses to reuse an
existing socket. Ran against fresh `target/release/lugide`: **88 passed, 0
failed, 0 skipped**.

### Key hints / Which-Key (15 checks)

- Leader panel full-width bottom-above-statusline, persistent through >1.1 s
  idle pauses, nested `<Space>f` group, continued `<Space>ff` opens finder, Esc
  cancels; resize 140→90→140 reflows panel to exact new width.
- Native `Ctrl-W`, `g`, `z`, operator-pending `d`, Visual `g`, standalone `h`
  hidden; transparent background verified with no background SGR inside panel
  rows (excluding global statusline).
- **Backspace rewind**: `<Space>f` → Backspace → `<Space>` → Backspace → root
  view; next Backspace normal without editing text.
- **Native rewind**: `di` → Backspace → `d` → Backspace → root; no text changes.
- **Insert mapping prefix Backspace**: `jq` prefix, Backspace consumed without
  inserting `j`; saved file unchanged.
- **Dynamic mapping sync**: runtime `nnoremap <Space>k :Messages<CR>` appears
  live; after `nunmap` disappears.
- Keymaps overlay and mapping conflict warning regressions pass.

### Directory buffers (15 checks)

Existing suite unchanged and passing: hidden default, metadata columns
(icon/name/size/perms/mtime), hidden toggle, `l`/`h`, Enter open file, create
file, create directory (`name/`), rename, cross-dir move, delete confirm n/y,
copy, refresh, unsaved guard E37 + `:e!` discard, Esc close, explicit
`:Directory nested` + `q` close.

### Fuzzy finder / grep / commands (7 checks)

- Existing sources files/buffers/recent/directories pass, including hidden
  exclusion and directory-buffer open.
- **Two-column Telescope UI**: finder rendered header/preview/footer and column
  divider; preview showed selected file contents, updated when moving selection
  (`scratch.txt` ↔ `scratch2.txt`), showed Rust syntax preview for `main.rs`,
  and `PageDown` scrolled a 80-line preview to later line numbers.
- **Live grep**: `:FindGrep`, query `beta` showed `scratch.txt` + `2:1` +
  `beta two` metadata; preview displayed surrounding context (`alpha one`,
  `beta two`); moving to second result moved focus marker to `▌3 beta three`;
  Enter opened at statusline `3:1` (matched line/column).
- **Commands source**: `:FindCommands` listed Ex commands, filtering
  `messages` and Enter pre-filled `:messages` in command line.

### Native UI, cards, statusline, and adjacent regressions (19 checks)

- Command popup at top with completion, Tab completion, reflow at 70x20.
- Search popup top with live count, cancellation restoring prior `/beta [2]`
  state.
- Error notification displayed; Esc dismissed; `:messages` retained full error.
- **45% max width + wrapping + compact stack + collision + resize**: long
  unknown command notification wrapped with full tail visible; card width ≤63
  at 140 cols (45%) and ≤36 at 80 cols (45%); no text on bottom statusline row;
  opening top command popup shifted notification below prompt footer without
  overlap; resizing restored correctly.
- **Single global statusline in splits**: vertical split showed two editor panes
  but exactly one `NORMAL` and one active filename in the bottom statusline row.
- **Card structure + statusline**: Messages overlay rendered integrated
  `╭─ Messages` title, divider `├`/`┤`, footer `j/k scroll`, with global
  statusline still at bottom.
- `:messages` history and clear regression passes; statusline updates/narrow
  resize pass.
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

- Several earlier source files were inspected by read-only subagent audits; the
  subagents ran in PLAN mode so all implementation was materialized by the lead
  (not delegated writes).
- Native UI is not a Lua-driven Noice/Nui clone: no Lua/Vimscript expressions,
  arbitrary routes/filters/component trees, animation framework, or mouse
  dismissal.
- Finder sources: symbols and diagnostics are not provided because there is no
  LSP/diagnostic store (no fabricated data). Preview is bounded (128 KiB/400
  lines default, 512 KiB syntax cap), vertical scrolling only; hidden-file
  toggle and frecency are not implemented. Live grep emits one result per
  matching line with selected occurrence column; all matches are highlighted in
  preview.
- Notification visual truncation only occurs when content physically exceeds
  viewport height (explicit `+N more lines (see :messages)` pointer; full text
  remains in history).
- Command completion covers the first Ex token; preview/incremental search
  highlighting uses the bundled syntax set.
- Built-in floating terminal remains one layout/instance (manager supports
  future numbered instances); no terminal splits. Very small terminals (<8x4
  usable) show no panel.
- Windows/macOS native clipboard and iTerm2 live graphics were not re-tested on
  this Linux host; native `arboard` live clipboard was not exercised to avoid
  modifying the user clipboard. Kitty/tmux graphics behavior is unchanged from
  the prior validated milestone.
- `#rrggbb` colors require true-color host support; visual color rendering
  depends on the host terminal palette (tmux capture verifies SGR presence/absence
  and text geometry, not subjective color appearance).
