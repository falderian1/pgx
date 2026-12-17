# Backlog

Deferred work. Nothing here goes into the current milestone.

## Post-v1 (from master plan §9)

- Multi-cursor
- SSH tunnel
- Saved connection manager with keyring
- Schema diff
- Query plan history
- Tree-sitter based highlighting
- Macros
- LSP bridge for SQL
- Plugin API

## Prototype ideas, not in v1

- ER diagrams — explored in `prototype/`, explicitly a v1 non-goal.
- Query lineage view (tables and columns used by the current statement).
- Full-screen app-wide tabs — rejected in favour of the existing pane layout.

## Open decisions (from master plan §11)

- Run keys: keep `Alt-Enter` / `<space>r` or choose another.
- Theme importer vs built-in themes only.

## psql compatibility (deferred from M6)

- Reconnect and `:connect` await the new connection inside the event loop; a slow/unreachable host freezes input until it fails. Move connect to a background task with a timeout.
- `\x` persistence — grid and meta `\x` now share `grid.expanded`; still no separate per-connection expanded mode.
- `\o` in TUI works for plain SQL and meta batches and persists; `\o` inside nested `\i` files is still ignored.
- Bit-exact `psql` output comparison — M6 asserts semantic equivalence (fields, rows), not layout; raw psql is unavailable in the test environment.

## M6 done

- Fixture database `pgx-db/tests/fixtures/schema.sql` plus live tests in `pgx-db/tests/meta_live.rs` assert `\dt`/`\dv`/`\ds`/`\dn` listings, `\d`/`\d+` detail, `:var` interpolation, and password-free `\conninfo`.

## Autocomplete (M7 gaps)

- String-literal awareness in the context scanner: `'from users'` currently classifies as if the quote were SQL; the scanner is heuristic by design (no parser in v1).
- `JOIN` with `OUTER`/`NATURAL` modifiers and parenthesized subqueries in `FROM` are not scanned for aliases.
- Column completion for schema-qualified aliases (`schema.table AS alias`) maps to the bare relation name only.
- DDL invalidation: the snapshot only grows as nodes load; `DROP TABLE` does not remove stale candidates until reconnect or refresh.

## History and snippets (M8 gaps)

- History rotation: the file grows unbounded on disk; the 100k cap is in-memory only.
- Per-connection history filtering uses the masked connection label; two connections to the same database share a tag.
- Tab names are `buffer N`; no rename, no file-backed buffers.
- Snippet placeholders (`{table}`) are inserted literally; no prompt-and-fill.
- Picker search is substring-first with capped fuzzy refinement; pure fuzzy over very large sets is deferred.

## Export and pager (M9 gaps)

- `\watch N` now re-runs the tracked previous query immediately and every N seconds, cancelable with Ctrl-c; default N (psql's 2s) still requires an explicit positive number.
- `\pset` format/null/border drive grid rendering and `\o` output; aligned/unaligned formats fall back to CSV in redirected files.
- OSC 52 clipboard path is escape-only; terminal support varies and cannot be verified headless.
- Export writes next to the working directory with fixed names (`export.csv`); no path picker or format chooser beyond CSV in the TUI.
- `\copy` accepts only the `table from|to 'file'` shape; full COPY option parsing (WITH clauses, DELIMITER, etc.) is not implemented.
- Pager search is a plain substring scan; no regex or case toggle.

## Polish and release (M10 gaps)

- Theme gallery: no gallery screen; `:theme <name>` switches among built-ins only.
- NOTIFY delivery depends on tokio-postgres `poll_message` driving a dedicated connection; notices are dropped, and the 250 ms poll loop adds latency.
- EXPLAIN viewer triggers on any single-column result containing `cost=`; a dedicated EXPLAIN action would be more precise.
- Guard prompt is a status-line confirm (run again), not a modal dialog.
- AUR publish, tag creation, and the clean-container install test are user actions.
- `.deb`, musl, macOS/Windows: out of scope by locked decision.

## Packaging notes

- `.deb` and static musl builds are out of scope; Arch Linux glibc only.
