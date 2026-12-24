# pgx — UI/UX Roadmap (possibilities, not commitments)

```text
                        pgx  ·  UI/UX roadmap
  ────────────────────────────────────────────────────────────────────────────────
   NOW / v0.3               NEXT                       LATER
   interaction polish       workflow UI                power UX
   ─────────────────────    ────────────────────────   ──────────────────────────
   modal confirmations      schema diff view           syntax-aware editor hints
   connection manager UI    import/export wizard       diagram export
   session restore          visual snippet manager     portable keymap/macros
   export/pager polish      keymap editor UI
   autocomplete UX          macro record/replay
        │                         │
        └──────────────┬──────────┴────────────┐
                       ▼                       ▼
                  <PII type="BIC_SWIFT" id="11"/>                NOT PLANNED
                  ─────────────────────   ─────────────────────
                  SSH tunnels             macOS / Windows
                  plugin API              multi-cursor editing
                  multi-db dashboards     psql wrapper / libpq
   
```

Legend: `◆` small win · `◈` medium · `●` large / architectural

## Current snapshot

- Verification baseline: 603 tests pass, 1 ignored; `cargo fmt --check` and
  `cargo clippy --workspace --all-targets -- -D warnings` clean.
- Current layout: sidebar + stacked editor above results (1x2) with smooth
  divider dragging and double-click reset; `editor_height` config key.
- Recent additions: editor word/line/clear shortcuts, file-backed tabs with
  recent-files picker, folded result blocks in the combined multi-statement
  stack, `\watch` default 2s, release profile tuning.
- Delivered UI/UX: local/Helix editing, schema tree/graph with minimap and focus modes,
  autocomplete, history picker with pins/preview, snippet placeholders, export/pager,
  inline data editing, pinned result tabs + compare, query plan history/compare, lineage,
  theme gallery/import/palette edit, NOTIFY inbox, reconnect countdown, error assistant,
  help tabs/search/Markdown export, palette hints and context ordering, recent-connections
  startup picker, tab rename, file-backed buffers, regex search/replace, SQL formatter,
  whitespace/bracket highlighting, wrap, column visibility, width persistence, horizontal
  scroll, mouse parity and keyboard shortcuts.

## NOW — v0.3 interaction polish

### Responsiveness and confirmations
- [x] ◈ Non-blocking connect UI for `:connect`, saved connections and startup connect:
  show progress, timeout/cancel, keep buffers intact on failure.
- [x] ◈ Replace the status-line dangerous-statement guard with a modal confirm prompt
  (explicit approve/cancel, clear statement summary, never default-approve).
- [x] ◈ Autocomplete UX gaps: correct suggestions inside string literals/comments,
  after `JOIN ... OUTER/NATURAL`, in subqueries, and for schema-qualified aliases.

### Connections and sessions UI
- [x] ◈ Connection manager UI actions: duplicate, rename, test connection (non-mutating),
  copy handle without password.
- [x] ◈ Per-connection session restore: tabs, layout, last query, history position.

### Results, export and pager UX
- [x] ◈ Export path/format picker with recent export directories.
- [x] ◈ Pager search regex and case-sensitivity toggle.
- [x] ◈ Results polish: restore original row order after client-side sort, keep
  column-drag anchor during resize, wrapped visual-line indexing in pager.
- [x] ◈ NOTIFY inbox latency/visual feedback polish where feasible.

## NEXT — v0.4 workflow UI

- [x] ◈ Schema diff view between two connections (tables, columns, indexes, constraints;
  readable text diff first, side-by-side later).
- [x] ◈ CSV import/export wizard UI via `\copy`: column mapping preview, target path/table,
  progress/cancel (`Ctrl-c`); write actions disabled in `--read-only`.
- [x] ◈ Visual snippet manager: create/edit/delete snippets without editing TOML.
- [x] ◈ Keymap editor UI persisted to `config.toml`, with conflict detection and
  live reflection in help/which-key.
- [x] ◈ SQL macro record/replay UI for SQL and meta batches; guard write statements and
  keep macros local; write actions disabled in `--read-only`.
- [x] ◈ Import/export wizard parity for TSV/JSON/Markdown/SQL INSERT.

## LATER — power UX

- [x] ● Syntax-aware editor hints: optional LSP diagnostics or tree-sitter highlighting
  (feature-flagged).
- [x] ● Portable UI config: export/import keymaps and macros.
- [x] ● Collaborative/shared schema diagrams with SVG/text export.
- [x] ◈ Theme import from arbitrary terminal schemes (beyond TOML/custom palette).

## NOT PLANNED (unless a locked decision changes)

- macOS and Windows support; portability layers.
- Static musl build and `.deb` targets (glibc Arch Linux only).
- Wrapping the `psql` binary or linking `libpq`.
- Multi-database dashboard, ER-diagram-first redesign, full SQL parser.
- Multi-cursor editing.
- SSH tunnels, keyring-backed password storage, plugin API, demo database.
- Synchronous blocking of the UI thread on any network or database operation.

## Selection rules

- UI/UX scope only: every item must be visible, operable or feelable by the user.
- Every shortcut has a mouse equivalent and appears in help + Space menu.
- New state must be connection-scoped or explicitly global; audit on connect switch.
- Each UI milestone ships with unit tests + `TestBackend` snapshots + PTY smoke.
- Keep docs honest: update this roadmap and `docs/BACKLOG.md` as items land or move.
