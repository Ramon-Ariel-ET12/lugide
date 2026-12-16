# Configuration

Lugide's persistent configuration is a small Rust project compiled with Cargo.
No TOML, YAML, JSON, Lua, or Vimscript file is read as configuration. Runtime
`:` commands such as `:set number` or `:set tabstop=4` change the active editor
session for that run; they do not replace the persistent Rust project described
here.

## Project layout

```text
$XDG_CONFIG_HOME/lugide/            # fallback: ~/.config/lugide/
├── config/
│   ├── Cargo.toml
│   └── src/main.rs
├── sdk/lugide-config-sdk/          # managed by Lugide; do not edit
└── extensions/                     # optional Rust extension workspace
```

Lugide materializes the std-only `lugide-config-sdk` crate into the managed
`sdk/` directory so the configuration project compiles offline with Cargo. The
project's `Cargo.toml` references it by relative path:

```toml
[package]
name = "lugide-config"
version = "0.1.0"
edition = "2021"
publish = false

[[bin]]
name = "lugide-config"
path = "src/main.rs"

[dependencies]
lugide-config-sdk = { path = "../sdk/lugide-config-sdk" }

[workspace]
```

Create a starter project from inside Lugide with `:LugideConfigInit`, or edit
the files yourself. Existing files are never overwritten by that command.

## Example configuration

```rust
use lugide_config_sdk::prelude::*;

fn main() {
    if let Err(err) = run(configure) {
        eprintln!("lugide config: {err}");
        std::process::exit(1);
    }
}

fn configure(config: &mut ConfigBuilder) -> Result<(), ConfigError> {
    config.leader(Key::Space);
    config.timeoutlen(1000);
    config.extensions_dir("~/src/lugide-extensions");

    config
        .options()
        .number(true)
        .relativenumber(true)
        .ignorecase(true)
        .smartcase(true)
        .hlsearch(true)
        .wrapscan(true)
        .wrap(true)
        .tabstop(4)
        .shiftwidth(4)
        .expandtab(true)
        .autoindent(true)
        .scrolloff(3)
        .showmode(true)
        .ruler(true);

    // Optional persistent buffer/window-local defaults.
    config.buffer_options().expandtab(true);
    config.window_options().number(true);

    config.map(Mode::Normal, "<Leader>w", Action::Write);
    config.noremap(Mode::Normal, "<Leader>q", Action::Quit);
    config.map(Mode::Normal, "<Leader>x", Action::command("set tabstop=5"));
    config.map(Mode::Insert, "jk", Action::keys("<Esc>"));

    // Arbitrary key-sequence mappings.
    config.map_keys(Mode::Normal, "<Leader>p", ":put<CR>", false);
    Ok(())
}
```

The `run` helper validates the configuration, prints one internal versioned
snapshot to stdout, and exits non-zero with a clear message on invalid values or
mappings. Stdout is reserved for that snapshot; diagnostics go to stderr.

### SDK API overview

- `ConfigBuilder` — `leader(Key)`, `timeoutlen(ms)`, `extensions_dir(path)`,
  `options()`, `buffer_options()`, `window_options()`, `map(mode, lhs, action)`,
  `noremap(mode, lhs, action)`, and `map_keys(mode, lhs, rhs, recursive)`.
- `Key` — typed keys such as `Key::Space`, `Key::Char('x')`, `Key::Enter`,
  `Key::Esc`, `Key::F(1)`, or modifier helpers such as `Key::ctrl(...)`.
  Mappings can also use Lugide key notation in strings (`<Leader>w`, `<CR>`,
  `<C-u>`, ...).
- `Mode` — `Normal`, `Insert`, `Visual`, `Cmdline`, `Terminal`.
- `Action` — `Write`, `Quit`, `ForceQuit`, `WriteQuit`, `ForceWriteQuit`,
  `OpenTerminal`, `Rebuild`, `Help`, `Command(String)`, `Keys(KeySequence)`.
- `OptionsBuilder` / `LocalOptionsBuilder` — typed setters for the 14 options
  listed below. Local builders store only the values you explicitly set.
- `CONFIG_API_VERSION` / `api_version()` — configuration snapshot API version.

## Options

| Option | Alias | Type | Default | Scope |
|---|---|---|---|---|
| `number` | `nu` | bool | `false` | window |
| `relativenumber` | `rnu` | bool | `false` | window |
| `ignorecase` | `ic` | bool | `false` | global |
| `smartcase` | `scs` | bool | `false` | global |
| `hlsearch` | `hls` | bool | `false` | global |
| `wrapscan` | `ws` | bool | `true` | global |
| `wrap` | | bool | `true` | window |
| `tabstop` | `ts` | integer >= 1 | `8` | buffer |
| `shiftwidth` | `sw` | integer | `8` | buffer |
| `expandtab` | `et` | bool | `false` | buffer |
| `autoindent` | `ai` | bool | `false` | buffer |
| `scrolloff` | `so` | integer | `0` | window |
| `showmode` | `smd` | bool | `true` | global |
| `ruler` | `ru` | bool | `true` | global |

`config.options()` sets global defaults. `config.buffer_options()` and
`config.window_options()` add persistent local defaults; runtime `:setlocal`
overrides them until the configuration is rebuilt or Lugide restarts. `:set`
with no arguments shows options differing from defaults, `:set all` shows all
values, and `:set name?` queries a value. Terminal buffers force `wrap`,
`number`, `relativenumber`, and `scrolloff` off.

## Mappings

Modes: `Mode::Normal`, `Mode::Insert`, `Mode::Visual`, `Mode::Cmdline`,
`Mode::Terminal`. `map` marks the mapping recursive; `noremap` does not.
Recursive mappings whose right-hand side enters an Ex command (`:...`) keep
the command text literal so Normal-mode mappings cannot corrupt it.

Key notation supports literal characters and `<Esc>`, `<CR>`/`<Enter>`,
`<Space>`, `<Tab>`, `<BS>`, `<Del>`, arrows, `<Home>`, `<End>`, `<PageUp>`,
`<PageDown>`, `<F1>`..`<F12>`, `<C-x>`, `<S-x>`, `<A-x>`/`<M-x>`, `<Leader>`,
`<lt>`, and `<Bar>`. Leader defaults to `\` and is changed with
`config.leader(Key::Space)` or another `Key`.

`:map` with no arguments lists active mappings; runtime mappings can also be
added with `:map` variants and removed with `:unmap`/`:mapclear` (see
[Commands](COMMANDS.md)).

## Building, startup, and rollback

`:LugideRebuild` performs a unified asynchronous rebuild:

1. Compiles the Rust configuration project with Cargo in a background thread.
2. Runs the candidate executable to obtain and validate the configuration
   snapshot (API version, option bounds, mapping syntax, JSON schema).
3. Compiles the extension workspace if present and initializes candidate
   extension workers.
4. Applies the new configuration and extension generation only after both
   succeed. The previous configuration, extension workspace, and workers remain
   active if any step fails.

Compilation errors and worker failures are shown in the message row and a
dismissible build-output overlay. Successful builds atomically store the last
valid snapshot in `$XDG_CACHE_HOME/lugide/config-build/config-snapshot.json`.
On startup Lugide loads that snapshot immediately, then refreshes it in the
background if the configuration project exists; a failed refresh or invalid
snapshot never partially applies configuration and never prevents startup.
Built-in defaults are used when no configuration has been built yet.

The configuration build output is bounded (64 KiB diagnostics, 120 s compile
timeout, 10 s run timeout, 2 MiB snapshot output cap).

## Migrating from legacy TOML

Older Lugide versions read `$XDG_CONFIG_HOME/lugide/config.toml`. TOML is no
longer read. If a legacy `config.toml` exists, Lugide reports a startup warning,
and you can convert it once:

```text
:LugideMigrateConfig
```

The command converts all previously supported fields (`leader`, `timeoutlen`,
`extensions_dir`, the 14 options, and mappings including `recursive`/`noremap`)
into `config/Cargo.toml` and `config/src/main.rs`, validates the converted
mapping notation, and materializes the SDK. It never deletes or modifies
`config.toml` and refuses to overwrite an existing configuration project. Run
`:LugideRebuild` afterwards to compile and apply it. If no `config.toml` exists,
use `:LugideConfigInit` for a starter project instead.

## Extension workspace

The default extension workspace is
`$XDG_CONFIG_HOME/lugide/extensions/Cargo.toml`; override it with
`config.extensions_dir("...")`. Extension build artifacts are staged in
`$XDG_CACHE_HOME/lugide/extensions-build`. See [Extensions](EXTENSIONS.md).
