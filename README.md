# Lugide

Lugide is a personal, Rust-native modal text editor inspired by the documented
user-facing behavior of Neovim. It provides a familiar keyboard-driven editing
experience without embedding Lua, Vimscript, or any other scripting runtime.
Extensions are written in Rust and run as supervised worker processes.

Lugide works out of the box: no configuration file or extension is required.

## Features

- Modal editing: Normal, Insert, Replace, Visual (character, line, block),
  Command-line, and Terminal modes.
- Motions, operators, text objects, counts, registers, undo/redo, and repeat.
- Search and substitution with configurable case/wrap/highlight behavior.
- Multiple buffers and split windows (horizontal and vertical).
- Ex-inspired command line with file, buffer, window, option, mapping, and
  shell commands.
- Integrated PTY terminal with scrollback, ANSI/256/truecolor rendering, and
  Kitty Graphics Protocol / iTerm2 inline-image forwarding when the outer
  terminal supports it.
- TOML configuration for options, mappings, leader, timeout, and extension
  location.
- Rust-only extension SDK and async rebuild/reload workflow (`:LugideRebuild`).

## Build and install

Requirements: Rust toolchain (stable, 1.85+) and Cargo.

```bash
# debug build
cargo build

# release build
cargo build --release

# optional: install the binary on your PATH
install -Dm755 target/release/lugide ~/.local/bin/lugide
```

Run:

```bash
cargo run --release -- [FILE...]
# or
target/release/lugide [FILE...]
```

Command-line options:

```text
lugide [OPTIONS] [FILE...]

-h, --help       Show help
-V, --version    Show version
```

## Documentation

- [Keybindings](docs/KEYBINDINGS.md)
- [Commands](docs/COMMANDS.md)
- [Configuration](docs/CONFIGURATION.md)
- [Integrated terminal and graphics](docs/TERMINAL.md)
- [Rust extensions](docs/EXTENSIONS.md)
- [Known limitations and differences from Neovim](docs/LIMITATIONS.md)

Inside the editor, `:help` opens a concise built-in reference.

## Quick start

```text
i             enter Insert mode
Esc           return to Normal mode
:w            save
:q            quit (refuses if there are unsaved changes)
:q!           quit without saving
:terminal     open an interactive shell in a split
Ctrl-\ Ctrl-N return from Terminal mode to Normal mode
:LugideRebuild  rebuild and reload extensions
```

## Configuration

Lugide reads `$XDG_CONFIG_HOME/lugide/config.toml` (or
`~/.config/lugide/config.toml`). All settings are optional; defaults are used
when no file exists. See [Configuration](docs/CONFIGURATION.md).

## Extensions

Extensions are Rust crates compiled into standalone executables in a Cargo
workspace at `$XDG_CONFIG_HOME/lugide/extensions`. A minimal example lives in
[`examples/extensions/lugide-example`](examples/extensions/lugide-example).
See [Rust extensions](docs/EXTENSIONS.md) for the SDK API, protocol, and
rebuild behavior.

## Status

Lugide aims to reproduce a practical vanilla editing experience, not complete
Neovim compatibility. See [Known limitations](docs/LIMITATIONS.md) for the
implemented scope and intentional differences.
