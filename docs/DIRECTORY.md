# Editable directory buffers

Lugide treats directories as editable text buffers inspired by Oil.nvim. This
is not a sidebar explorer and has no preview panels.

Open a directory with `:Directory [path]`, `:Oil [path]`, `:edit <directory>`,
`<Leader>e`, or by passing a directory path to Lugide. Opening a directory from
the file finder also creates a directory buffer.

## Listing format

Each line is one entry:

- Directories end with `/` (for example `src/`).
- Symlinks end with `@` (for example `link@`).
- Files have no suffix.
- Names preserve spaces and Unicode; `\`, newline, CR, tab and `@` are escaped
  as `\\`, `\n`, `\r`, `\t`, `\@` for round-tripping.
- Entries are sorted directories first, then files, then symlinks,
  case-insensitively with a stable name tie-breaker.
- Hidden entries (leading `.`) are hidden by default; press `.` to toggle.

The status line shows the selected entry type, size, and read-only marker.

## Editing workflow

Changes are staged in the buffer and are not applied on each keystroke.

| Key | Action |
|---|---|
| `j` / `k` | Move through entries |
| `h` | Open parent directory |
| `l` / `Enter` | Enter a directory or open a file |
| `a` | Open a new line at the end and enter Insert |
| `d` | Remove the selected line from the buffer (stages deletion) |
| `r` | Enter Insert at the end of the filename to rename (Ctrl-U clears it) |
| `C` | Enter command line prefilled with `:DirectoryCopy ` |
| `R` | Refresh the listing from disk (refuses unsaved edits) |
| `.` | Toggle hidden files (refuses unsaved edits) |
| `q` / `Esc` | Close directory buffer (refuses unsaved changes) |

You can also use ordinary modal editing (`A`, `c`, `u`, etc.) on the listing
text. Editing a line's name or path produces a rename or move; adding a line
creates a file/directory; deleting a line deletes the entry; changing a line to
a relative path such as `sub/newname.txt` moves the entry.

`:write` applies the staged plan; directory buffers never write their text to
disk as a file. `:write!` skips the deletion confirmation prompt.

## Transactions and safety

Before any filesystem mutation the complete plan is validated:

- invalid names, empty components, `.`/`..` traversal, absolute paths, and
  escaping the base directory are rejected;
- duplicate destinations, collisions with existing entries, missing sources,
  and conflicting operations are rejected;
- destinations whose parent traverses a symlink are rejected (unsafe symlink
  traversal);
- recursive directory deletion requires confirmation (`allow_recursive_delete`
  is enabled only after the `:write` confirmation flow);
- delete/copy never follows symlinks to their targets.

Apply uses a staging directory inside the base directory to keep backups of
deleted entries. If a later operation fails, completed operations are undone in
reverse order and the original error is returned. If rollback itself fails, the
staging directory is preserved and its path is reported.

Deletion confirmation uses the bottom prompt:
`Apply N filesystem change(s) including M deletion(s)? (y/n)`. `y` applies,
`n` or `Esc` cancels and leaves the buffer unchanged.

Copies use `:DirectoryCopy <destination>` while selecting an entry. The
destination is resolved relative to the directory buffer unless absolute;
existing destinations are never overwritten, and symlink targets are not
copied through. Direct library APIs (`copy_entry`, `move_entry`, `create_file`,
`create_dir`, `delete_entry`) exist in the `lugide-fs` crate.

## Limitations

- Only UTF-8 names can be represented in the text buffer; invalid-UTF-8 entry
  names are skipped when loading.
- Symlink creation from the directory buffer is unsupported (symlinks can be
  listed, opened, renamed, copied as links, and deleted safely).
- Directory operations are validated and rolled back best-effort; they are not
  an OS-level atomic transaction against simultaneous external filesystem
  changes.
- Refresh-on-idle is manual (`R`); external filesystem changes are not watched.
