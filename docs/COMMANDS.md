# Commands

Enter Command-line mode with `:`. Commands are parsed into typed command
representations. Exact names and common Vim-style abbreviations are accepted
(`:e`, `:w`, `:q`, `:sp`, `:vs`, `:bn`, `:bp`, `:b`, `:se`, `:setl`, `:setg`,
`:noh`, `:h`, `:ter`, and others). Unknown commands and ambiguous abbreviations
report an error.

## Files and buffers

| Command | Description |
|---|---|
| `:edit[!] [file]` | Open a file. Without a file name, reload the current file. `!` discards changes. |
| `:write[!] [file]` | Atomically write the buffer. Without a file name, write to the current path. `!` allows overwriting an existing different path and bypasses read-only/concurrent-change checks when the filesystem permits it. |
| `:wq[!]` | Write the current file, then close the current window (quit if it is the last window). |
| `:xit[!]` / `:x[!]` | Write the current file if modified, then close/quit. |
| `:quit[!]` / `:q[!]` | Close current window, or quit if last. Refuses if a buffer has unsaved changes unless `!`. |
| `:qall[!]` / `:qa[!]` | Quit all windows. |
| `:bnext [N]` / `:bn` | Next buffer (or N buffers forward). |
| `:bprevious [N]` / `:bp` | Previous buffer. |
| `:buffer {N\|name}` / `:b` | Switch to buffer by number or name. |
| `:ls` / `:buffers` | List loaded buffers. |
| `:pwd` | Show current working directory. |
| `:cd [dir]` | Change working directory (home directory when omitted). |

`:write` refuses to overwrite a different existing file unless `!` is given
(`E13`). Saving preserves CRLF vs LF line endings and preserves whether the
file had a trailing newline. Files that are not valid UTF-8 or contain NUL
bytes are rejected with an error instead of being silently modified.

Saving writes a unique temporary file in the destination directory, fsyncs it,
preserves existing permissions, and atomically renames it over the target
(writing through symlinks and cleaning up temporary files on failure). External
modification since the file was read is detected and refused unless `!` is
given. Read-only files fail without `!`. Atomicity is per file, not across
multiple buffers.

`:wq`/`:x` on the last window still refuse to exit if other buffers have
unsaved changes; use `:q!` or save them first.

## Windows

| Command | Description |
|---|---|
| `:split [file]` / `:sp` | Horizontal split (new window above). Optional file in the new window. |
| `:vsplit [file]` / `:vs` | Vertical split (new window left). Optional file. |
| `:close[!]` / `:clo` | Close current window; fails on the last window (`E444`). |
| `:only[!]` / `:on` | Close all other windows (refuses modified buffers unless `!`). |
| `:resize [N\|+N\|-N]` | Resize current window height. |
| `:vertical resize [N\|+N\|-N]` | Resize current window width. |

Each window keeps its own cursor, viewport scroll, and local window options.

## Editing, undo, and substitution

Undo (`u`) and redo (`Ctrl-R`) take counts. One Normal command, one Insert
session from entry to `Esc`, and one `:s` command each form one undo block.
New edits after undo discard the redo branch.

Substitution syntax:

```text
:[range]s/<pattern>/<replacement>/[flags]
```

- Default range is the current line. `%` is the whole buffer. Ranges may use
  line numbers, `.`, `$`, `a,b`, and `'<,'>` (last Visual selection).
- Any punctuation character may be used as the delimiter (`/`, `#`, `|`, ...).
  Escape the delimiter with `\`.
- Flags: `g` (all matches per line), `i` (ignore case), `c` (confirm each
  match with `y`, `n`, `a`, `q`, `l`; `Esc` aborts).
- Replacement escapes: `&` and `\0` (whole match), `\1`..`\9` groups, `\&`,
  `\\`, `\r` (line break), `\t` (tab).
- An empty pattern reuses the last search pattern.
- The whole command is one undo block, including confirmed substitutions.

Examples:

```text
:s/foo/bar/g
:%s/foo/bar/g
:1,3s/old/new/gi
:%s/foo/bar/gc
```

## Options

```text
:set                show options changed from defaults (current scope)
:set all            show all option values
:set option         enable a boolean option (or show a numeric value)
:set nooption       disable a boolean option
:set invoption      toggle a boolean option
:set option!        toggle a boolean option
:set option?        query a value
:set option=value   assign a value
:setlocal ...       local scope only (window/buffer)
:setglobal ...      global scope only
```

See [Configuration](docs/CONFIGURATION.md) for option names, scopes, and
defaults.

## Mappings

```text
:map    :nmap    :vmap    :xmap    :imap    :cmap    :tmap
:noremap :nnoremap :vnoremap :xnoremap :inoremap :cnoremap :tnoremap
:unmap  :nunmap  :vunmap  :xunmap  :iunmap  :cunmap  :tunmap
:mapclear :nmapclear :vmapclear :xmapclear :imapclear :cmapclear :tmapclear
```

- `:map`/`:noremap`/`:unmap` target Normal and Visual; mode-specific commands
  target one mode (`n` normal, `v`/`x` visual, `i` insert, `c` command-line,
  `t` terminal).
- `:noremap` variants do not remap their right-hand side; plain `:map`
  variants do (with a recursion depth guard).
- `:map` with no arguments opens a list of mappings; `:unmap` removes one;
  `:mapclear` clears mappings.
- Multi-key mapping prefixes wait up to `timeoutlen` (milliseconds) before the
  unmatched keys are processed normally.
- Key notation: `<Esc>`, `<CR>`, `<Space>`, `<Tab>`, `<BS>`, `<Del>`, arrows,
  `<Home>`, `<End>`, `<PageUp>`, `<PageDown>`, `<F1>`..`<F12>`, `<C-x>`,
  `<S-x>`, `<A-x>`/`<M-x>`, `<Leader>`, `<lt>`, `<Bar>`, `<Nop>` not supported.
- `<expr>`, `<silent>`, `<buffer>`, and `<script>` mapping attributes are not
  implemented.

## Shell and terminal

| Command | Description |
|---|---|
| `:terminal [command]` | Open an integrated PTY terminal in a horizontal split. Default runs `$SHELL`; a command string is run with `$SHELL -c`. |
| `:!command` | Run a shell command asynchronously. When finished, output, stderr, and exit status appear in a dismissible scrollable overlay. |
| `:sh` | Suspend the editor UI, start an interactive `$SHELL`, and return to the editor when it exits. |
| `:nohlsearch` / `:noh` | Clear search highlighting until the next search (without changing `hlsearch`). |
| `:help [topic]` | Open the built-in help overlay. |

## Configuration and extensions

| Command | Description |
|---|---|
| `:LugideRebuild` | Unified asynchronous rebuild: compile and validate the Rust configuration project, compile the extension workspace, initialize candidate workers, then apply the new configuration and extensions transactionally. Any failure preserves the previously active configuration and workers. |
| `:LugideConfigInit` | Create a starter Rust configuration project under `$XDG_CONFIG_HOME/lugide/config/` without overwriting existing files. |
| `:LugideMigrateConfig` | Convert a legacy `config.toml` into an equivalent Rust configuration project. The TOML file is left untouched; run `:LugideRebuild` afterwards. |

Configuration is a native Rust project (see [Configuration](CONFIGURATION.md));
TOML is not read as active configuration.

Extension commands use capitalized names registered by an extension (for
example `:LugideExampleWordCount`). Unknown names produce
`E492: Not an editor command`.

## Status and error messages

Errors and notifications appear in the bottom message row, prefixed with
Vim-style error codes where applicable (`E37`, `E444`, `E486`, `E492`, `E518`,
and so on). Press `Esc` to cancel an incomplete Normal-mode sequence; an
invalid prefix does not leave the editor stuck.
