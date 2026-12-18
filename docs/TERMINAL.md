# Integrated terminal and graphics

## Host-terminal model

Lugide is a terminal application. When you launch it from Kitty, Ghostty,
WezTerm, Konsole, iTerm2, or another terminal, it uses that host terminal for
input, output, and graphical rendering. Lugide never selects, launches,
requires, or configures an outer terminal emulator, and it never spoofs
terminal identity variables or sets `TERM=xterm-kitty`.

Lugide forwards supported terminal graphics protocols to the terminal in which
it is running. Actual image decoding (when required by the protocol), GPU
rendering, and placement are handled by that host terminal. Lugide does not
decode or embed a raster image renderer; it captures child graphics protocol
messages, tracks session ownership/lifecycle, and re-emits validated protocol
messages through the active host connection.

## Floating terminal sessions

The integrated terminal is a centered floating panel inspired by toggleterm.
The default and only built-in layout is floating. One default terminal instance
is built in; numbered mappings such as `<Leader>t1` are intentionally not added
yet, while the core `FloatingTerminalManager` is keyed by instance id so future
Rust configuration can register and manage additional instances.

- `Ctrl-\` toggles the floating terminal globally from Normal, Insert,
  Visual, operator-pending, Command-line, and Terminal modes (Terminal mode
  intercepts it before forwarding to the shell). `:terminal [command]` opens the
  same floating instance (with `$SHELL` by default, or `$SHELL -c "<command>"`
  when a command is given).
- Opening displays a centered Card with an integrated titled top border, the
  terminal grid as the Card body, and a help footer separated from the body.
  The panel never embeds its own statusline; Lugide's single global statusline
  at the absolute bottom follows the terminal context.
- Pressing `Ctrl-\` again hides the panel while leaving the shell process, PTY
  state, scrollback, and screen contents alive. Pressing it again reopens the
  same instance/process; repeated toggles do not spawn new shells. Hiding does
  not terminate the process, and editor focus returns to the previously active
  window/buffer.
- When the process exits (status code `0`, any nonzero code, or a signal), the
  floating panel closes automatically, its PTY/session and buffer references are
  cleaned up, the panel's layout reservation is released, and focus returns to
  the previous editor window/buffer in Normal mode. Nonzero exits report a
  warning. Reopening after termination creates a fresh valid shell process with
  no ghost panel or duplicate instance.
- Closing is separate from hiding: `:TerminalClose` terminates and removes the
  floating terminal (including a hidden running instance). Running `exit` in
  the shell terminates the process and closes the panel via the exit lifecycle;
  hiding does not kill it.
- The panel defaults to **80% x 80%** of the available editor viewport
  (excluding the global statusline and other reserved UI regions), centered,
  with sensible minimum dimensions (32x8) and safe clamping on small terminals.
  Borders, title, footer, and the global statusline are not counted as usable
  terminal content space: the PTY rows/columns equal the Card body interior.
  Configured percentages/minimums, border style, colors, and background are
  available via `config.ui().terminal()` (see [Native UI](UI.md)). Resizing the
  outer terminal recalculates the panel and PTY geometry immediately.
- Each terminal instance owns its PTY session, VT state, scrollback (10,000
  lines), input/output queues, and image namespace.
- Up to **16** simultaneous terminal sessions are allowed; further attempts are
  rejected with an error.

### Environment and emulation

PTY children receive `TERM=xterm-256color` and `COLORTERM=truecolor`, matching
Lugide's VT emulation. Stale host-terminal/passthrough variables (`TMUX`,
`KITTY_*`, `TERM_PROGRAM`, `ITERM_*`, `WEZTERM_*`, `GHOSTTY_*`, `STY`, `WINDOW`,
etc.) are removed from the child environment so programs do not try to talk
through the wrong terminal stack or inherit misleading identity. Graphics
capability is advertised to children only through the terminal protocols Lugide
can actually forward.

Terminal emulation uses `vt100` (VT/xterm core, scrollback, alternate screen,
colors, cursor state) and renders ANSI, 256-color, and truecolor attributes.
Basic terminal queries are answered per session in stream order: primary and
secondary device attributes, cursor position (`CSI 6n`/`?6n`, DECXCPR includes
the page field), and window-size queries `CSI 14t` (window pixels), `CSI 16t`
(cell pixels), and `CSI 18t` (viewport rows/columns). Responses are capped per
processed output chunk (at most 128) and drained through bounded writer queues so
query floods cannot amplify unbounded input.

## Geometry

Each PTY session tracks `TerminalGeometry { rows, cols, pixel_width,
pixel_height, cell_pixel_width, cell_pixel_height }`.

- Character dimensions and pixel fields are passed to `TIOCSWINSZ`/`PtySize`.
- Host cell/window pixel dimensions are discovered from the OS `TIOCGWINSZ`
  interface and/or active terminal size queries (`CSI 14t`/`16t`); they are
  never invented.
- For the floating panel, the PTY rows/columns equal the Card body interior
  (panel width minus borders, panel height minus top border, footer separator,
  footer row and bottom border), shared through one geometry helper between
  rendering and PTY sizing. Pixel size is derived from those cells multiplied by
  the real host cell pixel size when known. If the host does not expose pixel
  sizes, pixel fields remain 0 rather than guessed values.
- Resizing the outer terminal updates the TUI geometry, floating panel geometry,
  all PTY sessions, and the values returned by `CSI 14t`/`16t`/`18t` and
  `TIOCGWINSZ`. Hiding the panel does not terminate the PTY; reopening resizes it
  to the current panel geometry.

## Graphics capability negotiation

On startup Lugide performs an active, bounded (350 ms) capability exchange
against the active host terminal:

1. Kitty protocol query `a=q,i=31` with a dummy image and the documented
   primary-device-attributes fallback (`CSI c` sent last so DA1 bounds all
   preceding replies).
2. Feature query `a=q,i=32,e=T,U=1,C=1` to record host feature support.
3. `CSI 16t`/`CSI 14t` for cell/window pixel sizes.

Replies are matched by exact query ids and parsed with terminators; capability
replies are consumed, and reply-shaped bytes are filtered through a short
bounded post-detection drain window so they do not enter the keyboard pipeline.
Non-reply bytes typed during startup are preserved and replayed as input. The
result is cached for the current host-terminal session. Environment values such as
`TERM`, `TERM_PROGRAM`, and `LC_TERMINAL` are treated only as supplementary
hints; they are never proof of graphical capability except for iTerm2's inline
image protocol, which provides no active query (iTerm2 inline images therefore
remain an environment-hinted fallback outside tmux).

If Kitty graphics support is not verified, no image sequences are emitted,
normal terminal operation continues, and child applications that query graphics
support receive a negative/unsupported response so they can fall back cleanly.
Lugide does not claim image rendering succeeded when the host cannot render it.

### Child query and response routing

- Child Kitty `a=q` queries are validated (medium, format, payload/dimensions)
  and answered `OK` only when host forwarding is active; otherwise the child
  receives `ENOTSUPPORTED`.
- Feature queries echo `e=T` for transmit/display (the forwarded action), plus
  `C=1` only when the host negotiated cursor movement policy and `U=1` only if
  Unicode placeholders are implemented (they are not, so `U=1` is omitted).
  Queries do not disturb an in-progress chunked upload.
- Placement, transmit, delete, and query acknowledgements follow Kitty's
  `q=0`/`q=1`/`q=2` quiet semantics, include image/placement ids when supplied,
  omit unsolicited responses when no id was given, and are bounded per chunk.
  Deletions implement image/placement (`d=i`/`I` with optional `p`) and visible
  screen placement deletion (`d=a`/`A`); unsupported delete selectors and
  animation actions receive an error instead of a false `OK`.
- Responses are written only back to the PTY session that issued the query;
  concurrent sessions cannot receive each other's replies.

## Forwarding and image lifecycle

PTY output is filtered by a streaming, incremental parser before `vt100`:

- Kitty Graphics Protocol APC sequences (`ESC _ G ... ST`) and iTerm2 OSC 1337
  `File=` payloads are recognized across arbitrary PTY read boundaries (split
  APCs, split ST, BEL/ST terminators, chunked `m=1/0` transfers).
- PNG (`f=100`) and raw/integer formats (`f=24`, `f=32`, indexed formats) keep
  their format and source dimensions. Raw formats forward `s`/`v` as required by
  the protocol. Compression `o=z` is preserved for raw formats; compressed PNG
  transmissions are skipped because the required original-size `S` key is not
  tracked.
- Image data is stored bounded (8 MiB per image, 32 MiB per session, 64 images;
  chunked transfers capped at 8 MiB encoded) and images are re-transmitted to
  the host terminal with host-assigned image ids (so child ids never collide
  across sessions or with other applications). Image generation numbers detect
  same-id updates and force retransmission; unchanged frames do not re-emit
  placements.
- Placements are tracked per session and per normal/alternate screen. They are
  translated to screen coordinates, forwarded with their source rectangle,
  pixel offsets inside the anchor cell, and z-index, and cleaned up when they
  disappear, scrollback is browsed, a session or terminal window closes, the
  layout changes, or Lugide exits. When the placement cell extent is known
  (explicit `c`/`r` or derived from real host cell pixel geometry), a placement
  overlapping a pane edge is clipped by cropping its source rectangle
  proportionally; if host cell pixel geometry is unknown and the child omitted
  `c`/`r`, the outer terminal uses the image's natural size and may extend
  beyond a split pane (documented limitation).
- Kitty deletions are per host image; unrelated terminal images are not
  cleared. iTerm2 inline images have no per-image deletion escape, so they are
  re-emitted on redraw.
- Non-graphics escape data is passed to the VT parser. Unterminated graphics
  sequences over the bounded filter budget (1 MiB) are discarded up to their
  terminator instead of being flushed into `vt100`, preventing parser-state
  corruption and unbounded OSC memory.

### Resource limits and shutdown

- Output: bounded per-session queue (1 MiB). When full, the PTY reader blocks
  (kernel PTY backpressure throttles the child) instead of dropping arbitrary
  bytes and corrupting VT state. `TerminalManager::poll` drains fairly in
  round-robin order with a 256 KiB / 256-chunk total budget and 64 KiB /
  64-chunk per-session budget per poll.
- Input: bounded per-session writer queue (256 KiB); keyboard/paste writes never
  block the UI and return a clear backpressure error when full while preserving
  byte order.
- Closing a terminal stops input, closes queues, signals the child's process
  group and Linux session descendants with SIGHUP, escalates to SIGKILL after
  300 ms, reaps the child, and joins helper threads with bounded timeouts.
  Closing/quit leaves no live child processes or helper threads.

## tmux compatibility

tmux is a separate layer from Lugide and from the host terminal. By default
tmux drops graphics escape sequences. To use graphics through tmux, tmux must
allow DCS passthrough (`allow-passthrough on` or `all` on the tmux window/pane)
and the outer terminal must support the graphics protocol. Lugide does not
modify tmux configuration automatically.

When `TMUX` is present, Lugide probes capabilities through tmux DCS passthrough
(`ESC Ptmux;` with doubled ESCs). If the wrapped query succeeds, Lugide wraps
outbound graphics sequences in the same passthrough envelope and forwards
images/placements through tmux; if passthrough is unavailable, the probe fails
and Lugide runs in text-only mode with safe child fallback (`ENOTSUPPORTED`,
no escape corruption). Verified with tmux 3.8a inside Kitty: passthrough
enabled renders forwarded images; passthrough disabled falls back safely.

## Limitations

- Kitty Unicode placeholder placements (`U=1`) are investigated but not
  implemented. A `U=1` transmit/place request is rejected with `ENOTSUPPORTED`
  rather than creating a misplaced direct placement, and child feature queries
  do not advertise `U=1`. Applications should use direct placements without
  `U=1`.
- Kitty animation frames (`a=f`, `a=a`, `a=c`), shared-memory transfer (`t=s`),
  and file-medium symlinks are not supported. File medium is read only for
  regular non-symlink files up to 8 MiB.
- Placements are anchored to screen cells and do not re-scroll with content;
  images are hidden while browsing scrollback.
- iTerm2 inline images are forwarded as basic inline placements for PNG data
  when the environment identifies iTerm2 outside tmux (no active protocol
  negotiation exists); non-PNG iTerm2 payloads without discoverable dimensions
  are skipped, and cleanup on removal relies on redraw rather than per-image
  deletion.
- Pixel geometry depends on the host terminal actually reporting pixel
  dimensions through `TIOCGWINSZ`, `CSI 14t`, or `CSI 16t`; otherwise it remains
  honestly unknown (0) and pane pixel sizes are not invented.
- Text capture cannot prove graphical rendering; visual verification in a
  graphics-capable host terminal is required.
