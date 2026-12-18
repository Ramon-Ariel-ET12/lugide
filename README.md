# Lugide

Lugide is a Rust-native modal text editor that is productive immediately after
installation. It combines familiar Vim/Neovim editing with a complete built-in
experience: syntax highlighting and folding, editable directory buffers, a
native fuzzy finder, macros, system clipboard integration, which-key hints,
message history, wrapping-aware navigation, and multicursor editing. No
configuration file or extension is required.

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
- **Native fuzzy finder**: nucleo-based asynchronous finder for files, open
  buffers, recent files, and directories, with ignore-file awareness,
  cancellation, and match highlighting.
- **Macros**: `q{reg}` record, `q` stop, `@{reg}` replay, `N@{reg}` repeat,
  `@@` repeat last; recursive playback is rejected safely.
- **Clipboard**: `"+`/`"*` registers use native clipboard APIs when available
  and OSC 52 copy fallback for SSH/remote terminals, with explicit errors when
  paste is unavailable.
- **Discoverability**: Space is the default leader. Press it to open a
  persistent, full-width which-key keymap panel generated from the real mapping
  registry; `<Leader>?` lists all maps.
- **Notifications**: bounded in-memory history with coalesced duplicates and
  protected errors, viewable and clearable with `:messages`.
- **Wrapping-aware navigation**: Unicode- and tab-aware visual-line movement
  for `j`/`k`/`gj`/`gk`, half-page and page scrolling, insert-mode arrows, and
  terminal resize handling.
- **Multicursor**: `Ctrl-N` selects successive occurrences, `Ctrl-P` removes
  the last, and simultaneous Insert edits are transactional with one undo
  group.
- **Statusline**: default lualine-style segmented statusline with mode,
  filename/path, filetype, modified/read-only state, cursor position, progress,
  search/selection counts, encoding/line ending, and directory/terminal context;
  customizable through Rust configuration.
- **Buffers/windows/terminal**: splits, buffer management, atomic file saving,
  centered floating PTY terminal toggled by `Ctrl-\` in Normal and Terminal
  mode (same process reopens; hide is separate from close), scrollback, bounded
  queues, pixel geometry, and host-terminal graphics forwarding.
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
- Space leader mappings for files, buffers, recent files, directories,
  directory buffers, keymaps, saving, quitting, and messages,
- `Ctrl-\` toggling a centered floating terminal that preserves its shell
  process when hidden,
- a persistent full-width which-key panel after pressing a mapping prefix.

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
