# Keybindings

Notation: `<C-x>` is Ctrl+x, `<A-x>` is Alt/Meta+x, `<S-x>` is Shift+x.
A leading count repeats most commands (`3j`, `2w`, `2dd`). `<Leader>` defaults
to `Space` and is configurable in the Rust configuration project.

## Default leader mappings

These mappings are built into Lugide and appear in which-key hints and `:map`.
User configuration can override any of them.

| Mapping | Action |
|---|---|
| `<Leader>ff` | Native file fuzzy finder (`:FindFiles`) |
| `<Leader>fb` | Open-buffer fuzzy finder (`:FindBuffers`) |
| `<Leader>fr` | Recent-files fuzzy finder (`:FindRecent`) |
| `<Leader>fd` | Directories fuzzy finder (`:FindDirectories`) |
| `<Leader>e` | Open editable directory buffer |
| `<Leader>?` | Show all available keymaps |
| `<Leader>w` | Save current buffer |
| `<Leader>m` | Show message history |
| `Ctrl-\` (every editor mode) | Toggle the centered floating terminal |

The standalone `Find File` command/mapping is intentionally gone; the file
fuzzy finder lives only under `<Leader>ff` / `:FindFiles`. Leader `<Leader>q`
was removed because native `Ctrl-W c` / `Ctrl-W q` already manage windows; no
leader shortcut duplicates native window-management commands.

Any valid incomplete shortcut prefix opens the full-width bottom which-key
panel: Space leader mappings, custom/config/runtime/extension mappings, native
`Ctrl-W`, `g`, `z`, operator-pending motions/text objects, Visual `g`, Insert
`Ctrl-R`, and parameter prefixes. The panel is transparent by default (with a
visible border), sits above the global statusline, and stays visible no matter
how long you pause; it closes when the mapping completes, `Esc` cancels, or an
unrelated key abandons the prefix. During any pending mapping or native prefix,
`Backspace` rewinds the last key (repeatedly through arbitrary depth) without
editing text or forwarding to a PTY; normal `Backspace` works again when no
prefix is active. An ordinary standalone key with no continuation shows no
panel. Press `<Leader>f` for nested hints. Rewinding to empty shows the complete
root catalogue for the current mode — Leader, native `Ctrl-W`/`g`/`z`/`d`/
`c`/`y` groups, standalone native bindings such as `v`, and registered user/
config/runtime/extension mappings — without duplicates. The root view is
display-only and does not consume the next key, so `Ctrl-W`, `g`, `d`, or `v`
still dispatch normally. Runtime `:map`/`:nmap`/`:unmap`, Rust-configuration
rebuilds (including leader changes), mode changes, and extension mappings update
hints automatically.

## Modes

| Key | Action |
|---|---|
| `Esc` / `Ctrl-[` | Return to Normal mode |
| `i` / `I` | Insert before cursor / before first non-blank |
| `a` / `A` | Insert after cursor / at end of line |
| `o` / `O` | Open new line below / above and enter Insert |
| `R` | Enter Replace mode |
| `v` / `V` / `Ctrl-V` | Character / line / block Visual mode |
| `:` | Ex command line (`:` from Visual inserts `'<,'>`) |
| `/` / `?` | Forward / backward search |
| `Ctrl-\` | Toggle floating terminal globally (Normal, Insert, Visual, operator-pending, Command-line, Terminal) |

## Normal mode motions

| Key | Action |
|---|---|
| `h` `j` `k` `l`, arrows | Move left / down / up / right |
| `gj` / `gk` | Move by visual display rows (also works with wrap) |
| `0` / `^` / `$` | Column 0 / first non-blank / end of line |
| `w` `W` `b` `B` `e` `E` | Word / WORD motions |
| `gg` / `G` | First line / last line (with count: line number) |
| `f{char}` `F{char}` | Find character forward/backward on line |
| `t{char}` `T{char}` | Till before/after character |
| `;` / `,` | Repeat last character find / in opposite direction |
| `{` / `}` | Previous / next paragraph boundary |
| `H` `M` `L` | Top / middle / bottom visible line |
| `Ctrl-D` / `Ctrl-U` | Move half a viewport in visual rows |
| `PageDown` / `PageUp` | Move one viewport of visual rows |
| `zz` / `zt` / `zb` | Center / top / bottom cursor line in viewport |
| `*` / `#` | Search forward / backward for word under cursor |
| `n` / `N` | Repeat search same / opposite direction |

When `wrap` is on (default), `j`/`k`/arrows move through wrapped visual rows
and preserve the screen column across tabs, wide Unicode characters, and short
lines. Toggling the terminal size keeps the cursor visible.

## Editing

| Key | Action |
|---|---|
| `x` / `X` | Delete character under / before cursor |
| `r{char}` | Replace character(s) under cursor |
| `s` / `S` | Substitute character(s) / line(s) and enter Insert |
| `d` `c` `y` + motion | Delete / change / yank motion |
| `dd` `cc` `yy` | Linewise delete / change / yank |
| `p` / `P` | Put after/before cursor (linewise puts below/above) |
| `J` | Join lines with a space |
| `u` / `Ctrl-R` | Undo / redo |
| `.` | Repeat last Normal/Insert change |
| `Y` | Yank to end of line |
| `"a`..`"z` | Use named register (uppercase appends) |
| `"0` / `"_` / `""` | Last yank / black hole / unnamed register |
| `"+` / `"*` | System clipboard register |

Text objects work with operators and in Visual mode:

| Object | Meaning |
|---|---|
| `iw` / `aw` | Inner word / word with surrounding whitespace |
| `i"` / `a"` | Inside double quotes / including quotes |
| `i'` / `a'` | Inside single quotes / including quotes |
| `i(` `a(` `i)` `a)` `ib` `ab` | Parentheses block (also `[]`, `{}`, `<>`) |

## Macros

| Key | Action |
|---|---|
| `q{register}` | Start recording in Normal mode; the global statusline shows `RECORDING @a` |
| `q` | Stop recording |
| `@{register}` | Replay macro through the normal input pipeline |
| `N@{register}` | Replay N times |
| `@@` | Replay most recently used macro |

Recursive playback is blocked with `E223`; invalid registers report `E354` or
`E748`. One macro playback is one undo group.

## Multicursor

| Key | Action |
|---|---|
| `Ctrl-N` | Select next occurrence of word under cursor (repeat to add) |
| `Ctrl-P` | Remove most recently added cursor; one cursor left clears all |
| `i` / `a` + typing | Replace all selections / insert at every cursor |

In Insert mode, typed text, `<Enter>`, `<Tab>`, `<Backspace>`, and `<Delete>`
apply simultaneously at all cursors. `Esc` returns to Normal with cursors
intact; `Esc` again or any unrelated Normal command clears multicursor.

## Folding

Syntax folds come from Tree-sitter nodes and require `foldenable` (default on).

| Key | Action |
|---|---|
| `za` | Toggle fold at cursor |
| `zo` / `zc` | Open / close fold at cursor |
| `zR` / `zM` | Open all / close all folds |
| `zj` / `zk` | Jump to next / previous fold start |

Closed folds show a placeholder line (`... N lines folded ...`); hidden lines
are skipped by vertical motion.

## Insert and Replace mode

- Printable characters insert text; `Enter` uses smart autoindent (copies
  indentation and adds one shiftwidth after `{`, `[`, `(`, or `:`).
- Typing a closing `}`, `)`, or `]` on a whitespace-only line dedents one level.
- `Tab` inserts spaces when `expandtab` is on (default), `shiftwidth` spaces.
- `Ctrl-W` deletes previous word; `Ctrl-U` deletes to line start; `Ctrl-R{reg}`
  inserts a register.
- `Esc`, `Ctrl-[`, `Ctrl-C` return to Normal.
- `Backspace` in Replace mode restores overwritten characters where recorded.

## Visual mode

| Key | Action |
|---|---|
| `o` / `O` | Swap selection ends (`O` swaps block corners) |
| `v` / `V` / `Ctrl-V` | Switch/leave character / line / block mode |
| `d` / `x` | Delete selection |
| `c` / `s` | Change selection and enter Insert |
| `y` | Yank selection |
| `p` / `P` | Replace selection with register contents |
| `r{char}` | Replace selected characters |
| `~` | Toggle case of selected text |
| `i`/`a` + object | Select a text object |
| `:` | Ex command line prefilled with `'<,'>` |

`j`/`k` in Visual mode are wrapping-aware when `wrap` is on.

## Editable directory buffers

Directory buffers override a few Normal-mode keys; ordinary editing and
motions still work on the listing text.

| Key | Action |
|---|---|
| `j` / `k` | Move through entries |
| `h` | Go to parent directory |
| `l` / `Enter` | Enter directory or open file |
| `a` | Create entry (new line in Insert mode) |
| `d` | Stage deletion of selected entry line |
| `r` | Rename selected entry (Insert at end of line; Ctrl-U clears) |
| `C` | Prefill `:DirectoryCopy <destination>` for selected entry |
| `R` | Refresh listing from disk |
| `.` | Toggle hidden files |
| `q` / `Esc` | Close directory buffer |

`:w` validates and applies the listing as one transaction. Deletions require
`y`/`n` confirmation; `:w!` applies without confirmation. See
[Directory buffers](DIRECTORY.md).

## Window keys

Press `Ctrl-W` then:

| Key | Action |
|---|---|
| `w` / `p` | Next / previous window |
| `h` `j` `k` `l` | Focus window in direction |
| `c` / `q` | Close current window |
| `o` | Close other windows |
| `s` / `v` | Horizontal / vertical split |
| `+` / `-` | Increase / decrease height |
| `>` / `<` | Increase / decrease width |
| `=` | Equalize window sizes |

## Command-line keys

Command-line input appears in a top-anchored Card popup with command
suggestions. `Left`/`Right`/`Home`/`End`, `Backspace`, `Delete`, `Ctrl-W`
(delete word), `Ctrl-U` (clear), `Up`/`Down` (history), `Tab`/`Shift-Tab`
(cycle command completion), `Enter` (execute), `Esc`/`Ctrl-C` (cancel). Long
input scrolls horizontally and the popup reflows on resize. Search (`/` `?`)
uses the same top prompt layer with live match count; typing previews matches
incrementally, `Enter` commits, and `Esc` restores the prior
cursor/pattern/highlight state. Disable via
`config.ui().cmdline().enabled(false)` / `config.ui().search().enabled(false)`
to fall back to an inline top-anchored prompt (never a bottom command row).

## Finder keys

While the fuzzy finder is open: type to filter, `Left`/`Right`/`Home`/`End`
and `Backspace`/`Delete`/`Ctrl-W`/`Ctrl-U` edit the query, `Up`/`Down` or
`Ctrl-P`/`Ctrl-N`/`Tab`/`Shift-Tab` move the selection, `PageUp`/`PageDown`
scroll the preview, `Enter` opens the selection at its target line/column (or
pre-fills Ex for command results), and `Esc`/`Ctrl-C` cancels. See
[Fuzzy finder](FINDER.md).

## Terminal mode keys

`Ctrl-\` works globally from Normal, Insert, Visual, operator-pending,
Command-line, and Terminal modes; `:terminal [command]` opens the same floating
panel. In Terminal mode, `Ctrl-\` is intercepted before forwarding to the shell
and hides the floating panel while leaving the shell process and its state
alive. Pressing `Ctrl-\` again reopens the same instance. When the shell exits
(code `0` or nonzero), the panel closes automatically, PTY/buffer state is
cleaned up, focus returns to the previous editor window, and `Ctrl-\` opens a
fresh shell. Hiding and closing are separate: hide with `Ctrl-\`; terminate a
running process and remove the panel with `:TerminalClose`. The panel defaults
to 80% x 80% of the usable viewport above the global statusline and has no
internal statusline. Resizing the outer terminal recalculates panel and PTY
geometry. See [Integrated terminal](TERMINAL.md).

## Statusline

Lugide renders exactly one global lualine-style segmented statusline at the
absolute bottom of the viewport (panels and splits never embed duplicates). It
shows mode/recording state, filename/path, modified/read-only state, filetype,
cursor position, progress, search count, selection, encoding, line ending, and
directory/terminal context, adapting to narrow widths. Customize it with
`config.statusline()` in Rust configuration; see [Statusline](STATUSLINE.md).
