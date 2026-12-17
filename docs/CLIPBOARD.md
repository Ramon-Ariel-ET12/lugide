# Clipboard

Lugide integrates system clipboard access with its register architecture using
the `lugide-clipboard` crate. The primary registers are `"+` and `"*`:

```text
"+yy   yank line to system clipboard
"+p    paste system clipboard after cursor
"+P    paste system clipboard before cursor
v ... "+y    yank visual selection to system clipboard
v ... "+p    replace visual selection from system clipboard
```

## Providers

- **Native**: `arboard` provides Wayland, X11, macOS, and Windows clipboard
  support without requiring external utilities on platforms where those APIs
  work. Native operations run on a dedicated worker thread; the UI never
  blocks.
- **OSC 52**: copy fallback for SSH/remote terminals and headless sessions. The
  host writes the OSC 52 escape sequence (wrapped in tmux DCS passthrough when
  `$TMUX` is present) to the terminal. OSC 52 paste is not reliably queryable,
  so paste returns an explicit unsupported error and leaves the buffer intact.
- **Mock**: deterministic provider used by the automated tests.

Provider order is selected from environment hints (`SSH_*`, `WAYLAND_DISPLAY`,
`DISPLAY`, `TMUX`):

- SSH or no display: OSC 52 only;
- tmux with a display: OSC 52 then native;
- normal desktop: native then OSC 52.

Non-headless native failures fall back to OSC 52 copy when possible. Missing or
unsupported providers produce a clear notification instead of blocking or
crashing.

## Queues and limits

Copy/paste requests use a bounded queue of 32 commands. A full queue returns a
"clipboard request queue is full" error instead of growing memory. OSC 52 text
is capped at 100,000 bytes. Duplicate dispatch is safe; failed copy/paste is
reported asynchronously in the message history.

## Platform coverage

- The `lugide-clipboard` unit tests exercise mock copy/paste round-trips,
  provider fallback ordering, OSC 52 UTF-8 encoding and tmux wrapping, size
  cap, unavailable/unsupported errors, bounded queue, and clean shutdown.
- Native `arboard` code is compiled on Linux with Wayland data-control support.
  Interactive native clipboard behavior depends on the running desktop
  session; it was not claimed as tested on Windows/macOS in this environment.
- In headless tmux, `"+` copy emits OSC 52 without touching system clipboard;
  `"+p` reports unsupported paste gracefully.

## Limitations

- OSC 52 paste is not implemented (terminal replies are not standardized or
  queryable safely).
- Clipboard integration with Insert-mode `Ctrl-R +` is not plumbed through the
  async request path; use Normal-mode `"+p` for system clipboard paste.
- System clipboard contents have no linewise metadata; a pasted string ending
  in a newline is treated as linewise, otherwise as characterwise.
