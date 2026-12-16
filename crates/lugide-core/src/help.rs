pub(crate) const HELP_TEXT: &str = "\
Lugide Help
===========

Lugide is a Rust-native modal text editor inspired by Neovim's documented behavior.

Modes
-----
  Normal      Esc from Insert/Visual/Command-line (Terminal: Ctrl-\\ Ctrl-N)
  Insert      i I a A o O, s S, c<motion>, R (Replace)
  Visual      v (char), V (line), Ctrl-V (block)
  Command     :  (Ex commands), / ? (search), or :!cmd (shell command)
  Terminal    :terminal (Ctrl-\\ Ctrl-N returns to Normal)

Normal-mode motions
-------------------
  h j k l  arrows      0 ^ $        gg G       H M L
  w W b B e E          f F t T ; ,  { }
  Ctrl-D / Ctrl-U      zz (center cursor line)
  Prefix counts work: 3j, 2w, 4x, 2dd.

Operators and text objects
--------------------------
  d c y + motion or doubled (dd cc yy), plus x X s S p P J r R u Ctrl-R .
  Text objects: iw aw i\" a\" i' a' i( a( (also i) a) ib ab)
  Visual: d c y x p r<char> ~ (delete/change/yank/put/replace)
  Registers: \"a-\"z named, \"A-\"Z append, \"0 yank, \"_ black hole

Search and substitution
-----------------------
  /pattern  ?pattern   n N   * #   :nohlsearch
  :s/pattern/replacement/flags   :%s/pattern/replacement/g
  Flags: g (all occurrences), i (ignore case), c (confirm y/n/a/q)
  Search options: ignorecase smartcase hlsearch wrapscan

Files, buffers and windows
--------------------------
  :edit[!] [file]  :write[!] [file]  :wq  :x  :quit[!]  :qall[!]
  :split [file]  :vsplit [file]  :close  :only  :resize [+N|-N]
  :bnext  :bprevious  :buffer {N|name}  :pwd  :cd [dir]
  Ctrl-W then: h j k l w (focus) c (close) o (only) s v (split) + - > < =

Options
-------
  :set  :setlocal  :setglobal
  Boolean: :set number  :set nonumber  :set invnumber  :set number!
  Value:   :set tabstop=4  :set shiftwidth=4  :set expandtab
  Query:   :set number?
  Options: number relativenumber ignorecase smartcase hlsearch wrapscan
           wrap tabstop shiftwidth expandtab autoindent scrolloff showmode ruler

Mappings
--------
  :map :nmap :imap :vmap :xmap :cmap :tmap   :noremap variants
  :unmap :mapclear
  Notation: <Esc> <CR> <Space> <Tab> <BS> <C-x> <S-x> <A-x> <Leader>
  Leader defaults to \\ (configurable in the Rust configuration project).

Terminal and shell
------------------
  :terminal [command]   open an interactive PTY terminal in a split
  :!command             run a shell command and show output (async)
  :sh                   start an interactive shell, return when it exits

Configuration and extensions (Rust only)
----------------------------------------
  :LugideConfigInit     create a starter Rust configuration project
  :LugideMigrateConfig  convert legacy config.toml (TOML is no longer read)
  :LugideRebuild        rebuild and apply Rust configuration and extensions
  Project: $XDG_CONFIG_HOME/lugide/config/{Cargo.toml,src/main.rs}
  SDK:     $XDG_CONFIG_HOME/lugide/sdk/lugide-config-sdk (managed)
  Extensions workspace: $XDG_CONFIG_HOME/lugide/extensions
  Persistent options/mappings are written in Rust using lugide_config_sdk;
  runtime :set/:map change only the current session.
  See docs/CONFIGURATION.md and docs/EXTENSIONS.md.

Press Enter, q or Esc to close this help.
";
