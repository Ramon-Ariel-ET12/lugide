# Keymap Verification Matrix

Notation: `<Leader>` defaults to Space; `<C-x>` = Ctrl+x; `<CR>` = Enter.
This matrix covers every new default mapping, important existing mappings,
leader prefixes/hints, conflict handling, and context-sensitive directory
mappings. Scripted checks are in `scripts/tmux_qa.sh` (isolated tmux server
`lugide-qa-e2e`). Unit/integration tests are under `cargo test --workspace`.

## Default leader mappings (Normal)

| Mode | Key sequence | Expected behavior | Observed / verification method | Result |
|---|---|---|---|---|
| Normal | `<Leader>ff` | Open file fuzzy finder; Enter opens selected file | `finder_files`; `finder_target` opened, hidden file excluded | PASS |
| Normal | `<Leader>fb` | Open buffer fuzzy finder; Enter switches buffer | `finder_buffers`; switched to `scratch.txt` | PASS |
| Normal | `<Leader>fr` | Open recent-files finder; Enter opens file | `finder_recent`; opened `recent_target.txt` | PASS |
| Normal | `<Leader>fd` | Open directories finder; Enter opens directory buffer | `finder_directories`; opened `nested/deep [dir]` | PASS |
| Normal | `<Leader>e` | Open directory buffer for current file's directory | `directory_open_hidden_default`, `directory_*` | PASS |
| Normal | `<Leader>?` | Show all active keymaps with descriptions | `keymaps_overlay`; `Keymaps`, `<Space>ff`, `Find files` shown | PASS |
| Normal | `<Leader>w` | Save current buffer | `leader_save`; file written with edited content | PASS |
| Normal | `<Leader>q` | Close current window; quit if last | `splits_and_leader_q`; window count reduced | PASS |
| Normal | `<Leader>m` | Open message history overlay | `messages_history_and_clear` | PASS |
| Normal | `<C-\>` | Toggle centered floating terminal panel | `terminal_float_open_normal`, `terminal_float_same_process` | PASS |
| Normal | `<Leader>` pending | Full-width bottom panel from live registry; persists through idle; Esc cancels | `leader_keyhints_bottom_panel_persistent`; panel remained >1.4s, full 140-col width; `? e f m q w` and descriptions | PASS |
| Normal | `<Leader>f` pending | Nested full-width group for finders; persists; continuing executes | `leader_keyhints_bottom_panel_persistent`; `+find` then finder entries; `<Leader>ff` opened finder after pause | PASS |
| Normal | `<Leader>` resize | Panel reflows to full new terminal width | `keyhint_resize_layout`; 140 -> 90 -> 140 border widths verified; TUI width tests 20/40/80/120 | PASS |
| Normal | `<Leader>?` cancel | Overlay closes cleanly | `keymaps_overlay` sends Esc; returns to NORMAL | PASS |
| Normal | `.rs` mapping `<Space>z` | Config/extension mappings appear in live hints and execute | `config_mapping_hint_dispatch`; app unit tests for extension/config nested descriptions | PASS |
| Normal | `:nnoremap <Space>f :q<CR>` | Conflict detection warns on prefix shadowing | `mapping_conflict_warning`; `Mapping conflict:` notice; mapping removed with `:nunmap` | PASS |

## Normal motions and viewport

| Mode | Key sequence | Expected behavior | Observed / verification method | Result |
|---|---|---|---|---|
| Normal | `h` `j` `k` `l`, arrows | Character/logical or wrapped visual-row movement | `wrapping_j_and_ctrl_du`; existing motion regression | PASS |
| Normal | `gj` / `gk` | Move by visual display rows | `wrap_nav` unit tests; same visual movement path as wrapped j/k | PASS |
| Normal | `j` / `k` on wrapped line | Move within wrapped visual rows preserving screen column | `wrapping_j_and_ctrl_du`; statusline cursor stayed `plain ... 1:<col>` and returned `1:1` | PASS |
| Normal | `<C-d>` / `<C-u>` | Half viewport movement by visual rows | `wrapping_j_and_ctrl_du`; moved down/up within long wrapped line | PASS |
| Normal | `PageDown` / `PageUp` | Page by visual rows when wrap is on | `normal::page_move` calls visual movement; manual/unit wrapping coverage | PASS |
| Normal | `gg` / `G` | First/last line (count targets line) | `fold_toggle_hide_reveal`, `directory_create`, `wrapping_*` | PASS |
| Normal | `0` `^` `$`, `w` `b` `e`, `f`/`t`/`;`/`,` | Standard motions and repeats | Existing modal regression/manual | PASS |
| Normal | `zz` / `zt` / `zb` | Center/top/bottom viewport | Manual regression; `normal.rs` pending-Z handler | PASS |
| Normal | `H` `M` `L` | Viewport top/middle/bottom | Existing motion regression | PASS |
| Normal | `/pattern` `?pattern` `n` `N` `*` `#` | Search and repeat with default hlsearch/smartcase | Existing search tests + manual regression | PASS |
| Normal | `]` / `}` paragraph | Previous/next paragraph | Existing motion regression | PASS |

## Editing, registers, clipboard, undo

| Mode | Key sequence | Expected behavior | Observed / verification method | Result |
|---|---|---|---|---|
| Normal | `i` `I` `a` `A` `o` `O` | Enter Insert/open lines with smart indent | `directory_create`, `macros_*`, `smart_indent_adds_a_level_and_dedents_closing_brace` | PASS |
| Normal | `u` / `<C-r>` | Undo/redo; session/group semantics | `substitute_undo_redo`, `macros_record_play_repeat_undo`, `multicursor_*` | PASS |
| Normal | `x` `X` `r{char}` `s` `S` `R` | Character/line edits and Replace | Existing editing tests/manual | PASS |
| Normal | `d` `c` `y` + motion, `dd` `cc` `yy`, text objects | Operators and text objects | Existing editing/motion tests/manual | PASS |
| Normal | `p` / `P`, `Y`, `J`, `gJ`, `.` | Put, yank-to-EOL, join, repeat | Existing editing tests/manual | PASS |
| Normal | `"a`..`"z`, `"A`..`"Z`, `"0`, `" _`, `""` | Named/append/last/black-hole/unnamed registers | Existing register behavior/manual | PASS |
| Normal | `"+yy`, `"+p`, `"+P` | System clipboard register: async copy, paste/unsupported error | `clipboard_plus_copy_paste_headless`; OSC 52 copy emitted, paste reported unsupported, buffer intact | PASS |
| Visual | `v` `V` `<C-v>` | Character/line/block visual modes | Existing visual regression/manual | PASS |
| Visual | `d` `x` `c` `y` `p` `r` `~` | Visual operators/case toggle | Existing visual regression; `clipboard` core test covers visual `"+p` action path | PASS |
| Visual | `:` | Prefill `'<,'>` range | Existing substitute range tests | PASS |
| Insert | Printable, Enter, Tab, BS, Del | Text entry with expandtab/autoindent defaults | `smart_indent_*`, `directory_*`, `macros_*` | PASS |
| Insert | `Ctrl-U`, `Ctrl-W`, `Ctrl-R{reg}` | Line/word deletion, insert register | `directory_rename` uses `A` + `Ctrl-U`; existing insert regression | PASS |
| Insert | closing `}`/`)`/`]` on whitespace line | Dedent one indentation level | `smart_indent_adds_a_level_and_dedents_closing_brace` | PASS |
| Insert/Replace | Esc, `Ctrl-[`, `Ctrl-C` | Return Normal | `macros_*`, `multicursor_*`, `directory_create` | PASS |
| Replace | `R` + typing/BS | Overwrite and restore | Existing replace regression/manual | PASS |

## Macros

| Mode | Key sequence | Expected behavior | Observed / verification method | Result |
|---|---|---|---|---|
| Normal | `q{reg}` / `q` | Start/stop recording; `RECORDING @a` visible | `macros_record_play_repeat_undo`; `recorded feedback` core test | PASS |
| Normal | `@{reg}` | Replay through normal pipeline | `macros_record_play_repeat_undo`; file content `XXline one` | PASS |
| Normal | `N@{reg}` (`2@a`) | Replay N times | `macros_record_play_repeat_undo`; `XXXXline one` | PASS |
| Normal | `@@` | Repeat last macro | `macros_record_play_repeat_undo`; `XXXline one` | PASS |
| Normal | `u` after playback | Whole playback as one undo group | `macros_record_play_repeat_undo`; restored `XXline one` | PASS |
| Normal | recursive `@b` from inside `b` | Rejected with E223, no hang | `macros_record_playback_count_repeat_recursion_and_undo_group` | PASS |
| Normal | invalid register `q1` / unknown `@z` | E354 / E748 error, no panic | Core macro test / manual | PASS |

## Multicursor

| Mode | Key sequence | Expected behavior | Observed / verification method | Result |
|---|---|---|---|---|
| Normal | `<C-n>` once | Select first/next word occurrence; report cursor count | `multicursor_ctrl_n_ctrl_p_replace_undo`; `2 cursors` after second | PASS |
| Normal | `<C-n>` again | Add next occurrence | `multicursor_ctrl_n_ctrl_p_replace_undo` | PASS |
| Normal | `<C-p>` | Remove last cursor; clears when one left | `multicursor_ctrl_n_ctrl_p_replace_undo`; `1 cursor` then Escape clears | PASS |
| Normal/Insert | `i` + typing `REP` | Replace all selected occurrences / insert at every cursor | `multicursor_ctrl_n_ctrl_p_replace_undo`; `REP bar REP` (multi-char cursor bug fixed) | PASS |
| Insert | Backspace/Delete | Simultaneous delete at all cursors | `multicursor_delete` implementation + unit coverage in core model | PASS |
| Normal | `u` | One undo group restores all cursors' edit | `multicursor_ctrl_n_ctrl_p_replace_undo`, core features test | PASS |
| Normal | unrelated motion/Esc | Clear multicursor predictably | `handle_multicursor_normal_key`; core multicursor test | PASS |

## Folding

| Mode | Key sequence | Expected behavior | Observed / verification method | Result |
|---|---|---|---|---|
| Normal | `za` | Toggle fold at cursor; placeholder shows hidden count | `fold_toggle_hide_reveal`; `... N lines folded ...` | PASS |
| Normal | `zo` / `zc` | Open / close fold at cursor | `fold_commands_zc_zo_zM_zR_zj_zk` | PASS |
| Normal | `zR` / `zM` | Open all / close all folds | `fold_commands_zc_zo_zM_zR_zj_zk` | PASS |
| Normal | `zj` / `zk` | Jump next/previous fold start | `fold_commands_zc_zo_zM_zR_zj_zk` | PASS |
| Normal | `j`/`k` with closed fold | Skip hidden folded lines | Core `syntax_highlighting_detection_and_folding_navigation` | PASS |

## Directory buffer context mappings (Normal)

| Mode | Key sequence | Expected behavior | Observed / verification method | Result |
|---|---|---|---|---|
| Dir Normal | `j` / `k` | Move through entries | `directory_navigation_l_h`, `directory_rename`, etc. | PASS |
| Dir Normal | `h` | Go to parent directory, preserving hidden toggle | `directory_navigation_l_h`; returned to root listing | PASS |
| Dir Normal | `l` | Enter selected directory | `directory_navigation_l_h`; entered `src/` | PASS |
| Dir Normal | `Enter` | Open selected file or directory | `directory_open_file_enter`; opened `notes.md` | PASS |
| Dir Normal | `a` + text + Esc + `:w` | Create file entry | `directory_create`; `created_by_dir.txt` created empty | PASS |
| Dir Normal | `a` + `name/` + Esc + `:w` | Create directory entry | `directory_create_dir`; `created_dir_qa/` directory created | PASS |
| Dir Normal | `A` + Ctrl-U + name + Esc + `:w` | Rename/edit line into rename | `directory_rename`; `a_rename.txt` -> `a_renamed.txt` preserving content | PASS |
| Dir Normal | line edit destination `nested/deep/c_moved.txt` + `:w` | Move entry | `directory_move`; file moved preserving content | PASS |
| Dir Normal | `d` + `:w` + `n` / `y` | Stage delete; confirm n cancels, y deletes | `directory_delete_confirm_n_y` | PASS |
| Dir Normal | `C` + dest + Enter | Copy selected entry via `:DirectoryCopy` | `directory_copy`; `copied_dest.txt` created preserving content | PASS |
| Dir Normal | `R` | Refresh listing picking external changes | `directory_refresh`; `external_refresh.txt` appeared | PASS |
| Dir Normal | `.` | Toggle hidden entries | `directory_open_hidden_default`, `directory_hidden_toggle` | PASS |
| Dir Normal | `r` + Ctrl-U + name + Esc + `:w` | Enter Insert at end of filename to rename | Core directory test `directory_buffer_navigation_...` renames `copied.txt` via `r` + Ctrl-U + `:w` | PASS |
| Dir Normal | `q` / `Esc` | Close directory buffer | `directory_close_esc`, `directory_explicit_path_and_q_close` | PASS |
| Dir Normal | `:Directory [path]` / `:Oil` | Open directory buffer | `directory_explicit_path_and_q_close`; `Directory nested` | PASS |
| Dir Normal | `:w` no changes | Formatting-only edits discarded, buffer clean | Core directory apply path; write_directory_buffer no-op reload | PASS |
| Dir Normal | edit line / metadata view | Columns show icon, size, permissions, mtime; text stays editable | `directory_columns`; TUI directory render test; metadata never editable | PASS |
| Dir Normal | modified buffer + `l`/`h`/`e!` | Unsaved edits guarded with E37; `:e!` discards and reloads | `directory_discard_and_guard`; core extra directory test (collision/invalid preserved) | PASS |
| Dir Normal | `:DirectoryCopy` collision/readonly failures | Collision/permission/invalid path errors preserve pending edits | `lugide-fs` tests (collision, invalid, readonly, rollback); core extra test | PASS |

## Finder, command-line, notifications

| Mode | Key sequence | Expected behavior | Observed / verification method | Result |
|---|---|---|---|---|
| Finder | Text typing | Live fuzzy filter with match highlighting | All `finder_*` checks; TUI finder popup render test | PASS |
| Finder | `Up`/`Down`, `Tab`, `Ctrl-P`/`Ctrl-N` | Move selection with wrap-around | `FinderUi::move_selection`; finder UI render test | PASS |
| Finder | `Enter` | Open file/buffer/directory | `finder_files`, `finder_buffers`, `finder_recent`, `finder_directories` | PASS |
| Finder | `Backspace`, `Ctrl-U`, `Esc`, `Ctrl-C` | Edit/clear/cancel; Drop cancels worker | `finder_tests` cancellation; manual | PASS |
| Command | `:messages` / `:messages clear` | Show bounded history / clear to No messages | `messages_history_and_clear`; message history core tests | PASS |
| Command | `:Keymaps` / `:whichkey` / `<Leader>?` | Show live mapping list with descriptions | `keymaps_overlay`, `keymaps_overlay` script | PASS |
| Overlay | `j`/`k`, PgUp/PgDn, `g`/`G`, `q`/Esc/Enter | Scroll and close pager/help/messages | `messages_history_and_clear` (`G`, Esc), `keymaps_overlay`; `cmdline` overlay handling | PASS |
| Command | `:FindFiles` `:FindBuffers` `:FindRecent` `:FindDirectories` | Open finder sources directly | Leader mappings expand to these Ex commands in `finder_*` checks | PASS |
| Command | `:set`, `:set opt?`, `:set opt=value`, `:set noopt` | Query/change runtime options | `options_defaults`, `options_runtime_set`, `:set nosyntax` in syntax check | PASS |
| Command | `:LugideConfigInit` | Create starter Rust config project + SDK isolated | `config_init_starter` | PASS |
| Command | `:LugideRebuild` | Compile/apply Rust config transactionally, write snapshot | `config_rebuild`; custom statusline + nested `.rs` mapping verified | PASS |
| Command | `:terminal [cmd]` / `:TerminalClose` | Open floating command terminal / close separately | `terminal_ex_command_floating`, `terminal_float_close_separate` | PASS |

## Windows, buffers, terminal

| Mode | Key sequence | Expected behavior | Observed / verification method | Result |
|---|---|---|---|---|
| Normal | `<C-w>` then `w`/`p` | Next/previous window | Manual regression after splits | PASS |
| Normal | `<C-w>` then `h` `j` `k` `l` | Directional focus | Manual regression | PASS |
| Normal | `<C-w>` then `c`/`q` | Close window | Manual regression | PASS |
| Normal | `<C-w>` then `s`/`v` | Split horizontal/vertical | Manual regression; `:sp`/`:vs` scripted | PASS |
| Normal | `<C-w>` then `+ - > < =` | Resize / equalize | Manual regression | PASS |
| Command | `:sp` / `:vs` / `:only` / `:close` / `<Leader>q` | Split/focus/only/close | `splits_and_leader_q`; 2/3 windows and reduction verified | PASS |
| Command | `:bnext` / `:bprevious` | Cycle buffers | `buffers_bnext_bprevious` | PASS |
| Command | `:s/pattern/repl/`, `:set` etc. | Substitute + undo/redo regression | `substitute_undo_redo` | PASS |
| Terminal | `<C-\>` | Hide floating panel while keeping shell process alive | `terminal_float_hide_from_terminal_mode`; output preserved on reopen | PASS |
| Terminal | `<C-\>` repeated / after exit | Reopen same instance/process; restart predictably after exit | `terminal_float_same_process` (same shell pid, no duplicate children), `terminal_float_exit_restart` (new pid after exit+reopen) | PASS |
| Terminal | Shell input/output/resize | Real PTY I/O; geometry recalculated on resize | `terminal_float_shell_io`; `terminal_float_resize_geometry` (stty 24x96 <-> 13x61); `terminal_float_open_normal` centered panel | PASS |
| Terminal Normal | `:TerminalClose` | Close floating terminal and terminate process separately from hide | `terminal_float_close_separate`, `terminal_ex_command_floating` | PASS |

## Resize, files, startup and exit

| Mode | Key sequence | Expected behavior | Observed / verification method | Result |
|---|---|---|---|---|
| Startup | — | Default UI/options without config; no config files created | `startup_defaults_no_config`, `options_defaults` | PASS |
| Files | space/Unicode filenames | Open/display correctly | `unicode_and_space_filenames` | PASS |
| Terminal UI | resize 140x40 -> 90x25 -> 140x40 | Redraw, keep editor alive/cursor visible | `wrapping_resize` | PASS |
| Startup/exit | `:qa!` | Clean exit (status 0, pane closed) | `clean_exit_qa` | PASS |
