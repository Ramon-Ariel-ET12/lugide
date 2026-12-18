# Keymap Verification Matrix

Notation: `<Leader>` defaults to Space; `<C-x>` = Ctrl+x; `<CR>` = Enter.
This matrix covers default mappings, native prefix discovery, the keymap hint
panel, native UI interactions, mapping audit rules, and context-sensitive
directory/terminal mappings. Scripted checks are in `scripts/tmux_qa.sh`
(isolated tmux server `lugide-qa-e2e`). Unit/integration tests are under
`cargo test --workspace`.

## Default mappings (Normal unless noted)

| Mode | Key sequence | Expected behavior | Observed / verification method | Result |
|---|---|---|---|---|
| Normal | `<Leader>ff` | File fuzzy finder (`:FindFiles`) | `finder_files`; description in hints is "Find files with fuzzy finder" | PASS |
| Normal | `<Leader>fb` | Buffer fuzzy finder (`:FindBuffers`) | `finder_buffers`; switched to `scratch.txt` | PASS |
| Normal | `<Leader>fr` | Recent-files fuzzy finder (`:FindRecent`) | `finder_recent`; opened `recent_target.txt` | PASS |
| Normal | `<Leader>fd` | Directory fuzzy finder (`:FindDirectories`) | `finder_directories`; opened `nested/deep [dir]` | PASS |
| Normal | `<Leader>e` | Open editable directory buffer (`:Directory`) | `directory_open_hidden_default`, `directory_*` | PASS |
| Normal | `<Leader>w` | Save current buffer (`:w`) | `leader_save`; file written | PASS |
| Normal | `<Leader>m` | Open message history overlay (`:Messages`) | `messages_history_and_clear` | PASS |
| Normal, Insert, Visual, Cmdline, Terminal | `<C-\>` / `Ctrl-\` | Global floating terminal toggle; Terminal intercepts before shell forwarding | `terminal_toggle_*_mode`, `terminal_toggle_intercepts_shortcut`, app `global_terminal_shortcut_intercepts_all_modes_before_terminal_forwarding` | PASS |
| Normal | `:nnoremap <Space>f :q<CR>` | Conflict detection warns on prefix shadowing | `mapping_conflict_warning`; `Mapping conflict:` notice; mapping removed with `:nunmap` | PASS |

### Mapping audit (removed redundant/unrequested entries)

| Requirement | Verification | Result |
|---|---|---|
| No standalone `Find File` command/mapping/Which-Key entry | `crates/lugide-ex` `findfile_alias_is_removed_while_fuzzy_finder_remains` (`FindFile`/`findfile` become `Unknown`, `FindFiles` works); app `mapping_audit_removes_redundant_entries_and_keeps_fuzzy_finder` | PASS |
| Requested native fuzzy finder preserved | `finder_*`, `:FindFiles`/`<Leader>ff`, completion tests | PASS |
| No leader mapping duplicating native window management | No `<Leader>q`/`c`/`o`/`s`/`v`; native `Ctrl-w s/v/c/q/o/...` verified in `keyhints_native_ctrl_w`, `splits_and_ctrl_w_close` | PASS |
| No duplicate same-mode LHS, duplicate leader actions, or duplicate descriptions | App mapping audit test checks all default mappings | PASS |

## Which-key panel and global prefix discovery

| Mode | Key sequence | Expected behavior | Observed / verification method | Result |
|---|---|---|---|---|
| Normal | `<Leader>` pending | Full-width bottom transparent panel from live registry; persists >1s; Esc cancels | `leader_keyhints_bottom_panel_persistent`; 140-col border, 1.9s total idle persistence, Esc clears; TUI transparent-bg test | PASS |
| Normal | `<Leader>f` pending | Nested fuzzy-finder group; continuing executes | `leader_keyhints_bottom_panel_persistent`; `+find`, nested descriptions, `<Space>ff` opens finder after pause | PASS |
| Normal | `<Leader>` resize | Panel reflows to new terminal width | `keyhint_resize_layout`; 140 -> 90 -> 140 border widths verified; TUI 20/40/80/120 tests | PASS |
| Normal | `<C-w>` pending | Native window-management continuations from core state, no custom mapping needed | `keyhints_native_ctrl_w`; `w p h j k l c q o s v + - > < =`; `Ctrl-w s` opens a real split | PASS |
| Normal | `g` pending | Native `g` continuations | `keyhints_native_g`; `g/J/j/k`; persists >1s; Esc cancels | PASS |
| Normal | `z` pending | Native viewport/fold continuations | `keyhints_native_z`, TUI/default fold list; `z t b a o c R M j k` | PASS |
| Normal | `d` (operator pending) | Motion/text-object continuations | `keyhints_native_operator_pending`; `dd`, motions, `i`/`a`; Esc cancels | PASS |
| Normal | `di` (text object) | Text-object continuations | Core/App native hint tests (`native_prefix_hints_cover_window_g_z_operator_text_objects_and_modes`) | PASS |
| Normal | `"`, `f`/`F`/`t`/`T`, `r`, `q`, `@` | Parameter-taking native prefixes show compact continuation hints (`a-z`, `<char>`, etc.) | Core native prefix test; panel clears on following key/Esc | PASS |
| Visual | `g` pending | Visual-mode native continuation | `keyhints_native_visual_prefix`; Esc clears, Normal restored | PASS |
| Insert | `<C-r>` pending | Register-selection continuations | App/Core native hint tests | PASS |
| Insert | `.rs` mapping `j` prefix (`jk` -> Esc) | Config mapping prefix hints in Insert mode and completion | `config_insert_mapping_hint_dispatch`; `INSERT · prefix j`, `k` returns Normal | PASS |
| Cmdline | `.rs` mapping `z` prefix (`zz`) | Cmdline mapping prefixes appear in live hints | App `which_key_discovers_native_and_registered_prefixes_in_every_mode` | PASS |
| Terminal | `.rs` mapping `z` prefix (`zx`) | Terminal registry mapping prefixes appear in hints | App `which_key_discovers_native_and_registered_prefixes_in_every_mode` | PASS |
| Normal | ordinary standalone `h` | No panel because there is no valid continuation | `keyhints_standalone_hidden`; Core/App tests | PASS |
| Normal | panel visuals | Transparent background (foreground only, no opaque fill) | `keyhints_transparent_background` (no background SGR); TUI cell background `Reset` checks | PASS |
| Normal | `Esc` / `Ctrl-C` cancel | Cancels pending prefix without forwarding | Input `escape_cancels_pending_prefix_without_forwarding`; app/tmux Esc checks | PASS |
| Normal | exact mapping also a prefix | Exact mapping wins deterministically; no timeout guess | Input `pending_prefix_never_expires_and_exact_mapping_wins_deterministically`; 60s simulated pause test | PASS |
| Normal | `Leader` + `f` then `Backspace` | Rewinds to Leader hints; repeated Backspace shows complete root catalogue (Leader, Ctrl-W, g, z, d/c/y, v and native groups); normal Backspace outside prefix preserved; no text edit | `keyhints_backspace_rewind_and_root`; input `backspace_rewinds_pending_prefixes_and_preserves_normal_backspace`; core/app root catalogue tests | PASS |
| Root catalogue | Backspace to root then `Ctrl-W` / `g` / `v` / `d` | Root catalogue is display-only: native dispatch still works (`Ctrl-W` window hints, `g` hints, `v` enters Visual, `d` enters operator-pending) and Backspace returns to complete root | `which_key_root_native_dispatch_and_backspace`; core/app discovery tests | PASS |
| Root catalogue | runtime `:nnoremap <C-k> ...` / `:nunmap` | New root mapping appears live in root view and disappears after unmap | `which_key_root_dynamic_runtime_sync`; core `root_catalogue_consumes_all_registered_layers_and_removes_them_live` (builtin/config/runtime/extension provenance) | PASS |
| Normal/Insert/Visual/Cmdline/Terminal | `Backspace` during mapping prefix | Rewinds one level without forwarding/inserting/deleting PTY/editor text; stale cross-mode prefix never forwards Backspace | Input `backspace_rewinds_pending_mappings_in_every_mode_and_never_forwards_keys`, `stale_mode_backspace_is_rewound_not_forwarded`; `keyhints_insert_backspace_no_edit`; app handle_key root fix | PASS |
| Native prefixes | `d` `i` then `Backspace` ×2 | Rewinds `di` -> `d` -> complete root without editing; count-only prefixes rewind | `keyhints_native_backspace_rewind`; app/core native rewind tests | PASS |
| Dynamic sync | `:nnoremap`, `:nunmap`; leader config change; mode changes; extension reload | Added mappings appear live, removed mappings disappear, pending prefixes clear on invalidation/mode change; leader change reparses builtins/config; ownership tracked explicitly by registry provenance | `keyhints_dynamic_mapping_sync`, `which_key_root_dynamic_runtime_sync`; app mutation/leader/mode-root tests; input origin test | PASS |
| Normal | extension/config mapping | Appears in live hints/root catalogue and executes; extension cleanup preserves builtin/config/runtime | `extension_and_config_mappings_feed_nested_live_keyhints`, `config_mapping_hint_dispatch`; core root catalogue provenance test | PASS |
| Any | `:map` / `:unmap` / `:mapclear` | Hints/root catalogue reflect live registry immediately | `mapping_conflict_warning`; app registry tests | PASS |

## Normal motions, viewport, and editing

| Mode | Key sequence | Expected behavior | Observed / verification method | Result |
|---|---|---|---|---|
| Normal | `h` `j` `k` `l`, arrows | Logical/wrapped movement | `wrapping_j_and_ctrl_du`; regression | PASS |
| Normal | `gj` / `gk` | Visual display rows | `wrap_nav` unit tests / same path as wrapped j/k | PASS |
| Normal | `<C-d>` / `<C-u>`, PageUp/PageDown | Half/page by visual rows | `wrapping_j_and_ctrl_du`, `wrapping_resize` | PASS |
| Normal | `gg` / `G`, `0` `^` `$`, `w` `b` `e`, `f`/`t`/`;`/`,` | Motions | Regression/manual | PASS |
| Normal | `/` `?` `n` `N` `*` `#` | Search and repeat | Search popup tests, `statusline_updates`, core tests | PASS |
| Normal | `i` `I` `a` `A` `o` `O` `R` | Insert/Replace with smart indent | `smart_indent_*`, `directory_create`, `macros_*` | PASS |
| Normal | `x` `X` `r{char}` `s` `S` `R` `d` `c` `y` | Character/line edits, operators, text objects | Existing editing tests; native operator hints | PASS |
| Normal | `u` / `<C-r>` / `.` / `p` `P` `Y` `gJ` `g<C-j>` | Undo/redo/repeat/put/join | `substitute_undo_redo`, feature tests | PASS |
| Normal/Visual | `H` `J` `K` `L`, Shift+arrows | Configurable jump movement (`jumpstep=5`); folds skipped; Visual extends selection; Insert uppercase unaffected; raw CSI Shift+arrows decoded | `shift_jump_and_scrolloff_margins`; core `shift_hjkl_and_shift_arrows_jump_with_config_folds_visual_and_safe_insert_text`; TUI decode tests | PASS |
| Normal/Visual | `M`, `gH` `gM` `gL` | Conventional screen middle/top/bottom preserved | Core native prefix tests, jump tests | PASS |
| Normal | `"a`..`"z`, `"A`..`"Z`, `"0`, `"_`, `""` | Registers | Existing register behavior | PASS |
| Normal | `"+yy`, `"+p`, `"+P` | Clipboard: async copy, paste/unsupported error | `clipboard_plus_copy_paste_headless`; OSC 52 emitted, paste unsupported error shown in notifications/history | PASS |
| Visual | `v` `V` `<C-v>`, `o`/`O`, operators, `:` | Visual modes/selection/operators | `statusline_updates` (`VISUAL`, `1L`), core tests | PASS |

## Macros, multicursor, folding

| Mode | Key sequence | Expected behavior | Observed / verification method | Result |
|---|---|---|---|---|
| Normal | `q{reg}` / `q` / `@{reg}` / `N@{reg}` / `@@` | Record/stop/replay/count/repeat | `macros_record_play_repeat_undo`, `macros_record_playback_count_repeat_recursion_and_undo_group` | PASS |
| Normal | recursive `@b` inside `b`, invalid register | E223 rejection, E354/E748; no hang | Core macro tests | PASS |
| Normal | `<C-n>` / `<C-p>` / `i` typing / `u` | Multicursor select/remove/replace/undo | `multicursor_ctrl_n_ctrl_p_replace_undo` | PASS |
| Normal | `za` `zo` `zc` `zR` `zM` `zj` `zk` | Fold toggle/open/close/all/jump; placeholder `▸ [folded: N lines]` + summary | `fold_commands_zc_zo_zM_zR_zj_zk`, `fold_toggle_hide_reveal`, TUI fold rendering test | PASS |
| Normal | close fold, PageDown/PageUp, resize, focus/edit/undo/redo | Fold remains collapsed; scroll never mutates state; hidden lines never rendered; ranges remap across edits/undo | `fold_state_scroll_resize_stability`; core `folding_state_stays_collapsed_across_scroll_resize_focus_edits_and_undo_redo`; TUI fold test | PASS |

## Directory buffers

| Mode | Key sequence | Expected behavior | Observed / verification method | Result |
|---|---|---|---|---|
| Dir Normal | `j` / `k`, `h`, `l` / `Enter` | Navigate, parent, enter/open | `directory_navigation_l_h`, `directory_open_file_enter` | PASS |
| Dir Normal | `a` + text + Esc + `:w` | Create file entry | `directory_create` | PASS |
| Dir Normal | `a` + `name/` + Esc + `:w` | Create directory entry | `directory_create_dir` | PASS |
| Dir Normal | edit line name/path + `:w` | Rename/move including cross-directory | `directory_rename`, `directory_move`, core extra test | PASS |
| Dir Normal | `d` + `:w` + `n` / `y` | Stage delete; y/n confirmation popup | `directory_delete_confirm_n_y`; confirm dialog unit test | PASS |
| Dir Normal | `C` + destination + Enter | Copy via `:DirectoryCopy` | `directory_copy` | PASS |
| Dir Normal | `R`, `.`, `r`, `q`/`Esc` | Refresh, hidden toggle, rename insert, close | `directory_refresh`, `directory_hidden_toggle`, core rename, `directory_close_esc` | PASS |
| Dir Normal | metadata columns / narrow fallback | Icon, name, size, permissions, mtime; read-only columns | `directory_columns`; TUI `directory_buffer_renders_metadata_columns_and_narrow_fallback` | PASS |
| Dir Normal | Which-Key while explorer focused | Root catalogue shows explorer mappings (`h l a d r C R . q`), not source-buffer `d`/Visual mappings; switching buffers updates context | `which_key_explorer_context`; app `which_key_is_contextual_registry_driven_and_redundant_leader_panel_is_gone` | PASS |
| Dir Normal | unsaved guard + `:e!`, collisions/invalid/permission failures | E37 guard; discard; errors preserve pending edits | `directory_discard_and_guard`; FS tests; core extra test | PASS |

## Native UI: finder, prompts, notifications, messages

| Mode | Key sequence | Expected behavior | Observed / verification method | Result |
|---|---|---|---|---|
| Finder | Text, Left/Right/Home/End/Backspace/Delete/Ctrl-W/Ctrl-U, Up/Down/Tab/Ctrl-P/N, PageUp/PageDown, Enter, Esc | Live filter, cursor editing, selection, preview scroll, open, cancel | All `finder_*`; `finder_two_column_preview_and_scroll`; TUI two-column preview test | PASS |
| Finder | `:FindGrep` `:FindGitFiles` `:FindCommands` | Live grep with search-pattern options, invalid-regex diagnostic, path/line/snippet display, context/occurrence preview, horizontal match scroll, open-at-location; git files; commands prefill | `finder_live_grep_preview_and_open_at`, `finder_grep_invalid_regex_error`, `finder_grep_long_line_match_preview`, `finder_commands_source`; finder TUI/core tests | PASS |
| Finder | all sources | Single authoritative path formatting: workspace-relative, `~/`, or absolute; each path displayed once; metadata separate | Finder crate path/provider tests; finder tmux suite | PASS |
| Finder | query change while running | Stale results hidden and Enter gated; obsolete query cancels; session limit enforced | Finder `grep_pattern_options_snippets_errors_limit_and_preview_focus`, existing query-driven cancellation tests | PASS |
| Command | `:` opens popup, type `mes`, `Tab`, `Esc` | Popup title/prefix/cursor, completion suggestions, Tab completion, horizontal scroll, resize reflow | `command_popup_completion_and_resize`; TUI `command_and_search_prompts_use_shared_popup_layer_with_completion_and_feedback` | PASS |
| Command | `.rs` disabled cmdline/search popup | Falls back to top-anchored inline prompt (never a bottom row) | TUI disabled-popup assertions; `command_and_search_prompts_use_shared_popup_layer_with_completion_and_feedback` | PASS |
| Search | `/` / `?`, typing, count, Enter, Esc | Popup with live query/count, incremental preview/highlights, Enter commits from origin, Esc restores prior cursor/pattern/suppression | `search_popup_feedback_cancel`, core `cmdline_completion_and_incremental_search_preview`, TUI prompt test | PASS |
| Search | `config.ui().search().incremental(false)` | No cursor movement until Enter | Core incremental test | PASS |
| Notifications | `:notacommand` | ERROR notification stacked visibly; Esc dismisses; full text remains in `:messages` | `notifications_error_dismiss_and_history`; TUI notifications level/stack test; core notification test | PASS |
| Notifications | `:notacommandwithaverylongnameprefixTAILEND`, resize, prompt open | Long text wraps within 45% width cap, compact spacing, avoids top prompt collision, never uses legacy row, recalculates on resize | `notifications_width_wrap_collision_and_resize`, TUI notifications test | PASS |
| Layout | Splits / overlay / prompts | Exactly one global statusline at absolute bottom; Cards have integrated title border, body, separated footer; focused bold colored vs visible plain gray unfocused styling | `single_global_statusline_in_splits`, `card_header_body_footer_and_global_statusline`; TUI Card/frame/layout tests | PASS |
| Borders | Default cards across all panels + focus changes | Keyhints, command/search, notifications, finder + separately bordered preview sub-panel, confirm, overlay, and terminal all render visible lightcyan/gray colored borders; focused bold vs unfocused visible non-DIM, resizing/narrow layout safe; custom Rust border overrides stay scoped | `default_panel_borders_and_focus_distinction` (tmux colored SGR + resize); TUI `default_panels_have_visible_borders_and_focus_states_update`; `config_ui_customization` | PASS |
| Borders | Editor splits (`:vs`, `:sp`) | One-cell separator gaps render visible box-drawing vertical/horizontal borders with junctions; active-adjacent segments bold bright lightcyan, inactive segments visible gray; focus change (`Ctrl-W j`) updates styling; narrow resize safe | `editor_split_panes_visible_borders_and_focus` (tmux); TUI `split_panes_render_visible_focus_aware_separators_and_survive_resize` | PASS |
| Notifications | config override | Position/border/background/color/max_visible/durations/max width honored (top region; legacy bottom maps top) | TUI notifications test; `config_ui_customization` | PASS |
| Messages | `:messages`, `j/k/PgUp/PgDn/g/G`, `q`/Esc; `:messages clear` | Wrapped scrollable history; long/multiline messages accessible; clear empties history and visible notifications; no legacy status row | `messages_history_and_clear`; TUI overlay wrap test; core long-message test | PASS |
| Confirm | `:w` on staged directory delete, `:s/.../c` | Shared centered confirm dialog; y/n/q keys work | `directory_delete_confirm_n_y`; TUI overlay/confirm shared-config test | PASS |
| Normal/Command | `<Leader>?` / `:Keymaps` | Redundant manual keybinding panel removed completely; `:Keymaps` is unknown; Which-Key remains single discovery UI | `leader_question_panel_removed`; app `which_key_is_contextual_registry_driven_and_redundant_leader_panel_is_gone` | PASS |
| Config | `.rs` UI overrides after `:LugideRebuild` | Keyhint single border, top double-border cmdline without completion, search without count, top-left notifications with 1.5s expiry, 50% double-border terminal | `config_ui_customization`, `config_terminal_geometry_override` | PASS |

| Interactions | `Esc` pending native/mapping/operator/macro/root surfaces | Cancels complete pending state without mapping errors or stale Which-Key; root view Esc does not leak; next key fresh | `esc_cancels_pending_prefixes_cleanly`; core `escape_cancels_all_pending_native_sequences_without_errors_or_stale_state`; input/app tests | PASS |
| Notifications | floating terminal open/hide/close, nonzero exit | Normal transitions silent (no toast/history noise); nonzero exit still warns; real errors remain visible | `terminal_transition_notifications_silent`, `terminal_float_exit_nonzero_closes`; core `terminal_ui_transitions_are_logged_without_user_toasts_but_failures_warn` | PASS |
| Scrolling | 40 `j` moves, scroll back, resize, folds, wrap, splits | `scrolloff=5`/`sidescrolloff=2` keep rendered-row context; short/narrow viewports clamp; per-window behavior | `shift_jump_and_scrolloff_margins`; core `scrolloff_and_sidescrolloff_keep_comfortable_context_across_moves_folds_wrap_resize_and_splits` | PASS |

## Windows, buffers, terminal

| Mode | Key sequence | Expected behavior | Observed / verification method | Result |
|---|---|---|---|---|
| Normal | `<C-w>` then `w p h j k l c q o s v + - > < = x` | Native window management, geometry-based focus selection, swap slot | `keyhints_native_ctrl_w`, `splits_and_ctrl_w_close`, `spatial_window_navigation_geometry`; core spatial tests | PASS |
| Command | `:sp` / `:vs` / `:only` / `:close` | Split/focus/only/close | `splits_and_ctrl_w_close`; 2/3 windows verified | PASS |
| Command | `:bnext` / `:bprevious` | Cycle buffers | `buffers_bnext_bprevious` | PASS |
| Normal/Insert/Visual/Operator/Cmdline | `Ctrl-\` | Open terminal in one toggle, hide back to Normal, no leftover modal state | `terminal_toggle_insert_mode`, `terminal_toggle_visual_mode`, `terminal_toggle_operator_pending_mode`, `terminal_toggle_cmdline_mode`; core mode test | PASS |
| Terminal | `Ctrl-\` | Intercepted before PTY input; hides panel; process preserved; reopen same instance | `terminal_toggle_intercepts_shortcut` (no byte reached `cat`), `terminal_float_hide_from_terminal_mode`, `terminal_float_same_process` | PASS |
| Terminal | Shell I/O and resize | Real PTY I/O; geometry follows resize 140x40 -> 90x25 -> 140x40 | `terminal_float_shell_io`, `terminal_float_resize_geometry` (`27 110` / `15 70` / `27 110`) | PASS |
| Terminal | Default panel geometry | 80% width/height of usable viewport, centered, clamped; Card chrome/footer excluded from PTY; no internal statusline | `terminal_float_open_normal` (112x31 at x=14,y=4 on 140x40); TUI geometry test including card body size, 20x10 clamp and 8x4 floor | PASS |
| Terminal | Process exit code 0 / nonzero + reopen | Both statuses close and clean up panel/buffer/PTY, restore Normal editor focus; reopen creates fresh PID | `terminal_float_exit_zero_closes`, `terminal_float_exit_nonzero_closes`, `terminal_float_reopen_after_exit`; core focus/exit tests | PASS |
| Terminal | Hide vs close | Hide preserves running process/state; `:TerminalClose` terminates hidden/running instance separately | `terminal_float_hide_from_terminal_mode`, `terminal_float_reopen_preserves_state`, `terminal_float_same_process`, `terminal_float_close_separate` | PASS |
| Command | `:TerminalClose`, `:terminal [cmd]` | Close separate from hide; command terminal opens floating Card | `terminal_float_close_separate`, `terminal_ex_command_floating` | PASS |
| Config | `config.ui().terminal()` override | Percent/dimensions/border applied; setup 50% gives 70x19 double-border panel and 15x68 PTY body | `config_terminal_geometry_override`; TUI config geometry test | PASS |
| Config | `config.ui().keyhints().transparent(false).background(...)` | Explicit background/border overrides apply; default remains transparent | TUI keyhint config/transparency assertions; `config_ui_customization` border override | PASS |

## Resize, startup, files, exit

| Mode | Key sequence | Expected behavior | Observed / verification method | Result |
|---|---|---|---|---|
| Startup | — | Default UI/options without config; no config files created | `startup_defaults_no_config`, `options_defaults` | PASS |
| Files | space/Unicode names | Open/display correctly | `unicode_and_space_filenames` | PASS |
| Terminal UI | resize 140x40 -> 90x25/60x20 -> restore | Redraw, cursor visible, statusline/popups/keyhints adapt | `wrapping_resize`, `statusline_narrow_resize`, `keyhint_resize_layout`, `command_popup_completion_and_resize` | PASS |
| Startup/exit | `:qa!` | Clean exit (status 0, pane closed) | `clean_exit_qa` | PASS |
