# pgx prototype

A single-file visual prototype of the planned TUI. Open `index.html` in a browser;
no build step or server is required.

## Views

| View | Access | Contents |
| --- | --- | --- |
| query | default | Schema tree, SQL editor, results grid, status line, command line |
| plan | `p` or the `plan` tab in the results pane | In-page `EXPLAIN ANALYZE` tree with the slowest node marked |
| schema | `d` or the which-key entry | ~80% modal ER diagram over a dimmed backdrop |

The `plan` view lives in-page; the schema view is a popup because it can grow very large.

## Keys

| Key | Action |
| --- | --- |
| click pane | Focus that pane |
| `Ctrl-w` then `h/j/k/l` | Move focus between panes |
| `h/j/k/l` in results | Move the active cell |
| `:` | Focus the command line |
| `space` | Toggle the which-key popup |
| `p` | Toggle the in-page plan view |
| `d` | Open or close the schema popup |
| `Esc` | Close schema / which-key / command line |

Inside the schema popup: drag to pan, wheel to zoom around the pointer,
`h/j/k/l` pan, `+`/`-` zoom, `0` fit. The corner controls do the same.
Click a table to select it; click a plan node to update the footer.

## Design tokens

- Palette: ink `#0E1419`, panel `#16212A`, rule `#2B3E49`, text `#DDE7EB`,
  elephant blue `#5B9BD5` for SQL/edges, amber `#E9B44C` reserved for cursor,
  focus and slowest plan node, violet `#B08BD4` for NULL.
- Type: one family, IBM Plex Mono, weights 400/500/600. No display face.
- Layout: left aligned, no cards, no centered text. Borders only separate real panes.

## Status

Prototype only. Data is static; there is no Postgres connection, no real editor,
and none of this is wired into the Rust crates. ER diagrams remain a non-goal for
v1 in the master plan. See `../docs/DECISIONS.md` for the decisions behind these
choices.
