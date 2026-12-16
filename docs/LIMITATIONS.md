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
  per-change deltas rather than whole-file snapshots. Saving during an open
  Insert group seals that group so later edits are tracked as modified.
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
- Recursive mapping expansion is mode-aware for RHS sequences that enter Ex
  command-line (`:...`): the command text is kept literal so Normal-mode
  mappings cannot corrupt it. Other cross-mode recursive RHS expansions are
  expanded in the source mode.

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
  present; edits normalize CR/CRLF to LF internally and CRLF conversion never
  doubles existing CR characters.
- Buffers stay loaded when hidden (like `hidden` enabled). Closing a window for
  a modified buffer that would otherwise be hidden or quitting with unsaved
  buffers requires `!`.
- `:w {file}` writes to the given path without renaming a buffer that already
  has a file name and does not clear its modified flag; an unnamed buffer
  adopts the written path. Writing over a different existing symlink or file
  requires `!`.
- Saving is atomic per file: a unique temporary file is created in the
  destination directory (`O_EXCL`), fully written/flushed/fsynced, given the
  existing file's permission bits, and atomically renamed over the destination,
  followed by best-effort parent-directory fsync. Temporary files are cleaned up
  on recoverable failures. This is not a multi-file transaction.
- Symlinks are written through (including dangling symlink targets) and are
  never replaced by regular files. Directory targets, special files, and
  symlink loops are rejected.
- Existing file permissions (mode bits) are preserved; ownership is preserved
  only for same-user replacement, and extended attributes/ACLs are not copied.
  Read-only files fail without `!` and can be overwritten with `:w!` when the
  directory permits the atomic rename.
- Concurrent external modification is detected using a file stamp captured at
  read/save (length, mtime, and Unix dev/ino). A changed or missing target is
  refused unless `!` forces the write. Changes made between the final check and
  rename are still subject to the platform's atomic rename semantics.
- Loading a file is synchronous on the UI path and has no hard file-size cap;
  extremely large files can still cause a startup/save delay.

## Configuration

- Persistent configuration is a native Rust project compiled by Cargo; TOML,
  YAML, JSON, Lua, and Vimscript are not active configuration languages. The
  internal versioned JSON snapshot is generated/validated automatically and is
  not a user-facing configuration format.
- `:LugideConfigInit` creates a starter project; `:LugideMigrateConfig` converts
  the previously supported TOML schema once. A legacy `config.toml` is never
  read or deleted automatically; Lugide emits a startup warning while it exists.
- The configuration SDK source is installed into the managed
  `$XDG_CONFIG_HOME/lugide/sdk/lugide-config-sdk` directory and referenced by a
  relative path from the user project. It is std-only so builds do not need
  network access, but Cargo and a Rust toolchain are required to compile
  configuration.
- Configuration compilation and execution happen in background threads with
  timeouts (120 s build, 10 s run), process-group termination on timeout, and
  bounded incremental output capture. A failed or invalid build preserves the
  last valid snapshot and active configuration. During `:LugideRebuild` the new
  snapshot is staged as a candidate and committed only after configuration and
  extension activation both succeed; a failed extension build discards the
  candidate so the previous snapshot remains active on disk too. The app's
  config build thread itself cannot be cancelled mid-compile on editor exit and
  may outlive a quit during a build (its cargo process group is still killed on
  timeout).
- Configuration options are limited to the 14 documented options plus leader,
  timeout, extension workspace path, mappings, and buffer/window local option
  defaults. Runtime `:setlocal` overrides are session-local and cleared when a
  new configuration is activated.
- Rebuilding configuration replaces runtime `:map` customizations with the
  project mappings plus active extension mappings.

## UI and options

- UI is terminal-only with a simple status line, line-number/relative-number
  gutter, command/message row, search and visual highlighting, and a scrollable
  pager overlay for help, shell output, mappings, and build errors.
- `incsearch` (incremental search highlighting while typing), `laststatus`,
  `cmdheight`, `statusline` expressions, signs, and syntax highlighting are not
  implemented. Colors use the terminal's defaults plus simple fixed highlight
  styles.
- Option list is the documented set in [Configuration](CONFIGURATION.md); other
  Vim options are unknown. `:set` supports `name`, `noname`, `invname`, `name!`,
  `name?`, and `name=value` (no `+=`/`-=`/`&` reset); `:set` with no arguments
  lists changed options.
- There is no `:messages` history; the bottom row shows the most recent
  message.

## Terminal and graphics

- Terminal emulation uses `vt100` (VT/xterm core, scrollback, alternate screen,
  colors, cursor state) rather than a full libghostty frontend. Advanced VT
  sequences, mouse reporting, and OSC requests beyond title/graphics are
  ignored.
- Terminal sessions are capped at 16. Each session has a 1 MiB output queue
  (the PTY reader blocks on backpressure rather than dropping bytes), a 256 KiB
  input queue with explicit backpressure errors, and 10,000 lines of
  scrollback. Per-poll drainage is bounded and fair across sessions.
- Graphics capture is bounded: 1 MiB pending escape-sequence buffer, 8 MiB per
  image, 32 MiB per session, 64 images, 4096 placements, 8 MiB encoded chunked
  transmission, and at most 128 terminal responses per processed chunk.
  Unterminated oversized APC/OSC sequences are discarded to their terminator
  instead of being passed into `vt100`. Capability replies are filtered during
  detection plus a bounded 750 ms post-detection window; replies arriving after
  that window are outside the protocol's bounded deadline.
- Kitty Unicode placeholder placement (`U=1`) is not forwarded; `U=1` requests
  receive `ENOTSUPPORTED` and feature queries do not advertise it. Animation
  frames (`a=f`/`a=a`/`a=c`), shared-memory transfer (`t=s`), and symlinked
  file-medium images are not supported. Compressed PNG (`f=100,o=z`) cannot be
  safely re-encoded without the original `S` size and is skipped.
- Placements are anchored to screen cells and do not re-scroll with content;
  images are hidden while browsing scrollback. Pane clipping crops the source
  rectangle proportionally only when cell extents are known from explicit
  `c`/`r` or real host cell pixel geometry; otherwise the outer terminal uses
  the image's natural size and it can extend past a split pane. When host cell
  pixel size is unknown, pixel geometry remains unknown (0).
- Kitty graphics requires a verified host query. Inside tmux, graphics only
  work when tmux's own `allow-passthrough` is enabled on the window/pane and the
  outer terminal supports the protocol; otherwise encrypted probe failure leaves
  Lugide in a safe text-only fallback with `ENOTSUPPORTED` replies to children.
  Lugide never modifies the user's tmux configuration.
- iTerm2 inline images are enabled only from the terminal environment hint
  outside tmux (the protocol has no active capability query), are limited to
  PNG payloads with discoverable dimensions, and rely on redraw for removal
  because there is no per-image deletion escape.
- `:!command` runs asynchronously and shows output in a dismissible overlay;
  shell `:read !cmd`/`:write !cmd` piping is not implemented.

## Extensions

- Extensions are trusted local Rust binaries with full user permissions; there
  is no sandbox.
- The protocol is bounded, version-negotiated JSON-RPC over stdin/stdout; native
  Rust trait objects are not shared across the process boundary. Messages are
  capped at 1 MiB, outbound/inbound queues are bounded, and oversized/malformed
  data is handled without freezing the editor.
- Extension build/reload is transactional at generation level: candidate workers
  initialize while old workers remain active; any initialization failure
  preserves the previous extension environment and configuration.
- Extensions can register commands, mappings, and event subscriptions, read
  editor/buffer state, apply edits to the active buffer, show notifications, and
  request a small set of editor actions. They cannot arbitrarily drive
  Normal/Insert key handling or create new editor primitives outside that API.
- `Extension::setup` runs before the initialize response is sent; use it for
  registration/subscription only. `buffer_text()`, `apply_edits()`, and
  `request_action()` calls made during `setup` receive an error.

## Validation scope

Lugide is validated with compilation, formatting, Clippy at deny-warnings level,
and interactive terminal checks (tmux-driven QA and direct Kitty graphics
testing). It has no bundled automated test suite by design.
