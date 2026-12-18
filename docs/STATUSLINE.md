# Statusline

Lugide ships with a lualine-inspired segmented statusline enabled by default,
built natively in Rust and driven by real editor state. No configuration is
required.

## Default layout

Lugide renders exactly one global one-row statusline at the absolute bottom of
the editor viewport (above nothing; floating cards and split windows never
render their own duplicate statuslines). It follows the active editor/terminal
context and macro recording indicator, with three sections:

- **Left**: colored mode block, filename, relevant parent path, `[+]` when
  modified, `[RO]` when the backing file is read-only, and context badges for
  directory buffers (`[dir]` plus selected-entry metadata) and terminal
  buffers (`[Terminal]`, `[Terminal SCROLL]`, `[Terminal exited]`).
- **Center**: active search pattern with match count (for example
  `/beta [2]`, hidden after `:nohlsearch` or when no search is active) and
  selection/multicursor information (`VISUAL 2L`, `3 cursors`).
- **Right**: filetype/language, `line:column`, file progress percentage,
  `UTF-8`, and line ending (`LF`/`CRLF`).

Components are separated by ` │ ` by default and use ANSI colors from the
active terminal palette; the mode block has a distinct color per mode. Values
that Lugide does not have (Git status, LSP diagnostics, IDE state) are never
fabricated. Statuslines update only when the editor redraws (keys, events,
resize), not by polling.

Narrow terminals are handled by dropping lower-priority components first
(path, line ending, encoding, progress, context columns) so mode, filename,
filetype and cursor position stay readable; if even a single component is too
wide it is clipped safely. The statusline row is reserved by the layout manager
so prompts, notifications, Which-Key, and floating terminals never overwrite it.

## Rust configuration customization

Statusline settings live in the same native Rust configuration project (`:LugideConfigInit`,
`:LugideRebuild`) and are stored in the versioned snapshot. The SDK exposes
`config.statusline()`:

```rust
use lugide_config_sdk::prelude::*;

fn configure(config: &mut ConfigBuilder) -> Result<(), ConfigError> {
    config.statusline()
        .separator(" | ")
        .section_gap("  ")
        .accent("#ff8800")
        .muted("gray")
        .mode_colors(true)
        .inactive_dim(true)
        // Enable/disable built-in components.
        .disable("path")
        .disable("encoding")
        .enable("progress")
        // Reorder components (unlisted components keep their relative order).
        .order(&["mode", "filename", "filetype", "position", "progress"])
        // Replace/define a component, including section, icon and conditions.
        .component(
            StatuslineComponent::new("filetype")
                .section(StatuslineSection::Right)
                .icon("λ"),
        )
        // Custom literal component (built natively, no scripting/Lua).
        .add_custom("work", "WORK", StatuslineSection::Right);
    Ok(())
}
```

`StatuslineBuilder` API:

- `enabled(bool)`
- `separator(text)`, `section_gap(text)`
- `accent(color)`, `muted(color)`, `mode_colors(bool)`, `inactive_dim(bool)`
- `component(StatuslineComponent)`, `remove_component(id)`
- `disable(id)`, `enable(id)`
- `order(&[id, ...])`
- `add_custom(id, text, section)`

`StatuslineComponent` supports `new(id)`, `enabled(bool)`,
`section(StatuslineSection::{Left,Center,Right})`, `icon(text)`,
`condition(StatuslineCondition)`, and `custom_text(text)`.

Built-in component ids: `mode`, `filename`, `path`, `modified`, `readonly`,
`directory`, `terminal`, `search`, `selection`, `filetype`, `position`,
`progress`, `encoding`, `line_ending`. A component id that is not built in must
provide `custom_text` and is rendered as a literal custom component.

Conditions (`StatuslineCondition`, all set conditions must hold):

- `mode(Mode)` (repeatable) — restrict to modes such as Normal or Insert.
- `buffer_kind("file" | "unnamed" | "directory" | "terminal")`.
- `only_if_modified()`, `only_if_readonly()`.
- `only_if_search_active()`, `only_if_selection()`.

Colors accept ANSI names (`reset`, `black`, `red`, `green`, `yellow`, `blue`,
`magenta`, `cyan`, `gray`, `darkgray`, `lightred`..`lightcyan`, `white`) or
`#rrggbb` (24-bit terminals).

The built-in defaults remain in the application; the project only overrides
components/settings you change. `:set ruler`, `:set noruler` etc. do not remove
the statusline; use `config.statusline().enabled(false)` or component
overrides to customize it.

## Limitations

- No Git, LSP, or diagnostic segments because Lugide does not implement those
  systems.
- No Lua/Vimscript expressions or arbitrary user-defined callback components;
  custom components are typed Rust configuration values with static text and
  conditions.
- Icons are single-cell/narrow Unicode glyphs; there is no automatic Nerd Font
  fallback detection.
