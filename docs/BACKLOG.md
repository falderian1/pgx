# Backlog

Deferred work. Nothing here goes into the current milestone.

## Post-v1 (from master plan §9)

All six remain deferred by scope decision. No new crates without a DECISIONS entry.

- Multi-cursor — needs editor selection sets + multi-caret rendering; skipped for v1 single-selection model.
- SSH tunnel — explicit v1 non-goal (see AGENTS.md).
- Saved connection manager with keyring — current TOML store (`connections.toml`, 0600) covers CRUD; keyring integration would need a new dependency and is deferred.
- LSP bridge for SQL — heuristic completion/knowledge stays in-process for v1.
- Plugin API — no stable extension surface in v1.
- Server-side cursor streaming for huge plain SELECTs — design ready: `DECLARE ... CURSOR` inside a transaction, `FETCH` in chunks feeding the existing grid/event channel, with `COPY (query) TO STDOUT` for full export; current v1 caps in-memory rows (50k default) with truncation marker and full-result COPY export.

## Prototype ideas, not in v1

- ER diagrams — explored in `prototype/`, explicitly a v1 non-goal.
- Full-screen app-wide tabs — rejected in favour of the existing pane layout.

## Open decisions (from master plan §11)

- Run keys: keep `Alt-Enter` / `<space>r` or choose another.
- Theme importer vs built-in themes only.

## psql compatibility (deferred from M6)

- `\o` in TUI works for plain SQL and meta batches and persists; nested `\i` files apply `\o` recursively.
- Bit-exact `psql` output comparison — M6 asserts semantic equivalence (fields, rows), not layout; raw psql is unavailable in the test environment.

## Autocomplete (M7 gaps)

- The context scanner remains heuristic (no full SQL parser).
- Unqualified relation aliases resolve through the catalog (`resolve_relation`), and aliases declared later in the current statement are scanned when completing a dot.
- Completion refresh after DDL is best-effort in mixed meta batches; reconnect or manual refresh remains the reliable path.

## History and snippets (M8 gaps)

- Snippet placeholders open in a centered modal listing every field; Tab/Shift-Tab (and Up/Down) move between fields with drafts retained, Enter advances/applies, Esc cancels.
- Picker matching covers the full set with precomputed lowercase labels: substring matches first, then subsequence fuzzy matches; nucleo scoring refines the top 512 candidates to keep 100k-entry filtering interactive.

## Export and pager (M9 gaps)

- `\pset` format/null/border drive grid rendering and `\o` output, including aligned and unaligned text formats (Unicode-width padding, multiline cells, border 0/1/2).
- OSC 52 clipboard path is escape-only; the escape encoding is unit-tested,
  but real terminal copy behavior still requires manual hardware verification.

## Polish and release (M10 gaps)

- NOTIFY delivery depends on tokio-postgres `poll_message` driving a dedicated connection; server NOTICE/WARNING messages are forwarded to the notifications inbox and toasts.
- AUR publish, tag creation, and the clean-container install test are user actions.
- `.deb`, musl, macOS/Windows: out of scope by locked decision.
- `pgx/src/action.rs` and `pgx/src/main.rs` remain large; split by feature module for maintainability.

## Packaging notes

- `.deb` and static musl builds are out of scope; Arch Linux glibc only.
- User builds with `makepkg -sif`; PKGBUILD builds the release binary with Cargo.
