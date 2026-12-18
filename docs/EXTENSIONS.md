# Rust extensions

Lugide extensions are written in Rust and compiled into standalone executables.
They run as worker processes launched by the editor; no Lua, Vimscript, or
embedded scripting runtime is involved.

Extensions are trusted local Rust programs running with your operating-system
permissions. The process boundary keeps the native ABI out of the contract and
isolates crashes and malformed IPC, but it is not a sandbox.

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
extension name. Set `extensions_dir` in your Rust configuration project to use
a different workspace.

## Minimal example

A complete example lives in
[`examples/extensions/lugide-example`](../examples/extensions/lugide-example).
Copy the example workspace into your extension directory and point the SDK
dependency in its `Cargo.toml` to this repository's
`crates/lugide-extension-sdk`:

```bash
mkdir -p ~/.config/lugide/extensions
cp -r examples/extensions/* ~/.config/lugide/extensions/
# edit ~/.config/lugide/extensions/lugide-example/Cargo.toml:
#   lugide-extension-sdk = { path = "/absolute/path/to/lugide/crates/lugide-extension-sdk" }
```

Start Lugide (it builds and loads an existing extension workspace in the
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

`setup` runs during initialization before the host receives the handshake
response; use it only for `register_command`, `register_mapping`, and
`subscribe`. Calling `buffer_text()`, `apply_edits()`, or `request_action()`
from `setup` returns an error ("extension is still initializing") rather than
acting on the editor.

### Default UX integration

Extension-registered mappings are real entries in the same mapping registry as
built-in and user mappings: they appear in which-key hints (with an
`Extension: <name>` description), `:map`, and Which-Key discovery, and can be overridden
by user configuration. Extension notifications go through the same bounded
message history shown by `:messages`.

Future extension search-provider registration is available as the public
`lugide-finder::SearchProvider` Rust API but is not yet wired through the worker
RPC protocol.

### Editor events

`setup` can subscribe to:

- `mode_changed` — `{"from": <mode>, "to": <mode>}`
- `buffer_changed` — `{"buffer": <id>}`
- `buffer_saved` — `{"buffer": <id>, "path": <string|null>}`
- `buffer_opened` — `{"buffer": <id>, "path": <string|null>}`
- `buffer_closed` — `{"buffer": <id>}`
- `cursor_moved` — `{"buffer": <id>, "line": <1-based>, "column": <1-based>}`

The event's editor state is updated before the callback runs.

## Protocol and limits

The SDK hides a bounded line-delimited JSON-RPC-style protocol over stdin/stdout:

- Protocol version `1` (`PROTOCOL_VERSION`) is negotiated in `initialize`: the
  host advertises its supported versions, the worker verifies its own version is
  supported and replies with the selected version. Mismatches produce a clear
  diagnostic instead of silent failure.
- Messages are bounded to 1 MiB in both directions. Reading is incremental and
  bounded; oversized lines are discarded/classified without unbounded allocation.
- Outbound per-worker queue: 512 messages / 4 MiB. Critical responses (command
  responses, host-request responses, initialize) are never silently dropped: if
  the queue cannot accept one, the worker is failed/reported. Event lines are
  bounded and may be dropped/coalesced under pressure.
- Inbound shared queue: 1024 messages / 8 MiB estimated; workers experience
  natural stdout backpressure when the host is busy. The host drains at most
  256 messages / 2 MiB per poll.
- Per-worker caps: 128 commands, 128 mappings, 64 subscriptions, 32 pending host
  requests, 16 pending commands, 64 deferred events. Cursor/buffer events are
  coalesced; high-frequency notifications and logs are rate-limited (8/s).
  Request parameters are capped at 512 KiB and 1024 edits; notification text at
  8 KiB.
- Stderr stores the last 40 lines within a 64 KiB total tail; lines are capped
  at 64 KiB.
- Builds: 120 s timeout, 512 KiB captured diagnostics, 32 reported errors, at
  most 32 extension binaries. Cargo processes run in their own process group and
  are terminated/reaped on timeout; shutdown cancels an in-flight build and
  waits for it to clean up within a bounded budget.
- Command invocation and initialization timeouts default to 5 s. Worker
  shutdown kills the process group and joins helper threads with bounded waits,
  so a broken extension cannot freeze the editor.
- Extension binaries must not write non-protocol data to stdout; use stderr for
  diagnostics or `ctx.notify` for user-visible messages.

## Build and reload lifecycle

`:LugideRebuild` is a unified rebuild of configuration and extensions (see
[Configuration](CONFIGURATION.md)); at startup, Lugide loads the last valid
configuration snapshot and builds an existing extension workspace in the
background.

1. `cargo build --manifest-path <workspace>/Cargo.toml --target-dir
   $XDG_CACHE_HOME/lugide/extensions-build --message-format=json` runs in a
   background thread; the UI stays responsive and compilation output is bounded.
2. On compile success, candidate worker processes are launched alongside the
   active generation and initialized. Candidate registrations are hidden until
   the whole candidate generation initializes successfully.
3. Only then is the candidate generation committed: old workers are retired with
   a bounded grace period, candidate workers become active, and a full
   registration snapshot replaces the command/mapping registry. When the
   configuration project changed `extensions_dir`, that workspace path is
   updated only at commit.
4. If compilation fails, or any candidate worker fails to start/initialize or
   times out, the entire candidate generation is terminated and the previously
   active configuration, workspace, workers, commands, and mappings remain in
   place. Compiler errors and worker diagnostics appear in a dismissible overlay.
5. After commit, a crashing or hanging worker is reported and removed; its
   registrations disappear and are rebuilt from the remaining workers. A failed
   worker can be retried with `:LugideRebuild`.

The extension workspace source is never modified by the host; build artifacts
go to the staging/cache directory.
