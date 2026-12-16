# Integrated terminal and graphics

## Terminal sessions

`:terminal [command]` opens a new terminal buffer in a horizontal split above
the current window.

- Without an argument, it spawns `$SHELL` interactively in the editor's
  current working directory with the inherited environment.
- With a command argument, it runs `$SHELL -c "<command>"` in the same PTY.
- Each terminal buffer owns an independent PTY session, VT state, scrollback
  (10,000 lines), and graphics resource namespace.
- Terminal buffers render ANSI, 256-color, and truecolor attributes, cursor
  state, alternate screen, and scrollback.

Input and output run asynchronously through dedicated reader/writer/waiter
threads, so slow child output and large writes do not block the editor UI.

## Modes and keys

- Opening `:terminal` enters Terminal mode; all key input is forwarded to the
  child process unless matched by a Terminal-mode mapping.
- `Ctrl-\ Ctrl-N` leaves Terminal mode and returns to Normal mode.
- In Normal mode on a terminal buffer:
  - `i`, `I`, `a`, `A`, `Enter` re-enter Terminal mode (and tail output).
  - `j`/`k`, arrow keys, `PageUp`/`PageDown`, `Ctrl-U`/`Ctrl-D` scroll
    scrollback; `G` returns to the live bottom.
  - `:q` or `:close` closes the terminal window and terminates the session.
- Terminal mappings use `:tmap`/`:tnoremap` or `mode = "t"` in configuration.
  The conventional escape mapping is:

```vim
:tnoremap <C-x> <C-\><C-n>
```

or in TOML:

```toml
[[mappings]]
mode = "t"
lhs = "<C-x>"
rhs = "<C-\\><C-n>"
```

When the child process exits, the screen remains visible with a
`[Terminal N exited with status ...]` message. The terminal window can still be
closed with `:q`. Closing a terminal window terminates its process; quitting
Lugide cleanly terminates all terminal processes.

Resizing the editor or its splits resizes the PTY (SIGWINCH) and the VT grid.
Basic terminal queries (primary/secondary device attributes and cursor position
requests) are answered so shells and full-screen programs do not wait or warn.

## Graphics support

Lugide implements a dedicated graphics/protocol layer:

1. **Outer terminal capability detection.** On startup Lugide sends an active
   Kitty Graphics Protocol query (`a=q`) and reads the reply directly. Kitty
   Protocol support is only enabled when the outer terminal answers the query.
   Environment hints alone are not trusted inside tmux, where variables like
   `KITTY_WINDOW_ID` can leak from the host terminal. iTerm2 inline images are
   enabled only when not inside tmux and the environment identifies iTerm2.
   If no protocol is detected, graphics sequences from child programs are
   safely ignored and the terminal continues to work normally.

2. **Child output capture.** PTY output is filtered before VT parsing:
   - Kitty Graphics Protocol APC sequences (`ESC _ G ... ESC \`) support
     chunked transmission (`m=1/0`), direct (`t=d`) and file (`t=f`) media,
     PNG (`f=100`) and raw RGB/RGBA formats, image ids, placements
     (`a=t`, `a=T`, `a=p`), deletion (`a=d`), and query acknowledgement.
   - iTerm2 inline image OSC 1337 `File=` payloads are captured.
   - Raw child escape sequences are never written directly to the outer
     terminal; only validated, re-encoded graphics are forwarded.

3. **Safe forwarding.** Captured images are re-transmitted to the outer
   terminal with host-assigned image ids (so child ids cannot collide across
   sessions or with other applications). Placements are translated from
   terminal-grid coordinates into the editor window's content rectangle,
   clipped to the pane (including splits and resizes), and cleaned up when
   placements disappear, a terminal closes, the layout changes, or Lugide
   exits. Kitty images are deleted individually rather than clearing unrelated
   terminal content; iTerm2 inline images are re-emitted on redraw because that
   protocol has no per-image deletion escape.

### Graphics capabilities and limitations

- Direct Kitty placements anchored at the child's cursor are supported and
  verified in Kitty. Placements are hidden while viewing scrollback and
  restored when returning to the live screen.
- Placements are tracked in terminal screen coordinates; content scrolling
  within a terminal does not re-anchor existing placements to scrolled text.
- Kitty Unicode placeholder placement (`U=1`) is not rendered via placeholder
  cells; applications should use direct placement without `U=1`.
- Kitty animation frames (`a=f`) and shared-memory transfer (`t=s`) are not
  supported.
- iTerm2 inline images are forwarded as basic inline placements when the outer
  terminal is identified as iTerm2; Kitty protocol is the primary supported
  path.
- Inside tmux, native Kitty Graphics is not available in tmux 3.8a without
  dedicated passthrough support. Lugide detects this by query failure and
  operates in text-only mode without corrupting the screen. This is an
  environment/multiplexer limitation, not an editor error.
- Text captures of a terminal cannot prove image rendering; visual validation
  in a graphics-capable outer terminal (for example Kitty or Ghostty) is
  required.
