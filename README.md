# Lugide

Lugide is a Rust-native modal text editor that is productive immediately after
installation. It combines familiar Vim/Neovim editing with a complete built-in
experience: syntax highlighting and folding, editable directory buffers, a
native fuzzy finder, macros, system clipboard integration, a unified native UI
(popup command-line/search, stacked notifications, message history, key hints,
dialogs, and lists), a floating terminal, wrapping-aware navigation, and
multicursor editing. No configuration file or extension is required.

Lugide is a text editor first. Development features belong in optional Rust
extensions. Configuration and extensions are written in Rust; no Lua,
Vimscript, TOML, YAML, or JSON is used as user-facing configuration.

Lugide uses the terminal it is launched in. It never selects, launches, or
configures a terminal emulator; integrated terminal graphics are forwarded only
to a verified host terminal.

## Features

- **Editing**: Normal, Insert, Replace, Visual (character/line/block),
  Command-line, and Terminal modes; motions, operators, text objects, counts,
  registers, undo/redo, repeat, search, and substitution.
- **Syntax and folding**: bundled Tree-sitter grammars for Rust, JavaScript,
  TypeScript/TSX, Python, C, C++, Go, JSON, TOML, Markdown, Bash, HTML, CSS,
  and YAML, with automatic detection, incremental updates, highlighting, and
  syntax folds (`za`, `zo`, `zc`, `zR`, `zM`, `zj`, `zk`).
- **Editable directory buffers**: Oil.nvim-inspired buffers. Edit the listing
  like text and commit creates, renames, moves, copies, and confirmed
  transaction-safe deletes with `:w`.
- **Native fuzzy finder**: Telescope-style two-column floating finder (80–90%
  viewport) with live preview, syntax highlighting, match highlighting, and
  preview scrolling for files, open buffers, recent files, directories, live
  grep, git-repository files, and Ex commands, with ignore-file awareness,
  cancellation of obsolete searches, and open-at-match-location.
- **Macros**: `q{reg}` record, `q` stop, `@{reg}` replay, `N@{reg}` repeat,
  `@@` repeat last; recursive playback is rejected safely.
- **Clipboard**: `"+`/`"*` registers use native clipboard APIs when available
  and OSC 52 copy fallback for SSH/remote terminals, with explicit errors when
  paste is unavailable.
- **Discoverability**: native prefixes (`Ctrl-W`, `g`, `z`, operator-pending
  groups `d`/`c`/`y`, Visual, Insert `Ctrl-R`, parameter prompts) and registered
  mappings/prefixes (including the configured Leader, standalone native
  bindings such as `v`, and runtime, `.rs`, and extension mappings) open a
  persistent, full-width, transparent-background Which-Key panel above the
  global statusline. Backspace rewinds active prefixes down to a complete root
  mapping catalogue for the current mode; the catalogue is display-only, so
  the next key still dispatches normally (`Ctrl-W`, `g`, `v`, etc.). Hints stay
  synchronized with the effective registry, ownership layers, mode changes,
  and leader changes; Which-Key is the single discovery UI (the old
  `<Leader>?` / `:Keymaps` panel is removed). Redundant leader
  shortcuts were removed; native `Ctrl-W` remains the primary window-management
  interface and `:FindFiles`/`<Leader>ff` remains the single file fuzzy finder.
- **Native UI**: shared Card and layout-manager layer (header integrated in the
  border, body, separated footer, visible rounded borders by default, focused
  bold colored vs visible unfocused gray borders, collision-aware placement) for
  top command-line/search prompts, completion suggestions, compact
  info/success/warning/error notifications capped at 45% viewport width,
  `:messages` history, confirmation dialogs, popup lists, the two-column fuzzy
  finder with a separately bordered preview panel, and the floating terminal.
  Editor splits reserve visible box-drawing pane borders/separators with bright
  bold styling adjacent to the active window and visible gray elsewhere.
  Default focused border color is bright lightcyan, paired with visible plain
  gray unfocused borders (never faint DIM-only or dark-teal styling). All
  defaults work without configuration and can be tuned through `.rs` builders.
- **Wrapping-aware navigation**: Unicode- and tab-aware visual-line movement
  for `j`/`k`/`gj`/`gk`, half-page and page scrolling, insert-mode arrows, and
  terminal resize handling. Comfortable scrolloff (default 5 lines) and
  sidescrolloff (default 2 columns) keep context around the cursor; `H/J/K/L`
  and Shift+arrows perform configurable jump movement (`jumpstep`, default 5)
  in Normal/Visual while Insert typing stays literal.
- **Geometry-based window navigation**: `Ctrl-W h/j/k/l`/arrows use actual
  post-separator pane rectangles (directional only, overlap/distance scoring,
  boundary retention), and `Ctrl-W x` swaps layout slots.
- **Stable syntax folding**: closed folds stay folded across scrolling, resize,
  focus changes, edits, undo/redo; folded rows render `▸ [folded: N lines]`
  with a header summary.
- **Contextual registry-driven Which-Key**: native, builtin, config, runtime,
  and extension mappings carry typed context metadata (mode, buffer type,
  filetype, buffer id, focused surface) and prompt descriptors; hints filter by
  the live context. `Esc` is a universal clean cancellation key; Finder paths
  are formatted once (workspace-relative, `~/`, or absolute); live grep uses the
  native search pattern semantics with match-focused previews and open-at-match.
- **Multicursor**: `Ctrl-N` selects successive occurrences, `Ctrl-P` removes
  the last, and simultaneous Insert edits are transactional with one undo
  group.
- **Statusline**: one global lualine-style segmented statusline at the
  absolute bottom (never duplicated in splits or floating panels) with mode,
  filename/path, filetype, modified/read-only state, cursor position, progress,
  search/selection counts, encoding/line ending, and directory/terminal context;
  customizable through Rust configuration.
- **Buffers/windows/terminal**: splits, buffer management, atomic file saving,
  centered floating PTY Card (80% width/height of usable viewport by default, no
  internal statusline) toggled globally by `Ctrl-\` from Normal, Insert, Visual,
  operator-pending, Command-line, and Terminal modes (Terminal intercepts
  before forwarding; same process reopens on hide; exit code 0/nonzero closes
  and cleans up the panel and restores previous editor focus; close is separate
  from hide), scrollback, bounded queues, pixel geometry, and host-terminal
  graphics forwarding.
- **Rust configuration and extensions**: native Cargo configuration project,
  transactional `:LugideRebuild`, and supervised extension worker processes.

## Build and run

Requirements: Rust toolchain and Cargo.

```bash
cargo build --release
./target/release/lugide [FILE...]
# or install:
install -Dm755 target/release/lugide ~/.local/bin/lugide
```

Command-line options:

```text
lugide [OPTIONS] [FILE...]
  -h, --help       Show help
  -V, --version    Show version
```

Passing a directory opens an editable directory buffer.

## First launch

No setup is required. Lugide starts with:

- line numbers and relative line numbers,
- Tree-sitter highlighting and syntax folds,
- smart-case incremental-friendly search highlighting,
- 4-space smart indentation with autoindent,
- a lualine-style segmented statusline with mode, filename/path, filetype,
  cursor position, progress, modified/read-only state, search count, encoding
  and line ending,
- Space leader mappings for the fuzzy finder, directory buffers, keymaps,
  saving, and messages,
- `Ctrl-\` toggling a centered 80% floating terminal from every editor mode
  while preserving its shell process when hidden and cleaning up on exit,
- a persistent, transparent full-width Which-Key panel for native and mapping
  prefixes with Backspace rewinding,
- top-anchored command/search Cards, compact 45%-capped stacked notifications,
  a two-column preview finder, and shared Card components.

To customize, create a minimal Rust configuration project from inside Lugide:

```text
:LugideConfigInit
```

Edit `$XDG_CONFIG_HOME/lugide/config/src/main.rs`, then run `:LugideRebuild` or
restart. Users only override what they want; the complete baseline remains
built into the application. See [Configuration](docs/CONFIGURATION.md).

## Documentation

- [Keybindings](docs/KEYBINDINGS.md)
- [Commands](docs/COMMANDS.md)
- [Configuration](docs/CONFIGURATION.md)
- [Native UI system](docs/UI.md)
- [Tree-sitter languages and folding](docs/LANGUAGES.md)
- [Directory buffers](docs/DIRECTORY.md)
- [Fuzzy finder](docs/FINDER.md)
- [Macros](docs/MACROS.md)
- [Clipboard](docs/CLIPBOARD.md)
- [Statusline](docs/STATUSLINE.md)
- [Keymap hints and messages](docs/KEYMAP_HINTS.md)
- [Integrated terminal and graphics](docs/TERMINAL.md)
- [Rust extensions](docs/EXTENSIONS.md)
- [Known limitations](docs/LIMITATIONS.md)

Inside the editor, `:help` opens a concise built-in reference.
