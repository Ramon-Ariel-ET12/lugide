# Native fuzzy finder

Lugide provides an asynchronous, Telescope-style fuzzy finder built natively in
Rust on `nucleo-matcher` and the `ignore` crate. It never invokes `fzf`,
`ripgrep`, or another external executable.

## Sources

Open with a default mapping or Ex command:

| Mapping | Command | Source |
|---|---|---|
| `<Leader>ff` | `:FindFiles` | Files under the current working directory |
| `<Leader>fb` | `:FindBuffers` | Open non-terminal buffers (cursor target preserved) |
| `<Leader>fr` | `:FindRecent` | Recently opened files |
| `<Leader>fd` | `:FindDirectories` | Directories under the current working directory |
| — | `:FindGrep` (aliases `:Grep`, `:livegrep`) | Live regex grep across workspace files (honors editor `ignorecase`/`smartcase`) |
| — | `:FindGitFiles` | Files from the nearest enclosing git repository (no git subprocess) |
| — | `:FindCommands` | Ex commands; Enter pre-fills the command line |

## Path display

One authoritative formatter (`lugide_finder::format_path` /
`PathFormatContext`) formats every path across Files, Directories, GitFiles,
Grep, Buffers, Recent, and preview titles using lexical normalization (without
resolving symlinks) and `/` separators:

1. files inside the active workspace root display workspace-relative (for
   example `crates/lugide-core/src/window.rs`);
2. files outside the workspace but inside `$HOME` display `~/…` (for example
   `~/other-project/src/main.rs`);
3. all other paths display as absolute paths (for example
   `/opt/shared/config/app.toml`).

Workspace-relative takes priority over home-relative. Paths are displayed once
in the primary title; subtitles/result metadata are separate (`file`,
`directory`, `git file`, `buffer N`, `line:col  snippet`, or `recent file`),
never a duplicated path. Spaces are preserved, `..`/`.` components normalize
lexically, prefix siblings are not stripped, and missing workspace roots fall
back to `~/`/absolute formatting. Files with equal basenames stay
distinguishable through their relative/absolute directory portion.

## Traversal and search

File/directory/git traversal runs on a background worker thread using `ignore`:
`.gitignore` / `.git/info/exclude` / global gitignore rules are respected,
symlinks are not followed, and hidden files are excluded by default. Bounds:
50,000 files, 20,000 directories, 200 ranked fuzzy matches, 500 live-grep line
matches, and 512 KiB per grepped file. Binary files (NUL bytes) and invalid
UTF-8 are skipped. `FindGitFiles` returns no items outside a git work tree.
Symbols and diagnostics are intentionally not provided (Lugide has no LSP
index/diagnostic store to report honestly).

## Telescope-style interface

The finder opens as a large centered Card (88% x 85% of the usable viewport by
default, above the global statusline) with a header, two columns, and a footer
of navigation hints:

- **Left column**: top search input with a real cursor and horizontal
  scrolling; result list underneath with selection highlighting, row scrolling,
  matched-character highlights in titles, and highlighted match snippets.
- **Right column**: bounded preview with a title header showing the path (and a
  `truncated` marker when applicable), line numbers, syntax highlighting for
  supported languages, query match highlighting, a prominent selected-match
  highlight, and a focus marker on the selected grep line.
- Preview updates when the selected result changes. Grep previews load around
  the selected match (default 6 context lines), show surrounding context, focus
  the selected occurrence, and highlight all matches on the line with the
  selected occurrence most prominent. Long focused lines automatically scroll
  horizontally around the selected occurrence so the highlighted match is
  visible rather than clipped. `PageUp`/`PageDown` scroll vertically; explicit
  scroll respects the user's position, while new selection/query resets to keep
  the focus visible.
- On narrow terminals the preview column collapses so the result list remains
  usable. All surfaces respect the global statusline reservation.

Preview loading runs on a dedicated latest-wins worker thread; stale responses
are discarded by request id and in-flight loads are cancelled when the selection
or query changes. Preview fallbacks (`Empty file`, `File not found`,
`Binary file`, unreadable directory) render as explicit messages instead of
crashing or blocking input. Preview limits default to 128 KiB read and 400
lines; syntax parsing is skipped above 512 KiB. Open buffers are previewed from
their in-memory text so unsaved edits are visible.

## Interaction

- **Search input**: type to filter live; queries are coalesced off the UI
  thread. Query edits cancel obsolete query-driven searches (for example live
  grep) and a stale result generation can never replace a newer query. While a
  newer query is running, previous-query rows are hidden, `Enter` is gated on
  current results, and submissions are also capped by the session result limit.
- **Grep semantics**: live grep and preview reuse Lugide's native
  `SearchPattern` translation (Rust regex plus Vim-style `\<`, `\>`, `\c`,
  `\C`) and honor the editor's `ignorecase`/`smartcase` options. Invalid
  regexes surface an explicit `Regex error:` diagnostic in the finder body
  instead of silently showing "No matches".
  `Left`/`Right`/`Home`/`End`, `Backspace`, `Delete`, `Ctrl-W` (delete word),
  `Ctrl-U` (clear), `Ctrl-A`/`Ctrl-E`, and paste all edit the query at the
  cursor.
- **Result navigation**: `Up`/`Down`, `Shift-Tab`/`Tab`, `Ctrl-P`/`Ctrl-N` move
  through results (wrapping); selection stays stable by item id when results
  update.
- **Preview scrolling**: `PageUp`/`PageDown`.
- **Open/confirm**: `Enter` opens the current selection once results match the
  active query (stale results cannot be opened). Files and grep results open at
  their target line/column (`:FindGrep` places the cursor at the matched
  occurrence); directories open as editable directory buffers; buffers reuse
  the existing buffer with its target location; commands pre-fill `:command`.
- **Cancel**: `Esc`, `Ctrl-C`, or `Ctrl-[` closes the finder and cancels
  background work. Dropping the session joins workers without hanging.

Opening a file uses the normal buffer path (reusing an existing buffer),
adds it to recent files, and updates directory/recent/buffer sources next time
they open. Recent files are kept in memory for the session (up to 100 entries)
and are not persisted.

## Extensibility

`lugide-finder` exposes `SearchProvider` (`collect`, optional query-driven
`search_query`), `FinderItem`/`FinderLocation`/`FinderMatch`,
`FinderSession`, `FileProvider`, `DirectoryProvider`, `GrepProvider`,
`GitFilesProvider`, `StaticProvider`, and the preview types (`PreviewRequest`,
`PreviewSession`, `PreviewDocument`, `load_preview`). New native providers can
be implemented without changing the UI. Extension worker RPC does not yet expose
provider registration; that is a documented limitation.
