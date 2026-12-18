# Native UI System

Lugide ships with a consistent native UI layer inspired by the component and
layout models of Noice.nvim and Nui.nvim. It is implemented entirely in Rust;
there is no Lua runtime, Neovim dependency, or copied plugin API. All defaults
are active without a configuration file; the Rust configuration project is an
override layer.

## Shared primitives

Every prompt, popup, notification, pager, list, key-hint panel, and the floating
terminal uses the same primitives in `crates/lugide-tui/src/ui.rs`:

- placement (`center`, `top`, `bottom`, `top_left`, `top_right`, `bottom_left`,
  `bottom_right`);
- proportional width with minimum/maximum bounds and safe clamping on narrow
  terminals;
- reusable borders (`rounded`, `single`, `double`, `none`), embedded titles and
  footers, padding, background or transparent surfaces, and foreground accents;
- wrapped text rendering, horizontally scrolling input lines, highlighted list
  rows, and a shared palette derived from configuration.

## Default components

- **Command line**: `:` opens a popup-style command input with title, `:`
  prefix, cursor, and matching command suggestions. `Tab`/`Shift-Tab` cycle
  completions in the first token. Long input scrolls horizontally; the popup
  reflows on resize. `Enter` runs the command, `Esc` cancels.
- **Search**: `/` and `?` open the search popup showing the query, live match
  count, and inline match preview/highlights while typing (`incremental`
  default on). `Enter` commits the search; `Esc` restores the prior cursor,
  pattern, and highlight state. `n`/`N` and the statusline search component
  remain unchanged.
- **Notifications**: info, success, warning, and error notifications stack in a
  configured corner (default top-right) with wrapped text and repeated-message
  counts. Default durations are 4 seconds for non-errors; errors persist until
  dismissed with `Esc` or a history clear. `max_visible`, position, width,
  spacing, colors, border, background, durations, persistence, and Escape
  dismissal are configurable. Visual truncation beyond 8 wrapped lines shows a
  `+N more lines (see :messages)` notice; full text always stays in history.
- **Messages**: `:messages` opens the history in a centered scrollable panel
  (`j`/`k`, arrows, `PageUp`/`PageDown`, `g`/`G`, `q`/`Esc`). Long lines wrap
  instead of being clipped. `:messages clear` clears both visible notifications
  and history. Every notification is also recorded in the bounded message
  history (500 entries; consecutive duplicates coalesce; errors are evicted
  last).
- **Popups and lists**: the fuzzy finder, keymap/messages pagers, confirmation
  dialogs (`y`/`n` directory deletes and substitute confirmation), and command
  completion all use the shared frame/list primitives.
- **Key hints**: the full-width bottom panel is transparent by default
  (foreground only, no filled background), discovers native and registered
  prefixes in every supported mode, and never expires by inactivity timeout.
- **Floating terminal**: centered floating panel using the shared border/title
  primitives with 75% default width/height, minimum dimensions, and live resize
  recalculation.

## Rust customization

All builders are available through `config.ui()`:

```rust
config.ui()
    .keyhints()
    .transparent(true)
    .border("rounded")
    .border_color("cyan")
    .key_color("yellow")
    .desc_color("reset")
    .group_color("magenta")
    .max_height(16);

config.ui()
    .cmdline()
    .enabled(true)
    .position("bottom")
    .width_percent(80)
    .min_width(24)
    .max_width(120)
    .border("rounded")
    .show_completion(true)
    .completion_rows(6);

config.ui()
    .search()
    .enabled(true)
    .position("bottom")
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
    .spacing(1)
    .width(44)
    .border("rounded");

config.ui()
    .popup()
    .border("rounded")
    .selection_colors("black", "blue");

config.ui()
    .terminal()
    .width_percent(75)
    .height_percent(75)
    .min_width(32)
    .min_height(8)
    .border("rounded");
```

Backgrounds are `None` (transparent/default terminal theme) unless set with
builder methods such as `.background("#11131e")`; the floating terminal
defaults to a subtle dark surface and can be made transparent with
`.terminal().transparent()`. Colors accept ANSI color names or `#rrggbb` (true
color host support required for RGB). Invalid borders, positions, colors,
percentages, dimensions, or durations are rejected during SDK validation and
snapshot loading.

Older snapshots that omit `ui` load the complete defaults. `:LugideRebuild`
replaces the active UI configuration atomically; failed builds keep the
previous configuration.

## Deliberate limits

- No Lua/Vimscript expressions, animation framework, arbitrary filter/route
  rules, or user-defined component trees (the typed builders above cover the
  shipped components).
- No mouse interaction for notifications/popups; dismissal is keyboard based.
- No LSP or Git components are fabricated; statusline/UI only show real state.
