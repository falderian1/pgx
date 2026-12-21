# pgx — UI/UX Roadmap (possibilities, not commitments)

```text
                        pgx  ·  quality-of-life roadmap
  ────────────────────────────────────────────────────────────────────────────────
   NOW / v0.2               NEXT                       LATER
   verify + round edges     QoL wins                   power features
   ─────────────────────    ────────────────────────   ──────────────────────────
   live DB matrix           recent connections picker  schema diff
   connection history ID    tab rename + open/save     query plan history
   snippet placeholders     result filters + copy fmt  lineage view
   history rotation         connection keyring         inline data editing
   autocomplete freshness   pane maximize polish       LSP + tree-sitter
        │                         │                         │
        └──────────────┬──────────┴────────────┬────────────┘
                       ▼                       ▼
                  MOONSHOT                ALWAYS
                  ─────────────────────   ─────────────────────
                  SSH tunnels             keyboard + mouse parity
                  plugin API              small dep tree
                  multi-cursor            fast UI (<16 ms/frame)
                  macros                  clear errors + recovery
```

Legend: `◆` small win · `◈` medium · `●` large / architectural

## NOW — finish and harden (v0.2)

- ✓ Live-Postgres verification matrix against a fresh test DB (read-only integration,
  smoke and real CLI query passed against provided local PostgreSQL 16 URL).
- ✓ Connection identity for history: use host/user/port/db/sslmode fingerprint instead of
  masked URL, so two credentials to the same DB don’t share a tag.
- ✓ History rotation: cap JSONL on disk, rotate or compact old entries.
- ✓ Snippet placeholders: `{table}` / `{schema}` prompt-and-fill instead of literal insert.
- ✓ Autocomplete freshness: invalidate/rebuild candidates after DDL (`DROP`, `ALTER`).
- ✓ Copy feedback: central toast for cell/row/SQL/name copies.

## NEXT — quality-of-life wins

### Connections & sessions
- ✓ ◈ Startup recent-connections picker with last-used connection highlighted.
- ◈ Connection manager actions: duplicate, rename, test, copy handle without password.
- ◈ Per-connection session restore: tabs, layout, last query, history position.
- ◈ Keyring-backed password storage option; keep `.pgpass` fallback.
- ✓ ◈ Reconnect flow: preserve buffer, auto retry countdown, Enter reconnect now.
  (Optional replay still deferred.)

### Editor & tabs
- ✓ ◈ Rename tabs (`:rename` / double-click label).
- ✓ ◈ File-backed buffers: `:open path.sql`, `:write [path]`; added `:runfile path.sql`.
- ✓ ◈ In-buffer search/replace with match count and regex toggle.
- ✓ ◈ SQL formatter (`:format`) backed by pure Rust formatting or simple clause formatter.
- ✓ ◈ Bracket/quote pair highlighting and whitespace/invisible-char toggle.
- ✓ ◈ Expand line numbers gutter width dynamically; wrap/fold long editor lines.

### Results grid
- ◈ Row-number column (sticky, toggle in Settings or `:set rownum on`).
- ◈ Filter rows (client-side, like search but persistent) and reset from status.
- ◈ Copy formats: TSV, JSON, Markdown, SQL INSERT from context menu/palette.
- ◈ Transpose view; ✓ per-column visibility picker for wide results.
- ✓ ◈ Horizontal scroll indicator + scrollbar and pane scroll controls.
- ✓ ◈ Persist column widths per query; double-click border auto-fit column.
- ◈ Export path/format picker; recent export directories.

### Schema & graph
- ◈ Graph filter modes: `all`, `connected to selection`, `schema only`.
- ◈ Edge label toggle; full relation label on selected edge.
- ◈ Search highlight in graph, not just filter (dim non-matches).
- ✓ ◈ Minimap / overview strip for large schemas.
- ◈ Graph layout switch: layered (current) vs compact grid.
- ◈ Open table in tree from graph (`t`) and copy quoted identifier.

### History, snippets, search
- ◈ History pinned/favorites section per connection.
- ◈ History preview pane shows error details and affected rows when recorded.
- ◈ Snippet manager UI: create/edit/delete snippets without editing TOML.
- ◈ Searchable keymap reference with categories; export help as Markdown.

### Command palette & help
- ✓ ◈ Recent actions at top; context-aware suggestions; key hints on the right.
- ✓ ◈ Palette entries for settings rows, themes, connections, history entries, plans.
- ✓ ◈ Help overlay tabs: Keys · Commands · Schema · Shortcuts cheat sheet; Markdown export.

### Notifications & errors
- ✓ ◈ NOTIFY inbox panel with channel filter and clear; toast history.
- ✓ ◈ Connection-loss banner shows retry countdown and last successful reconnect.
- ✓ ◈ Error assistant: parse common Postgres errors and suggest fixes
  (auth, sslmode, missing DB, syntax position).

## LATER — power features / nice-to-have

- ✓ ● Inline data editing: edit cell, insert/delete row, stage changes in transaction,
  preview SQL, commit/rollback; always disabled in `--read-only`.
- ✓ ● Query plan history: save EXPLAIN plans, compare before/after, visual plan tree.
- ✓ ● Query lineage view: tables/columns touched by current statement.
- ● Schema diff between two connections (tables, columns, indexes, constraints).
- ● Import/export wizard for CSV via `\copy` with mapping preview.
- ✓ ● Multiple result tabs / pinned result sets; compare two result grids.
- ✓ ● Theme gallery with live preview and palette editor; TOML theme import.
- ● Keymap editor UI persisted to config.
- ● Macros: record/replay SQL + meta batches.
- ● LSP bridge for SQL, tree-sitter highlighting (optional, feature-flagged).
- ● SSH tunnel manager (explicitly post-v1 in master plan).

## MOONSHOT — only if still fun/useful

- ● Plugin API for custom renderers/commands.
- ● Multi-cursor editing.
- ● Collaborative/shared schema diagrams (export SVG/text).
- ● Built-in synthetic demo database for screenshots/tests.
- ● Non-Linux targets (explicitly out of scope unless decision changes).

## Selection rules

- Keep core lazy: no new dependency unless stdlib or existing crate cannot do it.
- Every shortcut has mouse equivalent and appears in help + Space menu.
- New state must be connection-scoped or explicitly global; audit on connect switch.
- Each milestone ships with unit tests + `TestBackend` snapshots + PTY smoke.
