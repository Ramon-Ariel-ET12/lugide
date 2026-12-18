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
  <Leader>w   Save file
  <Leader>m   Message history
  Ctrl-\\      Toggle floating terminal globally (Normal, Insert, Visual,
              operator-pending, Command-line and Terminal modes)
  No standalone Find File alias or redundant <Leader>q window mapping exists.
  Key hints: any valid incomplete prefix opens a transparent full-width panel
  above the statusline: live effective registry entries (native descriptors,
  builtins, config/runtime/extension mappings) filtered by the active typed
  context (mode, buffer type/filetype/buffer id, focused editor/explorer/
  finder/overlay/floating terminal). It stays visible until the mapping
  resolves, Esc cancels, or the prefix is abandoned; there is no inactivity
  timeout.
  Backspace rewinds the last pending key (repeatedly down to the complete
  mode-specific root catalogue: Leader, native groups/standalone entries such
  as v, and registered user/config/runtime/extension mappings) without editing
  text or affecting the terminal; normal Backspace resumes when no prefix is
  active. The root view is display-only: Esc dismisses it as the topmost
  cancelable surface (consumed without leaking to Insert/Visual), while any
  other next key still dispatches normally (e.g. Ctrl-W, g, d, v). Ordinary
  standalone keys with no continuation show no panel. Exact mappings dispatch
  immediately and take precedence over longer prefixes.

Normal-mode motions
-------------------
  h j k l  arrows      0 ^ $        gg G       M / gH gM gL
  H / J / K / L        jump left/down/up/right by jumpstep (default 5)
  Shift+arrows         same jump movement; Visual extends the selection
  w W b B e E          f F t T ; ,  { }
  j/k move across wrapped visual lines when wrap is on; gj/gk force visual rows.
  j/k and jump movement skip closed folds. Scrolloff (default 5 lines) and
  sidescrolloff (default 2 columns) keep context around the cursor.
  Ctrl-D / Ctrl-U move half a viewport in visual rows; zz/zt/zb move viewport.
  Prefix counts work: 3j, 2w, 4x, 2dd. Uppercase letters typed in Insert mode
  remain literal text (never intercepted as navigation).

Operators, editing and registers
--------------------------------
  d c y + motion or doubled (dd cc yy), plus x X s S p P r R u Ctrl-R .
  Join lines: gJ (no space) or g<C-j> (with space); J is jump down.
  Text objects: iw aw i\" a\" i' a' i( a( (also i) a) ib ab)
  Visual: d c y x p r<char> ~ (delete/change/yank/put/replace)
  Registers: \"a-\"z named, \"A-\"Z append, \"0 yank, \"_ black hole,
             \"+ and \"* system clipboard (native provider or OSC 52 copy)
  Undo/redo groups one Normal command, one Insert session, or one macro playback.

Macros
------
  q{register}  start recording in Normal mode (statusline shows RECORDING)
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
  Closed folds render \"▸ [folded: N lines]\" plus a header summary. Scrolling,
  resizing, focus changes, edits, and undo/redo preserve fold state; fold ranges
  remap with line shifts and are validated against syntax folds.
  Esc cancels any pending mapping, native prefix/operator, count, macro,
  register, search, finder, overlay, confirm, or Which-Key surface cleanly
  without mapping errors; Backspace rewinds one prefix key at a time.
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
  :FindGrep :FindGitFiles :FindCommands  (two-column preview finder)
  In the finder: type to filter, Left/Right/Home/End edit, Up/Down/Tab move,
  PageUp/PageDown scroll preview, Enter opens at target, Esc cancels.
  Grep preview focuses the match with context and highlights the occurrence.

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
  :  top-anchored command popup with suggestions (Tab/Shift-Tab, long input scrolls)
  / ?  top-anchored search popup with live count; incremental preview; Esc restores
  Notifications are compact Cards (severity icon/title + wrapped body) capped
  at 45% of viewport width in the top region with compact spacing; errors
  persist until Esc dismisses them or history is cleared. Full text is retained.
  The legacy bottom-row notification area is gone; one global statusline stays.
  :messages        open full wrapped history in a scrollable centered Card
  :messages clear  clear history and visible notifications
  History is bounded (500 entries), preserves multiline text, coalesces repeated
  identical messages and evicts older non-error entries before errors.
  Floating Cards share a visible rounded border by default (bright lightcyan
  focus/default border color), integrated title in the top border, padded body,
  separated footer, bold colored focused styling, and a visible plain gray
  unfocused border that remains distinguishable. The Finder preview is its own
  bordered sub-panel; editor split panes reserve gaps rendered as box-drawing
  borders with bold bright active-adjacent segments and visible gray inactive
  segments. The single global statusline stays at the absolute bottom.
  Customize with config.ui() (keyhints, cmdline, search, notifications, popup,
  terminal, finder). See docs/UI.md.

Statusline
----------
  Exactly one global statusline at the absolute bottom of the viewport (never
  duplicated in splits or floating panels). Segmented layout: mode block,
  filename/path, modified/read-only, directory/terminal context, search count
  and selection (center), filetype, line:col, progress %, encoding and line
  ending (right). Adapts to narrow terminals. Customize in Rust config:
  config.statusline().separator(...)
  .accent(...).muted(...).disable('path').order(&[...]).add_custom(...).
  Components, sections, conditions, icons, separators and colors are supported.

Terminal and shell
------------------
  Ctrl-\\ / :terminal [command]  toggle/open centered 80% floating terminal Card
  Ctrl-\\ globally               works from every editor mode; intercepted in
                                 Terminal mode before forwarding to the shell
  Ctrl-\\ in panel               hide panel (process stays alive; focus restored)
  Ctrl-\\ again                   reopen same instance/process
  process exit (0/nonzero)       panel closes and cleans up; focus restores;
                                 next Ctrl-\\ starts a fresh shell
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
           tabstop shiftwidth expandtab autoindent scrolloff sidescrolloff
           jumpstep showmode ruler syntax foldenable showmatch keyhint
  Defaults: number relativenumber ignorecase smartcase hlsearch wrapscan wrap
            expandtab autoindent showmode ruler syntax foldenable showmatch
            keyhint on; tabstop/shiftwidth 4; scrolloff 5; sidescrolloff 2;
            jumpstep 5.

Mappings
--------
  :map :nmap :imap :vmap :xmap :cmap :tmap   :noremap variants
  :unmap :mapclear
  Notation: <Esc> <CR> <Space> <Tab> <BS> <C-x> <S-x> <A-x> <Leader>
  Leader defaults to Space. Keymap hints and :map use the live registry,
  including native descriptors, context-filtered mappings, and mappings
  registered by extensions. The old <Leader>? / :Keymaps overlay is removed;
  Which-Key is the single mapping discovery UI.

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
