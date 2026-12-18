# Commands

Enter Command-line mode with `:`. Commands are parsed into typed command
representations. Exact names and common Vim-style abbreviations are accepted
(`:e`, `:w`, `:q`, `:sp`, `:vs`, `:bn`, `:bp`, `:b`, `:se`, `:setl`, `:setg`,
`:noh`, `:h`, `:ter`, and others). Unknown commands and ambiguous abbreviations
report an error.

## Files and buffers

| Command | Description |
|---|---|
| `:edit[!] [file|directory]` | Open a file or editable directory buffer. Without an argument, reload the current file/directory. `!` discards changes (including pending directory-buffer edits). |
| `:write[!] [file]` | Atomically write a text buffer, or apply staged directory-buffer changes. `!` allows overwriting a different path, bypasses read-only/concurrent-change checks, and skips directory deletion confirmation when permitted. |
| `:wq[!]` | Write/apply current buffer, then close the current window (quit if it is the last window). |
| `:xit[!]` / `:x[!]` | Write/apply if modified, then close/quit. |
| `:quit[!]` / `:q[!]` | Close current window, or quit if last. Refuses if a buffer has unsaved changes unless `!`. |
| `:qall[!]` / `:qa[!]` | Quit all windows. |
| `:bnext [N]` / `:bn` | Next buffer (or N buffers forward). |
| `:bprevious [N]` / `:bp` | Previous buffer. |
| `:buffer {N\|name}` / `:b` | Switch to buffer by number or name. |
| `:ls` / `:buffers` | List loaded buffers. |
| `:pwd` | Show current working directory. |
| `:cd [dir]` | Change working directory (home directory when omitted). |

`:write` refuses to overwrite a different existing file unless `!` is given
(`E13`). Saving preserves CRLF vs LF line endings and trailing-newline state.
Files that are not valid UTF-8 or contain NUL bytes are rejected.

Saving writes a unique temporary file in the destination directory, fsyncs it,
preserves existing permissions, and atomically renames it over the target
(writing through symlinks and cleaning up temporary files on failure). External
modification since load/save, and creation of a file for a previously absent
buffer path, are detected and refused unless `!` is given. Read-only files fail
without `!`. Atomicity is per file, not across multiple buffers.

`:wq`/`:x` on the last window still refuse to exit if other buffers have
unsaved changes; use `:q!` or save them first.

## Directory buffers and filesystem

| Command | Description |
|---|---|
| `:Directory [path]` / `:Oil [path]` / `:dir` | Open or refresh an editable Oil-style directory buffer. Without a path, opens the current file's directory, current directory buffer, or cwd. `:Directory!` refreshes even with unsaved edits. |
| `:DirectoryCopy <destination>` | Copy the entry under the cursor in a directory buffer to a destination relative to the directory (or absolute). Never overwrites; rejects unsafe symlink traversal. |
| `:FindFiles` | Open the native file fuzzy finder for the current working directory (also `<Leader>ff`; there is no separate `Find File` alias). |
| `:FindBuffers` | Open finder for loaded non-terminal buffers. |
| `:FindRecent` | Open finder for recent files. |
| `:FindDirectories` | Open finder for directories under the current working directory. |
| `:FindGrep` / `:Grep` / `:livegrep` | Live smartcase regex grep with snippet metadata, synchronized context preview, and open-at-match-location. |
| `:FindGitFiles` | Files from the nearest enclosing git repository (no git subprocess). |
| `:FindCommands` | Ex command list; Enter pre-fills the command line. |

`:write` in a directory buffer validates and transactionally applies staged
creates, renames, moves, and deletions. Destructive deletions prompt
`Apply N filesystem change(s) including M deletion(s)? (y/n)`. `y` applies,
`n`/`Esc` cancels, and the directory buffer text remains unsaved until applied.
See [Directory buffers](DIRECTORY.md).

## Windows

| Command | Description |
|---|---|
| `:split [file]` / `:sp` | Horizontal split (new window above). Optional file/directory in the new window. |
| `:vsplit [file]` / `:vs` | Vertical split (new window left). Optional file/directory. |
| `:close[!]` / `:clo` | Close current window; fails on the last window (`E444`). |
| `:only[!]` / `:on` | Close all other windows (refuses modified buffers unless `!`). |
| `:resize [N\|+N\|-N]` | Resize current window height. |
| `:vertical resize [N\|+N\|-N]` | Resize current window width. |

Each window keeps its own cursor, viewport scroll, local window options, and
(folded) folding state is tracked per buffer.

## Editing, undo, substitution, and multicursor

Undo (`u`) and redo (`Ctrl-R`) take counts. One Normal command, one Insert
session from entry to `Esc`, one `:s` command, and one macro playback each form
one undo block. New edits after undo discard the redo branch.

Substitution syntax:

```text
:[range]s/<pattern>/<replacement>/[flags]
```

- Default range is the current line. `%` is the whole buffer. Ranges may use
  line numbers, `.`, `$`, `a,b`, and `'<,'>` (last Visual selection).
- Any punctuation character may be used as delimiter (`/`, `#`, `|`, ...).
- Flags: `g` (all matches per line), `i` (ignore case), `c` (confirm each
  match with `y`, `n`, `a`, `q`, `l`; `Esc` aborts).
- Replacement escapes: `&` and `\0`, `\1`..`\9` groups, `\&`, `\\`, `\r`, `\t`.
- Empty pattern reuses the last search pattern.
- The whole command is one undo block, including confirmed substitutions.

Multicursor uses Normal `Ctrl-N`/`Ctrl-P`; see [Keybindings](KEYBINDINGS.md).
Macros use Normal `q{reg}`, `q`, `@{reg}`, `N@{reg}`, `@@`; see
[Macros](MACROS.md).

## Messages and notifications

| Command | Description |
|---|---|
| `:messages` | Open bounded in-memory notification/message history in a centered scrollable panel with timestamps/severity; long lines wrap. |
| `:messages clear` | Clear message history and visible notifications. |
| `:Keymaps` / `:whichkey` / `:WhichKey` | Open a list of all active mappings with descriptions/RHS. |

Notifications also appear as stacked native popups (info/success/warning/error)
with configurable durations and dismissal; full text remains in history. See
[Keymap hints and messages](KEYMAP_HINTS.md) and [Native UI](UI.md).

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

Options include `number`, `relativenumber`, `ignorecase`, `smartcase`,
`hlsearch`, `wrapscan`, `wrap`, `tabstop`, `shiftwidth`, `expandtab`,
`autoindent`, `scrolloff`, `showmode`, `ruler`, `syntax`, `foldenable`,
`showmatch`, and `keyhint`. See [Configuration](CONFIGURATION.md) for defaults
and scopes.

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
  `:mapclear` clears mappings. Adding a mapping that duplicates or shadows an
  existing prefix emits a warning notification.
- Multi-key mapping prefixes are deterministic: an exact mapping dispatches
  immediately, non-exact prefixes wait indefinitely for the next key, and the
  full-width Which-Key panel stays visible until resolution, `Esc` cancellation,
  Backspace rewind, or an abandoned prefix. Backspace removes the last pending
  key without editing text/PTY input, rewinding through arbitrary depth to the
  complete mode-specific root catalogue (Leader, native groups/standalone
  bindings, and effective registered mappings). The root view is display-only
  and does not consume the next key. No inactivity timeout hides the panel;
  `timeoutlen` is accepted only for configuration snapshot compatibility.
  Runtime registry changes, mode changes, and `.rs` configuration rebuilds
  (including leader changes) update hints live.
- Key notation: `<Esc>`, `<CR>`, `<Space>`, `<Tab>`, `<BS>`, `<Del>`, arrows,
  `<Home>`, `<End>`, `<PageUp>`, `<PageDown>`, `<F1>`..`<F12>`, `<C-x>`,
  `<S-x>`, `<A-x>`/`<M-x>`, `<Leader>`, `<lt>`, `<Bar>`.
- `<expr>`, `<silent>`, `<buffer>`, and `<script>` mapping attributes are not
  implemented.

## Shell and terminal

| Command | Description |
|---|---|
| `:terminal [command]` | Open the centered 80% floating PTY terminal (default instance). Default runs `$SHELL`; a command string is run with `$SHELL -c`. |
| `:TerminalToggle` | Toggle the floating terminal panel (also bound globally to `Ctrl-\` from Normal, Insert, Visual, operator-pending, Command-line, and Terminal modes). Hiding preserves the running process and returns focus to the previous editor window. |
| `:TerminalClose` | Remove the floating terminal panel and terminate its process separately from hiding. Process exit (code 0 or nonzero) automatically closes and cleans up the panel and restores focus. |
| `:!command` | Run a shell command asynchronously. When finished, output, stderr, and exit status appear in a dismissible scrollable overlay. |
| `:sh` | Suspend the editor UI, start an interactive `$SHELL`, and return when it exits. |
| `:nohlsearch` / `:noh` | Clear search highlighting until the next search. |
| `:help [topic]` | Open the built-in help overlay. |

## Configuration and extensions

| Command | Description |
|---|---|
| `:LugideRebuild` | Unified asynchronous rebuild: compile/validate Rust configuration, compile extension workspace, initialize candidate workers, then apply both transactionally. Any failure preserves the previous configuration/workers. |
| `:LugideConfigInit` | Create a starter Rust configuration project under `$XDG_CONFIG_HOME/lugide/config/` without overwriting existing files. |
| `:LugideMigrateConfig` | Convert a legacy `config.toml` into an equivalent Rust configuration project. TOML is left untouched; run `:LugideRebuild` afterwards. |

Configuration is a native Rust project (see [Configuration](CONFIGURATION.md));
TOML is not read as active configuration.

Extension commands use capitalized names registered by an extension (for
example `:LugideExampleWordCount`). Unknown names produce
`E492: Not an editor command`.

## Status and error messages

Errors and notifications appear only as stacked native notification Cards
(default top-right, compact width capped at 45% of the viewport, errors persist
until `Esc` dismisses them); the legacy bottom-row notification renderer is
gone. Full multiline text and Vim-style error codes (`E37`, `E354`, `E444`,
`E486`, `E492`, `E518`, `E223`, ...) are stored in `:messages` history. Press
`Esc` to cancel an incomplete sequence or dismiss visible notifications; an
invalid prefix does not leave the editor stuck. The single global statusline at
the absolute bottom shows editor/terminal context and macro recording.
