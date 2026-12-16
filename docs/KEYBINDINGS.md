# Keybindings

Notation: `<C-x>` is Ctrl+x, `<A-x>` is Alt/Meta+x, `<S-x>` is Shift+x.
A leading count repeats most commands (for example `3j`, `2w`, `2dd`).

## Modes

| Key | Action |
|---|---|
| `Esc` | Return to Normal mode from Insert, Replace, Visual, Command-line |
| `Ctrl-[` | Same as `Esc` |
| `i` / `I` | Insert before cursor / before first non-blank |
| `a` / `A` | Insert after cursor / at end of line |
| `o` / `O` | Open new line below / above and enter Insert |
| `R` | Enter Replace mode |
| `v` / `V` / `Ctrl-V` | Character / line / block Visual mode |
| `:` | Ex command line (`:` from Visual inserts `'<,'>`) |
| `/` / `?` | Forward / backward search |
| `Ctrl-\ Ctrl-N` | Leave Terminal mode for Normal mode |

## Normal mode motions

| Key | Action |
|---|---|
| `h` `j` `k` `l`, arrows | Move left/down/up/right |
| `0` / `^` / `$` | Column 0 / first non-blank / end of line |
| `w` `W` `b` `B` `e` `E` | Word / WORD motions |
| `gg` / `G` | First line / last line (with count: line number) |
| `f{char}` `F{char}` | Find character forward/backward on line |
| `t{char}` `T{char}` | Till before/after character |
| `;` / `,` | Repeat last character find / in opposite direction |
| `{` / `}` | Previous / next paragraph boundary |
| `H` `M` `L` | Top / middle / bottom visible line |
| `Ctrl-D` / `Ctrl-U` | Move half a window down / up |
| `zz` / `zt` / `zb` | Center / top / bottom cursor line in viewport |
| `*` / `#` | Search forward / backward for word under cursor |
| `n` / `N` | Repeat search same / opposite direction |

## Editing

| Key | Action |
|---|---|
| `x` / `X` | Delete character under / before cursor |
| `r{char}` | Replace character(s) under cursor |
| `s` / `S` | Substitute character(s) / line(s) and enter Insert |
| `d` `c` `y` + motion | Delete / change / yank motion |
| `dd` `cc` `yy` | Linewise delete / change / yank |
| `D`-style usage | `d$`, `c$`, `y$` work through operator-motion dispatch |
| `p` / `P` | Put after/before cursor (linewise puts below/above) |
| `J` | Join lines with a space |
| `u` / `Ctrl-R` | Undo / redo |
| `.` | Repeat last Normal/Insert change |
| `Y` | Yank to end of line (`y$`, Neovim default) |
| `"a`..`"z` | Use named register (uppercase appends) |
| `"0` / `" _` / `""` | Last yank / black hole / unnamed register |

Text objects work with operators and in Visual mode:

| Object | Meaning |
|---|---|
| `iw` / `aw` | Inner word / word with surrounding whitespace |
| `i"` / `a"` | Inside double quotes / including quotes |
| `i'` / `a'` | Inside single quotes / including quotes |
| `i(` `a(` `i)` `a)` `ib` `ab` | Parentheses block (also `[]`, `{}`, `<>`) |

## Insert and Replace mode

- Printable characters insert text.
- `Enter`, `Tab`, `Backspace`, `Delete`, arrows, `Home`, `End` edit/move.
- `Ctrl-W` deletes previous word; `Ctrl-U` deletes to line start; `Ctrl-R{reg}`
  inserts a register.
- `Tab` inserts spaces when `expandtab` is on (`shiftwidth` spaces).
- `autoindent` copies leading whitespace on new lines.
- `Backspace` in Replace mode restores overwritten characters where recorded.
- Repeat counts on `i`/`I`/`a`/`A` repeat the typed text.

## Visual mode

| Key | Action |
|---|---|
| `o` | Swap selection ends (`O` swaps block corners) |
| `v` / `V` / `Ctrl-V` | Switch/leave character / line / block mode |
| `d` / `x` | Delete selection |
| `c` / `s` | Change selection and enter Insert |
| `y` | Yank selection |
| `p` / `P` | Replace selection with register contents |
| `r{char}` | Replace selected characters |
| `~` | Toggle case of selected text |
| `i`/`a` + object | Select a text object |
| `:` | Ex command line prefilled with `'<,'>` |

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

`Left`/`Right`/`Home`/`End`, `Backspace`, `Delete`, `Ctrl-W` (delete word),
`Ctrl-U` (clear), `Up`/`Down` (history), `Enter` (execute), `Esc` (cancel),
`Ctrl-C` (cancel). `Backspace` on an empty prompt also cancels.

## Terminal mode keys

In Terminal mode, keys are forwarded to the child process except mapped
sequences. `Ctrl-\ Ctrl-N` returns to Normal mode. In Normal mode on a terminal
buffer, `i`/`I`/`a`/`A`/`Enter` re-enter Terminal mode, `j`/`k`/arrows,
`PageUp`/`PageDown`, `Ctrl-U`/`Ctrl-D` scroll scrollback, `G` jumps to the
bottom, and `:q` (or `:close`) closes the terminal window and its session.
