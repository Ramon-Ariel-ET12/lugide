# Macros

Lugide supports Vim-style macro recording and playback integrated with the
normal input pipeline, registers, counts, and undo.

## Recording and playback

| Key | Action |
|---|---|
| `q{register}` | Start recording into register `a`-`z` |
| `q` | Stop recording in Normal mode |
| `@{register}` | Replay macro |
| `N@{register}` | Replay macro N times |
| `@@` | Replay the last used macro |

While recording, the single global statusline shows `RECORDING @a`. The indicator clears when
recording stops, and a status message reports the recorded key count.

Keys reaching the editor's Normal/Insert/Visual/Replace pipeline are recorded;
the macro can span modes (for example: `q a i hello<Esc>o world<Esc> q`).
Playback feeds the stored key events back through the same editor pipeline, so
modal semantics, operators, counts, registers, and dot behavior are preserved.

## Safety limits

- Macro key storage is capped at 10,000 keys per macro; exceeding it stops
  recording with a warning.
- Recursion is rejected when a macro invokes itself directly or indirectly
  (`E223: Recursive macro invocation`), with a maximum depth of 32.
- Invalid register names report `E354`; unknown/unrecorded registers report
  `E748`.

## Undo behavior

One playback of `@{register}` (including a counted `N@reg` run) is wrapped in a
single undo transaction per buffer. Pressing `u` undoes the whole playback as
one change group. Errors during playback do not corrupt buffer contents.

## Limitations

- Macros are in-memory for the session; they are not persisted to configuration
  or files unless you yank/paste them manually.
- Only lowercase letter registers are used for recording; uppercase/append
  register semantics are not applied to macros.
- `q` is only recognized as stop while in a clean Normal state; use `Esc` to
  return to Normal first if needed.
