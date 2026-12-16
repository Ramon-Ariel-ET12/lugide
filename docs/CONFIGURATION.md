# Configuration

Lugide reads a single TOML configuration file:

```text
$XDG_CONFIG_HOME/lugide/config.toml
# fallback: ~/.config/lugide/config.toml
```

The file is optional. Without it Lugide starts with built-in defaults. A
configuration parse error is reported on startup and the editor exits with a
clear error message.

## Top-level settings

| Key | Type | Default | Meaning |
|---|---|---|---|
| `leader` | string (key notation or single character) | `"\\"` | `<Leader>` expansion in mappings |
| `timeoutlen` | integer milliseconds | `1000` | Mapping prefix timeout |
| `extensions_dir` | string path | `$XDG_CONFIG_HOME/lugide/extensions` | Extension Cargo workspace |
| `options` | table | defaults below | Editor options |
| `mappings` | array of tables | `[]` | User key mappings |

Paths for `extensions_dir` expand a leading `~`.

## Options

Configure options under `[options]`:

```toml
[options]
number = true
relativenumber = true
ignorecase = true
smartcase = true
hlsearch = true
wrapscan = true
wrap = true
tabstop = 4
shiftwidth = 4
expandtab = true
autoindent = true
scrolloff = 3
showmode = true
ruler = true
```

| Option | Alias | Type | Default | Scope |
|---|---|---|---|---|
| `number` | `nu` | bool | `false` | window |
| `relativenumber` | `rnu` | bool | `false` | window |
| `ignorecase` | `ic` | bool | `false` | global |
| `smartcase` | `scs` | bool | `false` | global |
| `hlsearch` | `hls` | bool | `false` | global |
| `wrapscan` | `ws` | bool | `true` | global |
| `wrap` | | bool | `true` | window |
| `tabstop` | `ts` | integer | `8` | buffer |
| `shiftwidth` | `sw` | integer | `8` | buffer |
| `expandtab` | `et` | bool | `false` | buffer |
| `autoindent` | `ai` | bool | `false` | buffer |
| `scrolloff` | `so` | integer | `0` | window |
| `showmode` | `smd` | bool | `true` | global |
| `ruler` | `ru` | bool | `true` | global |

Scope behavior:

- `:set name=value` / boolean toggles set the global value and the current
  window/buffer local value for local options (so new windows/buffers inherit
  it), and set the global value for global options.
- `:setlocal` writes only the current window/buffer override.
- `:setglobal` writes only the global value; windows/buffers without an
  override follow it.
- `:set` with no arguments shows options differing from defaults in the
  current effective scope; `:set all` shows all values; `:set name?` queries.

`relativenumber` displays the distance from the cursor line; with `number` also
on, the cursor line shows its absolute number. Terminal buffers force `wrap`,
`number`, `relativenumber`, and `scrolloff` off as documented for terminal
buffers.

`expandtab` makes Insert-mode `Tab` insert `shiftwidth` spaces (or `tabstop`
when `shiftwidth` is 0). `autoindent` copies the leading whitespace of the
current line when inserting a new line.

## Mappings

Mappings are an array of tables using key notation:

```toml
leader = "<Space>"
timeoutlen = 1000

[[mappings]]
mode = "n"
lhs = "<Leader>w"
rhs = ":w<CR>"
noremap = true

[[mappings]]
mode = "i"
lhs = "jk"
rhs = "<Esc>"

```

Fields:

- `mode`: `"n"`/`"normal"`, `"i"`/`"insert"`, `"v"`/`"visual"`/`"x"`,
  `"c"`/`"cmdline"`, or `"t"`/`"terminal"`.
- `lhs`: key sequence in Lugide key notation.
- `rhs`: key sequence to emit.
- `recursive`: boolean, default `true` (right-hand side is remapped).
- `noremap`: optional boolean convenience: `noremap = true` sets
  non-recursive when `recursive` is not explicitly false.

Key notation supports literal characters and `<Esc>`, `<CR>`/`<Enter>`,
`<Space>`, `<Tab>`, `<BS>`, `<Del>`, arrows, `<Home>`, `<End>`, `<PageUp>`,
`<PageDown>`, `<F1>`..`<F12>`, `<C-x>`, `<S-x>`, `<A-x>`/`<M-x>`, `<Leader>`,
`<lt>`, and `<Bar>`. Modifiers combine (for example `<C-S-x>`).

Runtime mappings can also be added with `:map` variants and are listed/removed
with `:map`/`:unmap`/`:mapclear`; see [Commands](COMMANDS.md).

## Extension workspace

By default the host looks for a Cargo workspace at
`$XDG_CONFIG_HOME/lugide/extensions/Cargo.toml`. Override it with:

```toml
extensions_dir = "~/src/lugide-extensions"
```

Extension build artifacts are staged in
`$XDG_CACHE_HOME/lugide/extensions-build`. See [Extensions](EXTENSIONS.md).

## Example configuration

```toml
leader = "<Space>"
timeoutlen = 500
extensions_dir = "~/.config/lugide/extensions"

[options]
number = true
relativenumber = true
ignorecase = true
smartcase = true
hlsearch = true
tabstop = 4
shiftwidth = 4
expandtab = true
autoindent = true
scrolloff = 3

[[mappings]]
mode = "n"
lhs = "<Leader>w"
rhs = ":w<CR>"
noremap = true

[[mappings]]
mode = "n"
lhs = "<Leader>q"
rhs = ":q<CR>"
noremap = true

[[mappings]]
mode = "i"
lhs = "jk"
rhs = "<Esc>"

[[mappings]]
mode = "t"
lhs = "<C-x>"
rhs = "<C-\\><C-n>"
```
