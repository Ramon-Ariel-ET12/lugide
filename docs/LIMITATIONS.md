# Known limitations and differences from Neovim

Lugide implements a practical vanilla editing experience inspired by Neovim's
documented behavior. It is not a complete Neovim implementation and does not
use Neovim source code. The following are the main intentional differences and
limitations of the current milestone.

## Editing engine

- Marks (`'a`, `'<`, `'>` jumps), macros (`q`/`@`), abbreviations, folding,
  tab pages, `g`-prefixed variants beyond `gg`/`gJ`, sentence motions, `%`
  bracket matching, and `>>`/`<<` indentation operators are not implemented.
- Visual block `I`/`A` multi-line insert is not implemented. Visual block `c`
  replaces the deleted block with typed text on all selected lines. Block
  delete/change operate per line, but yanked block text is stored as
  characterwise lines joined by newlines (there is no separate blockwise
  register type), so pasting it inserts text rather than a rectangle.
- `gv` reselection, `U` line undo, and numbered-register history shifting
  (`"1`..`"9`) are not implemented. Named registers `a`-`z`/`A`-`Z`, `"0`,
  unnamed, and `_` black hole work; `+`/`*` behave as the unnamed register
  (no system clipboard integration).
- Dot repeat replays the last Normal/Insert change key sequence (including
  operator+text, visual operators, paste, `r`, `R`, `J`). Ex `:s` commands and
  undo/redo are not themselves recorded as dot changes.
- Undo is a linear group stack (not a tree), is not persisted to disk, and uses
  per-change deltas rather than whole-file snapshots.
- Vertical motions and `j`/`k` work on logical lines; wrapped display lines are
  rendered but `gj`/`gk` display-line motions are not implemented. `H`/`M`/`L`
  and half-page scrolling use the logical viewport.
- Insert-mode count repetition covers `i`/`I`/`a`/`A`; `o`/`O` counts open
  multiple lines without repeating the typed text on each line.
- Replace mode (`R`) tracks overwritten single-line characters for Backspace;
  cross-line replacement/backspace restoration is simplified.
- `:s` replacement escapes and patterns use explicit limits: the pattern
  language is Rust `regex` syntax (see below), and `:s` ranges support numbers,
  `.`, `$`, `%`, pairs, and `'<,'>`. `:s` with no pattern repeats the last
  search pattern, not a separate last-substitute pattern. The `c` confirm flow
  supports `y`, `n`, `a`, `q`, `l`, and `Esc`; count flags (`n`, `e`, `p`) and
  `:&`/`:&&`/`g&` are not implemented.
- Only one tab page exists (splits and windows are fully supported).

## Regular expressions

Search and substitution use Rust's `regex` crate instead of Vim's regex
engine. This is a clean-room, isolated compatibility layer:

- Supported: literals, `.`, character classes, `^`/`$` per line, `*`, `+`,
  `?`, `{n,m}`, groups, alternation, `(?i)` inline flags, Unicode classes,
  `\s`, `\d`, `\w`.
- Vim-style `\<` and `\>` are translated to word boundaries; `\c`/`\C` are
  translated to case flags; `ignorecase` and `smartcase` apply to `/` and `:s`;
  smartcase is not applied to `*`/`#` (ignorecase still is), matching
  documented Nvim behavior.
- Not supported: backreferences in patterns, look-around, Vim magic/very-magic
  (`\v`, `\m`, `\M`, `\V`) semantics, `\zs`/`\ze`, Vim position atoms,
  multi-line `\n` matching, and Vim-specific character classes. `^`/`$` match
  per line.

## Buffers and files

- Only UTF-8 files are supported. Invalid UTF-8, NUL bytes, and CR-only line
  endings are rejected with an error instead of being converted. LF and CRLF
  files are preserved on save, including whether a trailing newline was
  present.
- Buffers stay loaded when hidden (like `hidden` enabled). Closing a window for
  a modified buffer that would otherwise be hidden or quitting with unsaved
  buffers requires `!`.
- `:w {file}` writes to the given path without renaming a buffer that already
  has a file name; an unnamed buffer adopts the written path. Writing over a
  different existing file requires `!`.
- Files are written directly (no backup file or atomic rename/fsync policy).

## UI and options

- UI is terminal-only with a simple status line, line-number/relative-number
  gutter, command/message row, search and visual highlighting, and a scrollable
  pager overlay for help, shell output, mappings, and build errors.
- `incsearch` (incremental search highlighting while typing), `laststatus`,
  `cmdheight`, `statusline` expressions, signs, and syntax highlighting are not
  implemented. Colors use the terminal's defaults plus simple fixed highlight
  styles.
- Option list is the initial set documented in
  [Configuration](CONFIGURATION.md); other Vim options are unknown. `:set`
  supports `name`, `noname`, `invname`, `name!`, `name?`, and `name=value`
  (no `+=`/`-=`/`&` reset); `:set` with no arguments lists changed options.
- There is no `:messages` history; the bottom row shows the most recent
  message.

## Terminal and graphics

- Terminal emulation uses `vt100` (VT/xterm core, scrollback, alternate screen,
  colors, cursor shapes/visibility) rather than a full libghostty frontend.
  Some advanced VT sequences, terminal mouse reporting, and OSC requests beyond
  title/graphics are ignored.
- Graphics forwarding captures Kitty Graphics Protocol direct placements and
  iTerm2 inline images. Kitty Unicode placeholder placement (`U=1`), animation
  frames, shared-memory transfer, and terminal responses to color queries are
  not implemented. Placements do not re-anchor when terminal content scrolls,
  and images are hidden while browsing scrollback.
- Kitty graphics forwarding requires active capability detection to succeed in
  the outer terminal. Inside tmux 3.8a without dedicated Kitty passthrough
  support, detection fails and Lugide runs in text-only mode (environment
  limitation).
- `:!command` runs asynchronously and shows output in a dismissible overlay;
  shell `:read !cmd`/`:write !cmd` piping is not implemented.

## Extensions

- Extensions are trusted local Rust binaries with full user permissions; there
  is no sandbox.
- The protocol is versioned JSON-RPC over stdin/stdout; native Rust trait
  objects are not shared across the process boundary.
- Extensions can register commands, mappings, and event subscriptions, read
  editor/buffer state, apply edits to the active buffer, show notifications,
  and request a small set of editor actions. They cannot arbitrarily drive
  Normal/Insert key handling or create new editor primitives outside that API.
- Extension commands are matched by exact name; startup builds the workspace in
  the background, and `:LugideRebuild` performs an asynchronous rebuild and
  atomic worker swap as described in [Extensions](EXTENSIONS.md).

## Validation scope

Lugide is validated with compilation, Clippy at deny-warnings level, and
interactive terminal checks (including tmux-driven QA and direct Kitty graphics
testing). It has no bundled automated test suite by design.
