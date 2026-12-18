# Tree-sitter languages and folding

Lugide embeds Tree-sitter and bundles grammars so highlighting and folding work
without plugins, configuration, runtime downloads, or runtime compilation.

## Bundled languages

Rust, JavaScript, TypeScript, TSX, Python, C, C++, Go, JSON, TOML, Markdown,
Bash/Shell, HTML, CSS, and YAML.

Detection uses the file extension, well-known filenames (for example
`Cargo.toml`), shebang lines, and a conservative content fallback. Unknown
files use Plain Text (no highlighting/folds).

## Highlighting

Each document keeps one Tree-sitter `Tree` and highlight query. Edits update the
tree incrementally (`Tree::edit` + reparse) instead of reparsing from scratch.
Grammar queries are supplemented by a lightweight AST fallback classifier for
robustness when a grammar query omits a construct. Spans are UTF-8 boundary
safe, sorted, and cached; rendering only reads cached line spans.

The `syntax` option (default `true`) controls rendering. Documents larger than
2 MiB skip syntax state to keep editing responsive; they remain fully editable
as plain text. `:set syntax` / `:set nosyntax` toggles highlighting.

Highlight groups map to terminal styles: keywords, functions, types, strings,
numbers, comments, constants, variables, operators, punctuation, properties,
tags, attributes, escapes, and errors.

## Syntax folding

Folds come from multiline syntax nodes and comments/blocks (functions, classes,
if/loop blocks, tables, sections, markup elements, and similar containers).
`foldenable` is on by default.

| Key | Action |
|---|---|
| `za` | Toggle innermost fold at cursor |
| `zo` / `zc` | Open / close fold at cursor |
| `zR` / `zM` | Open all / close all folds |
| `zj` / `zk` | Jump to next / previous fold start |

Folded ranges are stored per buffer; editing preserves folds whose start line
still exists and drops stale ones. Closed folds render the first line followed
by a distinct placeholder row (`▸ [folded: N lines]` plus a concise header
summary); hidden lines are
skipped by vertical navigation. Folding is syntax-only; manual `zf` folds are
not implemented.

## Limitations

- Tree-sitter parsing runs on the editing thread incrementally; there is no
  background parser/worker. Files above 2 MiB are intentionally not parsed.
- Nested grammars (for example Markdown code blocks with embedded languages)
  are highlighted using the outer grammar's query/fallback, not a second
  language parser.
- Syntax folds are node-based and may differ slightly from Neovim's
  `foldmethod=syntax` node selection rules.
