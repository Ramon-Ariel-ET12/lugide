# Lugide

Lugide is a personal, Rust-native modal text editor inspired by the documented
user-facing behavior of Neovim. It provides a familiar keyboard-driven editing
experience without embedding Lua, Vimscript, TOML, or any other user-facing
scripting/configuration language. Configuration and extensions are both written
in Rust.

Lugide works out of the box: no configuration project or extension is required.
When you launch Lugide inside a terminal, that terminal is the host terminal;
Lugide forwards supported graphics protocols to it and never selects or launches
a terminal emulator itself.

## Features

- Modal editing: Normal, Insert, Replace, Visual (character, line, block),
  Command-line, and Terminal modes.
- Motions, operators, text objects, counts, registers, undo/redo, and repeat.
- Search and substitution with configurable case/wrap/highlight behavior.
- Multiple buffers and split windows (horizontal and vertical).
- Ex-inspired command line with file, buffer, window, option, mapping, config,
  and shell commands.
- Atomic per-file saving with metadata and symlink handling.
- Integrated PTY terminal with scrollback, ANSI/256/truecolor rendering,
  bounded input/output queues, pixel geometry propagation, and host-terminal
  graphics forwarding (Kitty Graphics Protocol / iTerm2 inline images).
- Persistent configuration as a small Rust project compiled with Cargo through
  the `lugide-config-sdk` crate; `:LugideRebuild` rebuilds configuration and
  extensions transactionally in the background.
- Rust-only extension SDK and supervised worker-process IPC with bounded
  framing, queues, and resource limits.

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
:w            save atomically
:q            quit (refuses if there are unsaved changes)
:q!           quit without saving
:terminal     open an interactive shell in a split
Ctrl-\ Ctrl-N return from Terminal mode to Normal mode
:LugideConfigInit      create a starter Rust configuration project
:LugideRebuild         rebuild and apply configuration and extensions
```

## Configuration

Lugide reads a native Rust configuration project at
`$XDG_CONFIG_HOME/lugide/config/` (fallback `~/.config/lugide/config/`). Create
one with `:LugideConfigInit` (or convert an old `config.toml` with
`:LugideMigrateConfig`), edit `src/main.rs`, then run `:LugideRebuild` or restart
Lugide. See [Configuration](docs/CONFIGURATION.md).

TOML is no longer read as active configuration. Existing `config.toml` files
are left untouched and can be converted once with `:LugideMigrateConfig`.

## Extensions

Extensions are Rust crates compiled into standalone executables in a Cargo
workspace at `$XDG_CONFIG_HOME/lugide/extensions`. A minimal example lives in
[`examples/extensions/lugide-example`](examples/extensions/lugide-example).
See [Rust extensions](docs/EXTENSIONS.md) for the SDK API and rebuild behavior.

## Status

Lugide aims to reproduce a practical vanilla editing experience, not complete
Neovim compatibility. See [Known limitations](docs/LIMITATIONS.md) for the
implemented scope and intentional differences.
