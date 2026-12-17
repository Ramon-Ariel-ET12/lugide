pub(crate) const HELP_TEXT: &str = "\
Lugide Help
===========

Lugide is a Rust-native modal text editor inspired by Neovim's documented behavior.
A fresh installation is already configured: syntax highlighting, Tree-sitter
folding, a statusline, a native fuzzy finder, editable directory buffers,
macros, clipboard registers, notifications, wrapping-aware movement, and
which-key hints work without any user configuration file.

Modes
-----
  Normal      Esc from Insert/Visual/Command-line (Terminal: Ctrl-\\ Ctrl-N)
  Insert      i I a A o O, s S, c<motion>, R (Replace)
  Visual      v (char), V (line), Ctrl-V (block)
  Command     :  (Ex commands), / ? (search), or :!cmd (shell command)
  Terminal    :terminal (Ctrl-\\ Ctrl-N returns to Normal)

Default leader and mappings (leader = Space; override in Rust config)
--------------------------------------------------------------------
  <Leader>ff  Find files           <Leader>fb  Find open buffers
  <Leader>fr  Find recent files    <Leader>fd  Find directories
  <Leader>e   Open directory buffer (current file's directory or cwd)
  <Leader>?   Show available keymaps
  <Leader>w   Save file            <Leader>q   Quit window
  <Leader>m   Message history
  Press Space and pause to see which-key hints for all real mappings.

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
  :Directory [path] / :Oil [path] opens a directory buffer; :edit directory works too.
  Directory buffer text is one entry per line (directories end with /); edits are
  staged in the buffer and applied only by :write.
    j/k movement        l / Enter open directory or file       h parent directory
    a create entry (opens a new line in Insert mode)          d stage deletion
    r edit filename (Insert at end; Ctrl-U clears)            R refresh from disk
    . toggle hidden files                                     C prefill :DirectoryCopy <dest>
    q / Esc close directory buffer
  :write applies create/rename/move/delete changes transactionally; destructive
  deletions ask for y/n confirmation (:w! applies without asking). :DirectoryCopy
  <dest> copies the selected entry without overwriting. Paths cannot escape the
  directory or traverse unsafe symlinks.

Messages and notifications
--------------------------
  :messages        open in-memory message history (errors, warnings, info)
  :messages clear  clear history
  History is bounded (500 entries), coalesces repeated identical messages and
  evicts older non-error entries before errors.

Terminal and shell
------------------
  :terminal [command]   open an interactive PTY terminal in a split
  :!command             run a shell command and show output (async)
  :sh                   start an interactive shell, return when it exits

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
