pub(crate) const HELP_TEXT: &str = "\
Lugide Help
===========

Lugide is a Rust-native modal text editor inspired by Neovim's documented behavior.
A fresh installation is already configured: syntax highlighting, Tree-sitter
folding, a lualine-style segmented statusline, a native fuzzy finder, editable
directory buffers, macros, clipboard registers, native UI popups/notifications,
a floating terminal, wrapping-aware movement, and a persistent transparent
full-width keymap guide work without any user configuration file.

Modes
-----
  Normal      Esc from Insert/Visual/Command-line
  Insert      i I a A o O, s S, c<motion>, R (Replace)
  Visual      v (char), V (line), Ctrl-V (block)
  Command     :  (Ex commands), / ? (search), or :!cmd (shell command)
  Terminal    Ctrl-\\ or :terminal opens the floating terminal; Ctrl-\\ toggles it globally

Default leader and mappings (leader = Space; override in Rust config)
--------------------------------------------------------------------
  <Leader>ff  File fuzzy finder    <Leader>fb  Buffer fuzzy finder
  <Leader>fr  Recent fuzzy finder  <Leader>fd  Directory fuzzy finder
  <Leader>e   Open directory buffer (current file's directory or cwd)
  <Leader>?   Show available keymaps
  <Leader>w   Save file
  <Leader>m   Message history
  Ctrl-\\      Toggle floating terminal globally (Normal, Insert, Visual,
              operator-pending, Command-line and Terminal modes)
  No standalone Find File alias or redundant <Leader>q window mapping exists.
  Key hints: any valid incomplete prefix opens a transparent full-width bottom
  panel: mapping registry entries plus native Ctrl-W, g, z, operator-pending
  text objects, Visual g, and Insert Ctrl-R. It stays visible until the mapping
  resolves, Esc cancels, or the prefix is abandoned; there is no inactivity
  timeout. Ordinary standalone keys with no continuation show no panel. Exact
  mappings dispatch immediately and take precedence over longer prefixes.

Normal-mode motions
-------------------
  h j k l  arrows      0 ^ $        gg G       H M L
  w W b B e E          f F t T ; ,  { }
  j/k move across wrapped visual lines when wrap is on; gj/gk force visual rows.
  Ctrl-D / Ctrl-U move half a viewport in visual rows; zz/zt/zb move viewport.
  Prefix counts work: 3j, 2w, 4x, 2dd.

Operators, editing and registers
--------------------------------
  d c y + motion or doubled (dd cc yy), plus x X s S p P J r R u Ctrl-R .
  Text objects: iw aw i\" a\" i' a' i( a( (also i) a) ib ab)
  Visual: d c y x p r<char> ~ (delete/change/yank/put/replace)
  Registers: \"a-\"z named, \"A-\"Z append, \"0 yank, \"_ black hole,
             \"+ and \"* system clipboard (native provider or OSC 52 copy)
  Undo/redo groups one Normal command, one Insert session, or one macro playback.

Macros
------
  q{register}  start recording in Normal mode (bottom row shows RECORDING)
  q            stop recording
  @{register}  replay macro; N@{register} replays N times
  @@           replay the most recently used macro
  Recursive macro invocation is rejected with E223 instead of looping forever.

Multicursor
-----------
  Ctrl-N       select next occurrence of the word under the cursor (repeat to add)
  Ctrl-P       remove the most recently added cursor; one left clears all
  i / a + typing replaces all selections or inserts at every cursor
  Backspace/Delete in Insert mode apply to every cursor; Esc/other Normal commands
  leave or clear the multicursor session. :undo restores the whole edit atomically.

Syntax highlighting and folding
-------------------------------
  Automatic language detection for Rust, JavaScript/TypeScript/TSX, Python, C,
  C++, Go, JSON, TOML, Markdown, Bash, HTML, CSS and YAML (bundled grammars).
  za  toggle fold at cursor        zo / zc  open / close fold at cursor
  zR  open all folds               zM       close all folds
  zj / zk  jump to next / previous fold start
  :set syntax / :set nosyntax      toggle highlighting (large files >2 MiB skip it)
  :set foldenable / :set nofoldenable

Search and substitution
-----------------------
  /pattern  ?pattern   n N   * #   :nohlsearch
  :s/pattern/replacement/flags   :%s/pattern/replacement/g
  Flags: g (all occurrences), i (ignore case), c (confirm y/n/a/q)
  Search options: ignorecase smartcase hlsearch wrapscan

Files, buffers and windows
--------------------------
  :edit[!] [file|directory]  :write[!] [file]  :wq  :x  :quit[!]  :qall[!]
  :split [file]  :vsplit [file]  :close  :only  :resize [+N|-N]
  :bnext  :bprevious  :buffer {N|name}  :pwd  :cd [dir]
  Ctrl-W then: h j k l w (focus) c (close) o (only) s v (split) + - > < =
  :FindFiles :FindBuffers :FindRecent :FindDirectories
  In the finder: type to filter, Up/Down/Tab move, Enter opens, Esc cancels.

Editable directory buffers (Oil-style)
---------------------------------------
  :Directory [path] / :Oil [path] opens a directory buffer; :edit directory and
  starting lugide with a directory path use the same buffer. Buffer text is one
  entry per line (directories end with /, symlinks with @); metadata columns
  (icon, size, permissions, modification time) are rendered read-only beside the
  editable filename. Edits are staged and applied only by :write.
    j/k movement        l / Enter open directory or file       h parent directory
    a create entry (new line; end with / for a directory)      d delete selected line/entry
    r rename filename (Insert at end; Ctrl-U clears)          R refresh from disk
    . toggle hidden files                                     C prefill :DirectoryCopy <dest>
    q / Esc close directory buffer
  :write applies create/rename/move/delete changes transactionally; destructive
  deletions ask for y/n confirmation (:w! applies without asking). Pending edits
  are preserved on validation/apply errors; :e! or :Directory! discards pending
  edits. Navigation away from unsaved directory edits is refused with E37.
  :DirectoryCopy <dest> copies the selected entry without overwriting. Paths
  cannot escape the directory or traverse unsafe symlinks.

Native UI, messages and notifications
-------------------------------------
  :  command popup with suggestions (Tab/Shift-Tab completion, long input scrolls)
  / ?  search popup with live count; incremental preview; Esc restores prior state
  Notifications stack by level (info/success/warn/error), expire after a
  configurable duration; errors persist until Esc dismisses them or history is
  cleared. Full text is retained even if a notification is visually truncated.
  :messages        open full wrapped history in a scrollable centered panel
  :messages clear  clear history, visible notifications and status row
  History is bounded (500 entries), preserves multiline text, coalesces repeated
  identical messages and evicts older non-error entries before errors.
  Customize with config.ui() (keyhints, cmdline, search, notifications, popup,
  terminal). See docs/UI.md.

Statusline
----------
  Default segmented layout: mode block, filename/path, modified/read-only,
  directory/terminal context, search count and selection (center), filetype,
  line:col, progress %, encoding and line ending (right). Adapts to narrow
  terminals. Customize in Rust config: config.statusline().separator(...)
  .accent(...).muted(...).disable('path').order(&[...]).add_custom(...).
  Components, sections, conditions, icons, separators and colors are supported.

Terminal and shell
------------------
  Ctrl-\\ / :terminal [command]  toggle/open centered 75% floating terminal panel
  Ctrl-\\ globally               works from every editor mode; intercepted in
                                 Terminal mode before forwarding to the shell
  Ctrl-\\ in panel               hide panel (process stays alive)
  Ctrl-\\ again                   reopen same instance/process; restarts if exited
  :TerminalClose                  close floating terminal and terminate process
  :!command                       run a shell command and show output (async)
  :sh                             start an interactive shell, return when it exits

Options
-------
  :set  :setlocal  :setglobal
  Boolean: :set number  :set nonumber  :set invnumber  :set number!
  Value:   :set tabstop=4  :set shiftwidth=4  :set noexpandtab
  Query:   :set number?
  Options: number relativenumber ignorecase smartcase hlsearch wrapscan wrap
           tabstop shiftwidth expandtab autoindent scrolloff showmode ruler
           syntax foldenable showmatch keyhint
  Defaults: number relativenumber ignorecase smartcase hlsearch wrapscan wrap
            expandtab autoindent showmode ruler syntax foldenable showmatch
            keyhint on; tabstop/shiftwidth 4; scrolloff 3.

Mappings
--------
  :map :nmap :imap :vmap :xmap :cmap :tmap   :noremap variants
  :unmap :mapclear
  Notation: <Esc> <CR> <Space> <Tab> <BS> <C-x> <S-x> <A-x> <Leader>
  Leader defaults to Space. Keymap hints and :map use the live registry,
  including mappings registered by extensions.

Configuration and extensions (Rust only)
----------------------------------------
  :LugideConfigInit     create a starter Rust configuration project
  :LugideMigrateConfig  convert legacy config.toml (TOML is no longer read)
  :LugideRebuild        rebuild and apply Rust configuration and extensions
  Project: $XDG_CONFIG_HOME/lugide/config/{Cargo.toml,src/main.rs}
  SDK:     $XDG_CONFIG_HOME/lugide/sdk/lugide-config-sdk (managed)
  Extensions workspace: $XDG_CONFIG_HOME/lugide/extensions
  Users override small pieces only; built-in defaults stay in the application.
  See docs/CONFIGURATION.md, docs/KEYBINDINGS.md and docs/EXTENSIONS.md.

Press Enter, q or Esc to close this help.
";
