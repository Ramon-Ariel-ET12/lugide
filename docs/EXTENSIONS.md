# Rust extensions

Lugide extensions are written in Rust and compiled into standalone executables.
They run as worker processes launched by the editor; no Lua, Vimscript, or
embedded scripting runtime is involved.

Extensions are trusted local programs running with your operating-system
permissions. The process boundary keeps the native ABI out of the contract and
isolates crashes, but it is not a sandbox.

## Workspace layout

By default Lugide looks for a Cargo workspace in:

```text
$XDG_CONFIG_HOME/lugide/extensions/
├── Cargo.toml          # workspace manifest with member crates
└── <extension>/        # one or more binary crates
    ├── Cargo.toml
    └── src/main.rs
```

Each extension crate builds a `[[bin]]` executable. The binary file stem is the
extension name. `extensions_dir` in `config.toml` can point to a different
workspace directory.

## Minimal example

A complete example lives in
[`examples/extensions/lugide-example`](../examples/extensions/lugide-example).
To use it, copy the example workspace into your extension directory and make
the SDK path in its `Cargo.toml` point to this repository's
`crates/lugide-extension-sdk`:

```bash
mkdir -p ~/.config/lugide/extensions
cp -r examples/extensions/* ~/.config/lugide/extensions/
# edit ~/.config/lugide/extensions/Cargo.toml:
#   lugide-extension-sdk = { path = "/absolute/path/to/lugide/crates/lugide-extension-sdk" }
```

Start Lugide (it builds and loads existing extension workspaces in the
background) or run `:LugideRebuild` inside the editor.

The example registers two commands and one mapping:

- `:LugideExampleWordCount` — reads the active buffer text and shows line, word,
  and character counts.
- `:LugideExampleAppend` — applies an edit to the active buffer and shows a
  notification.
- `<Leader>le` (Normal mode) — runs `:LugideExampleWordCount<CR>`.

## SDK API

Add `lugide-extension-sdk` as a dependency and implement the `Extension` trait:

```rust
use lugide_extension_sdk::{
    run_extension, Context, Event, ExtError, Extension, LogLevel,
};

#[derive(Default)]
struct MyExtension;

impl Extension for MyExtension {
    fn setup(&mut self, ctx: &mut Context) -> Result<(), ExtError> {
        ctx.register_command("MyWordCount", "Count words in the active buffer");
        ctx.register_mapping("n", "<Leader>cw", ":MyWordCount<CR>", true);
        ctx.subscribe("buffer_saved");
        Ok(())
    }

    fn on_command(
        &mut self,
        ctx: &mut Context,
        name: &str,
        args: &[String],
    ) -> Result<(), ExtError> {
        match name {
            "MyWordCount" => {
                let text = ctx.buffer_text()?;
                let words = text.split_whitespace().count();
                ctx.notify(LogLevel::Info, &format!("{words} words"));
                Ok(())
            }
            other => Err(ExtError::msg(format!("unknown command: {other}"))),
        }
    }

    fn on_event(&mut self, ctx: &mut Context, event: &Event) -> Result<(), ExtError> {
        let _ = (ctx, event);
        Ok(())
    }
}

fn main() {
    if let Err(err) = run_extension(MyExtension) {
        eprintln!("my-extension: {err}");
        std::process::exit(1);
    }
}
```

### `Context` methods

| Method | Behavior |
|---|---|
| `register_command(name, description)` | Registers a capitalized Ex command invokable as `:Name [args...]` |
| `register_mapping(mode, lhs, rhs, recursive)` | Registers a key mapping (`"n"`, `"i"`, `"v"`, `"c"`, `"t"`, or full names) |
| `subscribe(event)` | Subscribes to editor events |
| `editor_state()` / `active_buffer()` | Reads the cached editor/buffer state |
| `buffer_text()` | Synchronously fetches the active buffer text from the host |
| `apply_edits(edits)` | Applies edits to the active buffer (host responds after applying) |
| `notify(level, message)` | Shows a notification in the editor |
| `request_action(action)` | Requests `OpenFile`, `Save`, `Quit`, `SetOption`, `SetCursor`, or `ShowMessage` |

`TextEdit` positions use 1-based lines and 1-based Unicode scalar columns; end
positions are exclusive. Inserting at `(line_count, last_line_len + 1)` appends
at the end of the buffer.

### Editor events

`setup` can subscribe to:

- `mode_changed` — `{"from": <mode>, "to": <mode>}`
- `buffer_changed` — `{"buffer": <id>}`
- `buffer_saved` — `{"buffer": <id>, "path": <string|null>}`
- `buffer_opened` — `{"buffer": <id>, "path": <string|null>}`
- `buffer_closed` — `{"buffer": <id>}`
- `cursor_moved` — `{"buffer": <id>, "line": <1-based>, "column": <1-based>}`

The event's editor state is updated before the callback runs.

## Protocol

The SDK hides a line-delimited JSON-RPC-style protocol over stdin/stdout:

- Protocol version: `1` (`PROTOCOL_VERSION`), negotiated in an `initialize`
  handshake. Incompatible workers are rejected with a clear error.
- The host sends `initialize`, `invoke_command` requests, and `event`
  notifications.
- Workers send `register_command`, `register_mapping`, `subscribe`, and
  `notify` notifications, plus `get_active_buffer_text`, `apply_edits`, and
  `request_action` requests.
- Extension binaries must not write non-protocol data to stdout; use stderr
  for diagnostics or `ctx.notify` for user-visible messages.
- Command invocation and initialization are bounded by a host timeout (5
  seconds by default). Malformed messages are discarded without freezing the
  editor; an unresponsive worker is terminated and reported.

## Build and reload lifecycle

`:LugideRebuild` (or the background build performed at startup when a workspace
exists):

1. Runs `cargo build --manifest-path <workspace>/Cargo.toml --target-dir
   $XDG_CACHE_HOME/lugide/extensions-build --message-format=json` in a
   background thread; the editor UI stays responsive.
2. On success, gracefully stops the old worker processes, launches the new
   binaries, collects their registrations, and replaces the extension command
   and mapping registry.
3. On failure, reports the build errors (and opens the compiler output in a
   dismissible overlay) while keeping the previously working extensions active.
4. If a worker crashes or hangs, it is reported and removed; registrations are
   rebuilt from the remaining workers and removing an extension removes its
   commands and mappings.

The extension workspace is not modified by the host; Cargo build artifacts go
only to the staging/cache directory.
