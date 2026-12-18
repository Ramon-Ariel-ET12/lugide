# Known limitations and differences from Neovim

Lugide provides a practical, polished vanilla editing experience with a
built-in default setup. It is not a complete Neovim implementation and does not
use Neovim source code. The following are the intentional boundaries and known
limitations of the current milestone.

## Editing engine

- Marks (`'a`, `'<`, `'>` jumps), abbreviations, manual folds (`zf`), tab pages,
  `g`-prefixed variants beyond `gg`/`gj`/`gk`/`gJ`/`g<C-j>`/`gH`/`gM`/`gL`,
  sentence motions, `%`
  bracket jumping, and `>>`/`<<` indent operators are not implemented.
  Matching bracket highlighting is visual only (`showmatch`).
- Visual block `I`/`A` multi-line insert is not implemented. Visual block `c`
  replaces the deleted block with typed text per line; yanked block text is
  stored as characterwise lines joined by newlines, with no separate blockwise
  register type.
- `gv` reselection, `U` line undo, and numbered-register history shifting
  (`"1`..`"9`) are not implemented. Named registers `a`-`z`/`A`-`Z`, `"0`,
  unnamed, and `_` black hole work; `+`/`*` integrate with the system clipboard.
- Dot repeat replays the last Normal/Insert change key sequence (including
  operator+text, visual operators, paste, `r`, `R`, `J`). Ex `:s` commands,
  undo/redo, and macro playback (`@`) are not themselves recorded as dot
  changes.
- Undo is a linear group stack (not a tree), is not persisted, and uses
  per-change deltas. Saving during an open Insert group seals that group.
  Macro playback forms one undo transaction per buffer.
- Replace mode (`R`) tracks overwritten single-line characters for Backspace;
  cross-line replacement/backspace restoration is simplified.
- `:s` uses Rust `regex` syntax with the documented range/flag/replacement
  subset. Backreferences/look-around/Vim magic atoms/multiline `\n` matching
  are not supported; `:s` flags `n`/`e`/`p`, `:&`, and `g&` are absent.
- Smart indentation is line-oriented (copies leading whitespace, adds one level
  after `{`/`[`/`(`/`:`, dedents a closing bracket at line start); it is not a
  language-server or grammar-specific formatter.
- Only one tab page exists (splits/windows are fully supported).
- Recursive mappings whose RHS enters Ex (`:...`) keep command text literal.
  Other cross-mode recursive RHS expansions expand in the source mode.

## Syntax and folding (Tree-sitter)

- Bundled grammars cover Rust, JavaScript, TypeScript/TSX, Python, C, C++, Go,
  JSON, TOML, Markdown, Bash, HTML, CSS, and YAML. Unknown languages are Plain
  Text.
- Syntax parsing runs incrementally on the editing thread; there is no
  background parse worker. Files larger than 2 MiB skip syntax highlighting and
  folding to stay responsive.
- Nested grammars (embedded languages in Markdown/HTML/etc.) use the outer
  grammar only.
- Folds are syntax-node based; manual folds, fold-level options, and fold
  persistence across sessions are not implemented. Closed folds render a
  distinct row (`▸ [folded: N lines]` plus a concise header summary); hidden
  lines are skipped by vertical motion and never rendered when the viewport top
  lies inside a fold. Fold state is independent of viewport/scroll state and is
  preserved across scrolling, resizing, focus changes, edits, and undo/redo
  using line-shift remapping and syntax-fold validation; ranges whose syntax
  vanishes (for example deleting the folded header) are cleaned up safely.
- `H`/`J`/`K`/`L` and Shift+arrows are configurable jump movement
  (`jumpstep`, default 5); conventional screen-top/bottom motions remain on
  `gH`/`gL` (`M`/`gM` = screen middle) and joining remains on `gJ` (no space)
  and `g<C-j>` (with space). Neovim's default `J` join-with-space and `H`/`L`
  screen jumps therefore differ by default in Lugide.
- Highlight capture names map to a fixed set of terminal styles; there are no
  user-defined highlight groups/themes or 24-bit theme configuration yet.

## Directory buffers

- Directory text is one editable line per entry (name/path markers); icons,
  sizes, permissions, and modification times are rendered as read-only columns
  and are not editable inline. Sort order is fixed (directories, files,
  symlinks, case-insensitive name); there are no sort toggles or file previews.
- Only UTF-8 entry names are displayed; invalid-UTF-8 names are skipped.
- Symlink creation from the directory buffer is unsupported (symlinks can be
  listed, opened, renamed, copied as links, and safely deleted).
- Operations validate fully and roll back ordinary failures, but are not
  atomic against simultaneous external filesystem changes; external changes
  require `R` to refresh.
- Recursive directory deletion is allowed only through `:write` confirmation
  (or `:write!`) and never follows symlinks.
- Copying uses `:DirectoryCopy <destination>` rather than a line-duplication
  syntax.

## Fuzzy finder

- Built-in sources are files, directories, open buffers, recent files, live
  grep (regex with `\<`/`\>`/`\c`/`\C` and editor ignorecase/smartcase),
  git-repository files, and Ex commands. There are no
  symbols or diagnostics sources because Lugide has no LSP/diagnostic store to
  report honestly, and no hidden-file toggle or frecency scoring.
- Results are capped (top 200 fuzzy matches; traversal caps 50,000 files /
  20,000 directories; live grep caps 500 matching lines and 512 KiB per file).
  Live grep emits one result per matching line (not every occurrence in a
  line) with its selected occurrence column and a centered snippet preserving
  whitespace and mapping every visible occurrence to highlight indices; preview
  highlights all matches on the focused line with the selected occurrence most
  prominent. Live grep runs asynchronously and cancels obsolete generations, but
  results are published after the workspace walk completes rather than streamed
  in incremental batches; very large searches stay interruptible and never block
  editor input.
- Preview is bounded (128 KiB read and 400 lines by default; when a concrete
  grep line location is requested the loader may scan up to 2 MiB so the target
  line is focused; 512 KiB syntax cap). Long focused lines automatically scroll
  horizontally to keep the selected match visible; there is no free horizontal
  scroll or image preview. Preview loads run on a latest-wins worker; open
  buffers preview their in-memory text.
- Finder display paths use one lexical normalizer (workspace-relative, `~/`, or
  absolute); symlinks are not resolved/canonicalized, and non-UTF-8 path
  components are displayed lossily. There is no manual hidden-file toggle in the
  finder (providers follow the ignore/hidden configuration).
- Search providers are exposed through the public `lugide-finder` Rust API, but
  extension worker RPC does not yet allow extensions to register providers.
- Recent files are in-memory for the session (max 100) and not persisted.

## Macros

- Macro registers are in-memory for the session; lowercase `a`-`z` registers
  only; max 10,000 keys per macro; recursion depth capped at 32 and rejected
  with `E223`. `q` stops recording only in a clean Normal state.

## Clipboard

- Native clipboard uses `arboard` (Wayland/X11/macOS/Windows APIs) on a worker
  thread; headless/SSH sessions use OSC 52 copy fallback. OSC 52 paste is not
  supported and reports an explicit error.
- `+`/`*` work with Normal/Visual yank/delete/put. Insert-mode `Ctrl-R +` is not
  wired through the async system clipboard path.
- No automatic clipboard sync of unnamed yanks (Neovim `clipboard=unnamed` is
  not implemented); use `"+`/`"*` explicitly.
- Native clipboard was compile-verified and mock-tested on Linux; interactive
  native clipboard behavior on Windows/macOS was not tested in this
  environment. System clipboard text has no linewise metadata beyond trailing
  newline detection.

## Multicursor

- Multicursor is intentionally scoped and reliable: Normal `Ctrl-N` selects the
  next whole-word occurrence under the cursor, `Ctrl-P` removes the last, and
  Insert mode (text, Enter, Tab, Backspace, Delete) edits all cursors/selections
  transactionally in one undo group.
- Arbitrary per-cursor motions/selections, Visual-mode multicursor, regex or
  multi-line selection patterns, and simultaneous Replace-mode editing are not
  implemented. Unrelated Normal commands clear the multicursor session.

## UI, notifications, wrapping

- UI is terminal-only and uses a shared native Card/layout layer for top
  command/search popups, completion suggestions, compact notifications,
  messages/history, confirmation dialogs, finder preview, key hints, and the
  floating terminal (see [Native UI](UI.md)). Defaults are complete without
  configuration and can be customized through `config.ui()`. Every panel has a
  visible rounded border by default with bright lightcyan focused/default border
  color; focused panels use bold configured border/title colors while unfocused
  panels keep a visible plain gray border (never DIM-only/faded/dark teal).
  Editor split panes reserve one-cell separator gaps rendered as box-drawing
  borders (active-adjacent segments bold bright, inactive segments visible gray).
  The Finder preview is a separately bordered sub-panel. A centralized layout
  manager reserves the single global statusline and resolves docked surface
  collisions per frame; legacy bottom/center positions for command, search, and
  notifications map to top placement.
- The UI style is not a full Noice/Nui clone: there are no Lua/Vimscript
  expressions or arbitrary filter/route/component trees, no animation
  framework, no mouse dismissal for notifications/popups, and no external
  statusline/LSP/Git providers. Notifications use compact content-sized cards
  capped at 45% of the viewport width and wrap full text; only physical viewport
  limits truncate a card, with an explicit `+N more lines (see :messages)`
  pointer while full text remains in history. Transparent components rely on
  the host terminal background; `#rrggbb` colors require true-color host
  support.
- Wrapping-aware movement covers Normal/Visual `j`/`k`/arrows, `gj`/`gk`,
  `Ctrl-D`/`Ctrl-U`, PageUp/PageDown, and Insert arrow keys. `M`/`gH`/`gM`/`gL`
  screen motions and half-page scrolling use logical-line targets then clamp to
  visible fold headers; comfortable `scrolloff` (default 5 lines) and
  `sidescrolloff` (default 2 columns) are maintained per window with rendered
  rows accounting for wrapping and fold placeholder rows, clamped safely on
  short/narrow viewports. Smooth scrolling animations are not implemented.
- Which-key hints are a transparent full-width bottom panel with a visible
  border, showing next-key groups and descriptions exclusively from the
  effective registry: native behaviour descriptors and prompt hints registered
  through the mapping API (`set_native_mapping`/`set_native_prompt`), builtin,
  config, runtime, and extension mappings, all carrying typed context metadata
  (mode, buffer type, filetype, buffer id, focused surface, fold availability).
  No renderer or keyhints-side mapping list remains. Rewinding to empty shows
  the complete contextual root catalogue deduplicated; the root view is
  display-only, the next key dispatches normally, and `Esc` dismisses it
  cleanly. Hints never hide on an inactivity timer; exact mappings dispatch
  immediately (deterministic over longer prefixes), non-exact prefixes wait
  indefinitely until completion or `Esc`. `Esc` cancels pending mappings/native
  prefixes/operators/counts/prompts/finder/overlay/confirm without mapping
  errors; Backspace rewinds active mapping/native prefixes (including counts)
  without forwarding keys; normal Backspace resumes once no prefix is active,
  and stale cross-mode prefixes/context changes clear pending state. Custom
  arbitrary grouping trees and `<expr>` conditions are not supported;
  parameter-taking prompts (`f`, `r`, registers, macros) show a compact
  `<char>`/register-group hint rather than every possible character. The legacy
  `timeoutlen` field is accepted for snapshot compatibility but does not flush
  pending prefixes. The former `<Leader>?` / `:Keymaps` overlay was removed
  completely (mapping, command, action, and rendering); Which-Key is the single
  mapping discovery UI.
- Message history is in-memory (500 entries), coalesces consecutive identical
  messages, preserves multiline text, and is not persisted. Stacked
  notifications default to 4 s for non-errors; errors persist until dismissed
  with `Esc` or history is cleared. Only the native notification renderer is
  used; the legacy bottom-row notification/status area was removed. The single
  global statusline shows editor/terminal context and macro recording.
- Search preview while typing is incremental by default; disabling
  `config.ui().search().incremental(false)` waits until `Enter`. Command
  completion covers the first command token, not path/argument completion.
- Word wrapping uses grapheme/Unicode width; combining-mark cursor placement is
  approximate because the buffer model indexes Unicode scalar values.

## Mapping design

- The standalone `Find File` command/mapping is not present; the requested
  native file fuzzy finder is `:FindFiles` / `<Leader>ff` only. Leader `<Leader>q`
  was removed because native `Ctrl-W c`/`q` already manage windows; no leader
  mappings duplicate native window commands.
- Native mappings remain primary; leader mappings only cover useful workflows
  (fuzzy finders, directory buffer, save, messages). Native behaviour is
  registered as descriptors in the mapping registry for contextual discovery,
  while native key handlers dispatch the behaviour; explicit user/config/
  runtime/extension mappings for the same keys are resolved first by the
  mapping engine.

## Configuration

- Persistent configuration is a native Rust Cargo project; TOML/YAML/JSON/Lua/
  Vimscript are inactive configuration formats. Legacy `config.toml` is never
  read or deleted; `:LugideMigrateConfig` converts it once.
- The SDK is std-only and materialized under `$XDG_CONFIG_HOME/lugide/sdk/`;
  Cargo and a Rust toolchain are required to build configuration. Compilation is
  bounded (120 s build, 10 s run, process-group termination, bounded output) and
  failed builds preserve the previous snapshot/active config. The app's build
  thread itself cannot be cancelled mid-compile on quit and may outlive exit
  until timeout.
- Options are limited to the 20 documented options plus leader, timeout,
  extensions_dir, mappings, statusline customization, UI/notification/popup/
  finder/terminal configuration via `config.ui()`, and buffer/window local
  defaults. Runtime `:setlocal` overrides clear when a new configuration is
  applied. Rebuilding preserves session `:map` entries unless the new config
  defines the same left-hand side, then reapplies active extension mappings
  without letting extensions overwrite explicit user/config mappings.
- Configuration errors are reported as notifications and in the build overlay
  with the previous config preserved.

## Terminal and graphics

- The built-in terminal layout is a centered floating Card toggled globally by
  `Ctrl-\`; horizontal/vertical terminal splits and numbered terminal mappings
  are not built in (the instance manager is designed for future Rust config).
  Only one default instance is created by default; multiple sessions up to 16
  remain supported by the lower-level terminal manager. The panel defaults to
  80% x 80% of the available viewport (excluding the global statusline and
  bottom reservations), with configurable percentages/minimums, card chrome
  excluded from PTY content size, and safe degradation on very small terminals
  (no panel below 8x4 available). Process exit (status 0 or nonzero) closes and
  cleans up the panel and restores previous editor focus; hiding preserves a
  running process. Opening, hiding, reopening, closing, normal exit status 0,
  and terminal title changes are classified UI/diagnostic events with no toast
  noise; nonzero exit status and real spawn/write/resize failures remain
  user-visible warnings/errors.
- Terminal emulation uses `vt100` (VT/xterm core, scrollback, alternate screen,
  colors, cursor state), not a full libghostty frontend. Advanced sequences,
  mouse reporting, and OSC requests beyond title/graphics/query responses are
  ignored. Terminal sessions are capped at 16 with 1 MiB output/256 KiB input
  bounded queues, fair polling budgets, 10,000-line scrollback, process-tree
  shutdown, and bounded query responses.
- Host-terminal graphics forwarding supports Kitty (PNG/raw, chunks, source
  rects, placements, deletions, quiet/ACK rules) and basic iTerm2 PNG inline
  images; tmux passthrough is used only when a wrapped capability probe
  succeeds. Lugide never selects/launches/configures a terminal emulator and
  never spoofs identity variables.
- Kitty `U=1` Unicode placeholders, animation frames, shared-memory transfer,
  compressed PNG forwarding (`f=100,o=z`), and trymux/file-medium symlinks are
  unsupported. Placements do not re-scroll with content and pane clipping can
  fall back to natural image size when cell pixel geometry is unknown. Replies
  arriving after the bounded detection + 750 ms drain window are outside reply
  filtering.

## Extensions

- Extensions are trusted local Rust binaries with full user permissions; there
  is no sandbox. Protocol is bounded/version-negotiated JSON-RPC over
  stdin/stdout with transactional candidate generation rollback.
- Extensions can register commands/mappings and subscribe to editor/buffer
  events, read/apply buffer edits, notify, and request a small action set.
  `setup` is registration-only. Extension search-provider registration and
  richer editor-context actions are future public-API work.
- `:!command` output is shown in a dismissible overlay; `:read !cmd` /
  `:write !cmd` piping is not implemented.

## Validation scope

Validation uses `cargo test --workspace` (unit/integration tests in syntax,
fs, finder, clipboard, core, config, SDK, app mapping registry), `cargo fmt
--check`, `cargo clippy --workspace --all-targets --all-features -- -D
warnings`, `cargo build --release`, and tmux-driven end-to-end checks. Native
graphics forwarding was verified interactively in Kitty and tmux; text capture
alone cannot prove graphical rendering.
