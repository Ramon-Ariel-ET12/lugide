# Native fuzzy finder

Lugide provides an asynchronous fuzzy finder built on `nucleo-matcher` (the
matcher engine from the nucleo project). It never invokes `fzf` or another
external executable.

## Sources

Open with a default mapping or Ex command:

| Mapping | Command | Source |
|---|---|---|
| `<Leader>ff` | `:FindFiles` | Files under the current working directory |
| `<Leader>fb` | `:FindBuffers` | Open non-terminal buffers |
| `<Leader>fr` | `:FindRecent` | Recently opened files |
| `<Leader>fd` | `:FindDirectories` | Directories under the current working directory |

File and directory traversal runs on a background worker thread using the
`ignore` crate: `.gitignore` / `.git/info/exclude` / global gitignore rules are
respected, symlinks are not followed, and hidden files are excluded by default.
Results are bounded (50,000 files, 20,000 directories) and scoring keeps the
top 200 matches.

## Interface

- Type to filter in real time. Queries are coalesced; matching happens off the
  UI thread.
- Matched characters are highlighted in the result list.
- `Up`/`Down`, `Ctrl-P`/`Ctrl-N`, or `Tab` move the selection.
- `Enter` opens the file/directory/buffer.
- `Backspace` edits the query; `Ctrl-U` clears it; `Esc`/`Ctrl-C` cancels and
  cancels background traversal immediately.
- Results show title and path/subtitle; `Ctrl-P`/`Ctrl-N` wrap around.
- Closing the popup (or dropping the session) signals cancellation and joins
  the worker without hanging.

Opening a file uses the normal buffer path (reusing an existing buffer for the
same path), adds it to recent files, and updates directory/recent/buffer
sources next time they open. Recent files are kept in memory for the session
(up to 100 entries) and are not persisted to disk.

## Extensibility

The `lugide-finder` crate exposes the public `SearchProvider` trait,
`FinderItem`, `FinderSession`, `StaticProvider`, `FileProvider`, and
`DirectoryProvider`. New native providers can be implemented without changing
the UI. Extension worker RPC does not yet expose provider registration; that is
a documented limitation.
