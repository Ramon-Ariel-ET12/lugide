# Native UI System

Lugide ships a native terminal UI layer inspired by the component and layout
models of Noice.nvim and Nui.nvim. Everything is implemented in Rust; there is
no Lua runtime, Neovim dependency, or copied plugin API. All default behavior
works without configuration; the Rust configuration project is an override
layer.

## Shared primitives and Card structure

All floating surfaces use `crates/lugide-tui/src/ui.rs`:

- **Reusable Card** with three regions:
  - **Header**: the title is embedded into the top border
    (`╭─ Title ─────╮`), not an unrelated row.
  - **Body**: bordered, padded content area supporting wrapping, scrolling,
    clipping, and multiline content.
  - **Footer**: optional distinct row separated by a rule (`├───┤`), used for
    contextual hints, shortcuts, and status. Components without a footer or
    title still render safely.
- Every independently rendered panel (`Card`) has a visible border by default
  (`border = "rounded"`, colored border; a border is never disabled unless the
  user explicitly configures `border("none")` for that surface).
- Focus follows the actual active input surface each frame: focused cards use
  bold configured border/title colors; the default border color is bright
  `lightcyan` (visible on dark terminal themes); unfocused panels use a visible
  plain gray (or configured inactive) border and title — never `DIM`-only or
  dark-teal/faded styling that can disappear depending on the terminal.
  Unfocused borders remain visible, so adjacent and temporarily unfocused panels
  are still clearly bounded and distinguishable. Borders remain intact across
  resize and narrow layouts, and padding/body geometry accounts for border
  dimensions.
- **Editor split panes** reserve a one-cell row/column between adjacent windows
  and render box-drawing border separators (`│`, `─`, and tee/cross junctions).
  Segments touching the active editor window use bold bright border styling;
  segments between inactive panes stay visible in subdued gray. Separator gaps
  are included in window layout, cursor/view sizing, wrapping, and resize
  calculations so content never overwrites pane boundaries.
- Placement and collision management:
  - `LayoutManager` reserves the single global statusline row at the absolute
    bottom and computes the usable editor area above it.
  - Top-anchored transient surfaces (command line, search, completions, and
    notifications) are placed in the top region. Legacy `bottom`/`center`
    position values are accepted for snapshot compatibility and map to top
    placement.
  - Notifications avoid collisions with top prompts and centered modals, shifting
    downward deterministically when needed. Reserved rectangles are recomputed
    each frame, so closed surfaces release their space and resize simply
    recalculates everything.
  - Which-Key docks full-width immediately above the global statusline. Modal
    finder/overlay/terminal panels are clamped to the usable viewport and never
    overwrite the statusline.

## Default components

- **Command line**: top-anchored bordered popup with integrated title, input
  cursor, horizontal scrolling, and command completion (`Tab`/`Shift-Tab`,
  first token). `Enter` runs the command; `Esc` cancels. Disabling the popup
  with `config.ui().cmdline().enabled(false)` falls back to a top-anchored
  inline prompt, never an obsolete bottom row.
- **Search**: top-anchored popup for `/` and `?` with live match count,
  incremental preview/highlights, horizontal input scrolling, cancellation
  restoration, and the same footer/body structure. Disabling falls back to a
  top inline prompt.
- **Notifications**: one notification renderer only (the obsolete bottom-row
  status renderer is removed). Info, success, warning, and error cards use
  severity icons/titles in the header and wrapped message text in the body.
  Default placement is top-right; compact width follows content and is capped
  at **45% of the available viewport width** (`max_width_percent = 45`, with
  `width` as an absolute column cap). Long and multiline text wraps naturally;
  only when it cannot physically fit the viewport is explicit
  `+N more lines (see :messages)` text shown. Default vertical spacing between
  cards is compact (`spacing = 0`). Non-error notifications expire after 4 s;
  errors persist until dismissed with `Esc` or history is cleared. Full text is
  always retained in bounded history.
- **Messages**: `:messages` opens the history in a centered Card (`j`/`k`,
  arrows, `PageUp`/`PageDown`, `g`/`G`, `q`/`Esc`). Long lines wrap. `:messages
  clear` clears both visible notifications and history. Every notification is
  recorded (500-entry bound, coalescing, errors evicted last).
- **Fuzzy finder**: large centered floating Card occupying 88% x 85% of the
  usable viewport by default, with a two-column layout (left: search input and
  results; right: preview). The preview is its own visible bordered sub-Card;
  its left border separates the two columns, and it uses subdued unfocused
  border styling while the outer Finder Card owns focus. File, directory,
  buffer, recent, live grep, git-file, and command sources are supported. File
  previews show bounded syntax highlighting; grep previews focus the matching
  line with surrounding context and highlight the selected occurrence.
  `PageUp`/`PageDown` scroll the preview. Narrow terminals collapse to a single
  results column without breaking and retain safe outer borders.
- **Popups and lists**: keymap/messages pagers, confirmation dialogs, finder
  lists, completion lists, and selection rows use the shared Card and palette.
- **Key hints (Which-Key)**: full-width bottom Card above the global
  statusline, transparent by default (foreground only, no filled background)
  with a visible border that is focused bold/colored, or visible unfocused gray
  when a prompt/terminal owns focus. Discovers live effective registry mappings
  (built-in, config, runtime, extension, with provenance tracked by the
  `MappingEngine`) and native editor bindings across Normal/Visual/Insert/
  Cmdline/Terminal/operator-pending contexts. The root catalogue after rewinding
  to empty lists all applicable root keys for the current mode — Leader, native
  prefix groups such as `Ctrl-W`, `g`, `z`, `d`/`c`/`y`, standalone native
  bindings such as `v`, and user/config/runtime/extension mappings — merged
  without duplicates. The root view is display-only: the next key dismisses it
  and dispatches normally. Never dismisses on an inactivity timer. Backspace
  rewinds the last pending mapping or native prefix layer without forwarding
  the key to the editor or terminal; normal Backspace works again once no
  prefix is active.
- **Floating terminal**: centered Card using **80% x 80%** of the available
  viewport (excluding the global statusline and bottom reservations), with
  minimum dimensions and safe clamping. It has a header and footer but no
  internal statusline; the one global statusline follows the terminal context.
  Exit code 0 and nonzero exits both close and clean up the panel, restore
  previous editor focus, and allow reopening a fresh shell.
- **Statusline**: exactly one global statusline renders at the bottom of the
  viewport. Editor splits and floating panels never embed duplicate statuslines.

## Rust customization

All builders are available through `config.ui()`:

```rust
config.ui()
    .keyhints()
    .transparent(true)
    .border("rounded")
    .border_color("lightcyan")
    .key_color("yellow")
    .desc_color("reset")
    .group_color("magenta")
    .max_height(16);

config.ui()
    .cmdline()
    .enabled(true)
    .position("top")
    .width_percent(80)
    .min_width(24)
    .max_width(120)
    .border("rounded")
    .show_completion(true)
    .completion_rows(6);

config.ui()
    .search()
    .enabled(true)
    .position("top")
    .border("rounded")
    .show_count(true)
    .incremental(true);

config.ui()
    .notifications()
    .enabled(true)
    .position("top_right")
    .max_visible(5)
    .duration_ms(4000)
    .error_duration_ms(8000)
    .persist_errors(true)
    .dismiss_on_escape(true)
    .spacing(0)
    .width(120)
    .max_width_percent(45)
    .border("rounded");

config.ui()
    .finder()
    .width_percent(88)
    .height_percent(85)
    .min_width(40)
    .min_height(10)
    .preview(true)
    .preview_width_percent(60)
    .border("rounded");

config.ui()
    .popup()
    .border("rounded")
    .selection_colors("black", "blue");

config.ui()
    .terminal()
    .width_percent(80)
    .height_percent(80)
    .min_width(32)
    .min_height(8)
    .border("rounded");
```

Backgrounds are `None` (transparent/default terminal theme) unless set with
builder methods such as `.background("#11131e")`; the floating terminal
defaults to a subtle dark surface and can be made transparent with
`.terminal().transparent()`. Colors accept ANSI names or `#rrggbb` (true color
host support required for RGB). Invalid borders, positions, colors,
percentages, dimensions, or durations are rejected during SDK validation and
snapshot loading.

Older snapshots that omit `ui` or newer fields load complete defaults.
`:LugideRebuild` replaces the active UI configuration atomically; failed builds
keep the previous configuration.

## Deliberate limits

- No Lua/Vimscript expressions, animation framework, arbitrary filter/route
  rules, or user-defined component trees (the typed builders above cover the
  shipped components).
- No mouse interaction for notifications/popups; dismissal is keyboard based.
- No LSP/diagnostic symbol providers or fabricated Git metadata in the finder.
- Preview highlighting parses a bounded snapshot (128 KiB read / 400 lines
  default) and skips syntax above 512 KiB; the full file remains available in
  the editor.
