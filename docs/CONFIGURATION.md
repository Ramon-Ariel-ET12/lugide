# Configuration

Lugide ships with a complete default experience. You do **not** need a
configuration file to use syntax highlighting, folding, the finder, directory
buffers, macros, clipboard, native UI popups/notifications, hints, messages,
wrapping navigation, or multicursor. Create a configuration only when you want
to change defaults.

Persistent configuration is a small Rust project compiled with Cargo through the
`lugide-config-sdk` crate. No TOML, YAML, JSON, Lua, or Vimscript file is read
as configuration. Runtime `:` commands such as `:set number` or `:set tabstop=2`
change the current session only.

## Project layout

```text
$XDG_CONFIG_HOME/lugide/            # fallback: ~/.config/lugide/
├── config/
│   ├── Cargo.toml
│   └── src/main.rs
├── sdk/lugide-config-sdk/          # managed by Lugide; do not edit
└── extensions/                     # optional Rust extension workspace
```

Create a starter project from inside Lugide with `:LugideConfigInit`. Existing
files are never overwritten. Lugide materializes the std-only SDK so the
project builds offline with Cargo.

## Minimal configuration example

```rust
use lugide_config_sdk::prelude::*;

fn main() {
    if let Err(err) = run(configure) {
        eprintln!("lugide config: {err}");
        std::process::exit(1);
    }
}

fn configure(config: &mut ConfigBuilder) -> Result<(), ConfigError> {
    // Leader is Space by default; override only what you want to change.
    config.leader(Key::Space);

    // Override individual options; everything else keeps built-in defaults.
    config.options().tabstop(2).shiftwidth(2).scrolloff(5).sidescrolloff(2).jumpstep(5);

    // Change or add mappings.
    config.map(Mode::Normal, "<Leader>w", Action::Write);
    config.noremap(Mode::Normal, "<Leader>ff", Action::FindFiles);
    config.map(Mode::Insert, "jk", Action::keys("<Esc>"));

    // Customize the built-in statusline without replacing its defaults.
    config
        .statusline()
        .separator(" | ")
        .accent("magenta")
        .disable("path")
        .add_custom("work", "WORK", StatuslineSection::Right);

    // Customize the native UI without replacing built-in defaults.
    config.ui().keyhints().border("rounded").transparent(true);
    config.ui()
        .notifications()
        .position("top_right")
        .max_width_percent(45)
        .duration_ms(3000);
    config.ui()
        .finder()
        .preview(true)
        .preview_width_percent(60);
    config.ui().terminal().width_percent(80).height_percent(80);
    Ok(())
}
```

The `run` helper validates the configuration, writes one internal versioned
JSON snapshot to stdout, and exits non-zero with a clear message on invalid
values/mappings. Stdout is reserved for the snapshot; diagnostics go to stderr.

## Built-in defaults

Without any configuration file (or when the snapshot is absent), Lugide uses:

### Options

| Option | Alias | Type | Default | Scope |
|---|---|---|---|---|
| `number` | `nu` | bool | `true` | window |
| `relativenumber` | `rnu` | bool | `true` | window |
| `ignorecase` | `ic` | bool | `true` | global |
| `smartcase` | `scs` | bool | `true` | global |
| `hlsearch` | `hls` | bool | `true` | global |
| `wrapscan` | `ws` | bool | `true` | global |
| `wrap` | | bool | `true` | window |
| `tabstop` | `ts` | integer >= 1 | `4` | buffer |
| `shiftwidth` | `sw` | integer | `4` | buffer |
| `expandtab` | `et` | bool | `true` | buffer |
| `autoindent` | `ai` | bool | `true` | buffer |
| `scrolloff` | `so` | integer | `5` | window |
| `sidescrolloff` | `sso` | integer | `2` | window |
| `jumpstep` | | integer >= 1 | `5` | global |
| `showmode` | `smd` | bool | `true` | global |
| `ruler` | `ru` | bool | `true` | global |
| `syntax` | `syn` | bool | `true` | global |
| `foldenable` | `fen` | bool | `true` | global |
| `showmatch` | `sm` | bool | `true` | global |
| `keyhint` | | bool | `true` | global |

`config.options()` adjusts global values; `config.buffer_options()` and
`config.window_options()` add persistent local defaults. Runtime `:setlocal`
overrides last until the next configuration rebuild/restart. Terminal buffers
force `wrap`, `number`, `relativenumber`, and `scrolloff` off, and do not use
syntax highlighting.

### Default mappings

The application installs these real mappings into the registry before applying
your configuration; user config can override any of them.

| Mode | Keys | Action |
|---|---|---|
| Normal | `<Leader>ff` | File fuzzy finder (`:FindFiles`) |
| Normal | `<Leader>fb` | Buffer fuzzy finder (`:FindBuffers`) |
| Normal | `<Leader>fr` | Recent-files fuzzy finder (`:FindRecent`) |
| Normal | `<Leader>fd` | Directory fuzzy finder (`:FindDirectories`) |
| Normal | `<Leader>e` | Directory buffer (`:Directory`) |
| Normal | `<Leader>w` | Write |
| Normal | `<Leader>m` | Messages (`:Messages`) |
| Normal, Insert, Visual, Cmdline, Terminal | `<C-\>` | Toggle floating terminal (`:TerminalToggle`) |

The default leader is `Space`. There is no standalone `Find File` alias, no
redundant leader window-close shortcut (`<Leader>q` was removed in favor of
native `Ctrl-W c`/`q`), and the old `<Leader>?` / `:Keymaps` panel was removed;
Which-Key is the single mapping discovery UI. Pressing any valid incomplete
prefix opens the full-width Which-Key panel above the global statusline: all
effective registry entries — native descriptors registered through the mapping
API, builtins, `.rs` configuration, runtime `:map`, and extension mappings —
filtered by the active typed context (mapping mode, text/directory/terminal
buffer type, filetype, buffer id, focused editor/explorer/finder/overlay/prompt/
floating-terminal surface, fold availability). Native bindings cover
`Ctrl-W`, `g`, `z`, operator-pending `d`/`c`/`y`, text objects, Visual `g`,
Insert `Ctrl-R`, parameter prompts, jumps, `v`, etc.; no parallel list lives in
the renderer. `Backspace` rewinds pending mappings/native prefixes without
editing text, down to the complete contextual root catalogue for the current
mode, deduplicated. The root view is display-only and the next key dispatches
normally; `Esc` dismisses the root view as the topmost cancelable interaction.
The panel is transparent by default with a visible border, stays visible through
idle pauses, and closes when the mapping completes, `Esc` cancels, or the
prefix is abandoned. Exact mappings dispatch immediately (also when they are
prefixes of longer mappings); non-exact prefixes wait indefinitely. `timeoutlen`
remains accepted for snapshot compatibility but no longer flushes or hides
pending mappings. Runtime `:map` changes, buffer/focus/mode/filetype switches,
extension reloads, and configuration rebuilds (including leader changes) update
hints live. Mapping provenance is tracked explicitly: session `:map` entries
are preserved across a rebuild unless the new config defines the same
left-hand side, and extension reloads only remove extension-owned mappings
without disrupting builtin/config/runtime/native layers.

## SDK API overview

- `ConfigBuilder` — `leader(Key)`, `timeoutlen(ms)`, `extensions_dir(path)`,
  `options()`, `buffer_options()`, `window_options()`, `statusline()`, `ui()`,
  `map(mode, lhs, action)`, `noremap(mode, lhs, action)`, and
  `map_keys(mode, lhs, rhs, recursive)`.
- `UiBuilder` — `keyhints()`, `cmdline()`, `search()`, `notifications()`,
  `popup()`, `terminal()`, `finder()`; each returns a typed builder to
  enable/disable, change placement, size/percentages/minimums, borders, colors,
  backgrounds, spacing, completion, search count/incremental preview,
  notification durations/persistence/dismissal/max width percentage, finder
  size/preview ratio, and terminal 80% geometry/style. See [Native UI](UI.md).
- `StatuslineBuilder` / `StatuslineComponent` / `StatuslineCondition` /
  `StatuslineSection` — statusline enabled state, separators, accent/muted
  colors, mode colors, inactive dimming, component enable/disable/order,
  sections, display conditions, icons, and custom literal components. See
  [Statusline](STATUSLINE.md).
- `Key` — typed keys (`Key::Space`, `Key::Char('x')`, `Key::Enter`, `Key::Esc`,
  `Key::F(1)`, modifiers via `.ctrl()`, `.alt()`, `.shift()`); mappings also
  accept notation strings such as `<Leader>w`, `<CR>`, `<C-u>`, `<A-x>`.
- `Mode` — `Normal`, `Insert`, `Visual`, `Cmdline`, `Terminal`.
- `Action` — `Write`, `Quit`, `ForceQuit`, `WriteQuit`, `ForceWriteQuit`,
  `OpenTerminal`, `Rebuild`, `Help`, `FindFiles`, `FindBuffers`, `FindRecent`,
  `FindDirectories`, `FindGrep`, `FindGitFiles`, `FindCommands`,
  `OpenDirectory`, `Messages`, `Command(String)`, and `Keys(KeySequence)`.
- `OptionsBuilder` / `LocalOptionsBuilder` — typed setters for all 20 options
  listed above (including `sidescrolloff` and `jumpstep`). Local builders only serialize values explicitly set.
- `CONFIG_API_VERSION` / `api_version()` — snapshot API version (`1`).

Snapshots written by older SDK versions that omit `statusline` or `ui` load the
complete built-in defaults; invalid statusline or UI configuration (unknown
custom component without text, duplicate ids, invalid colors/modes/buffer
kinds/borders/positions/percentages/durations/dimensions) is rejected and the
previous config remains active.

## Building, startup, and rollback

`:LugideRebuild` performs a unified asynchronous rebuild:

1. Compiles the Rust configuration project with Cargo in a background thread.
2. Runs the candidate executable to validate the snapshot (API version, option
   bounds, mapping syntax, JSON schema).
3. Compiles the extension workspace if present and initializes candidate
   extension workers.
4. Applies the new configuration and extension generation only after both
   succeed. A failed extension build discards the staged config candidate so
   the previous configuration/snapshot/workers remain active.

Build output is bounded (64 KiB diagnostics, 120 s compile timeout, 10 s run
timeout, 2 MiB snapshot cap). Successful builds atomically store the snapshot
at `$XDG_CACHE_HOME/lugide/config-build/config-snapshot.json`.

At startup Lugide loads the last valid snapshot immediately and refreshes the
project in the background if present. Failed/invalid builds never partially
apply; built-in defaults are used when no snapshot exists. Older snapshots that
lack the newer boolean options default those options to `true`.

## Migrating from legacy TOML

Older Lugide versions read `$XDG_CONFIG_HOME/lugide/config.toml`. TOML is no
longer read. If a legacy file exists, Lugide reports a startup warning and you
can convert it once with `:LugideMigrateConfig`. It converts all previously
supported fields/options/mappings (including the new options), leaves
`config.toml` untouched, refuses to overwrite an existing project, and
materializes the SDK. Run `:LugideRebuild` afterwards.

## Extension workspace

The default extension workspace is
`$XDG_CONFIG_HOME/lugide/extensions/Cargo.toml`; override it with
`config.extensions_dir("...")`. See [Extensions](EXTENSIONS.md).
