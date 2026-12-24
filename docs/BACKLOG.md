# Backlog

Deferred work. Nothing here goes into the current milestone.

## Post-v1 (from master plan §9)

- Multi-cursor
- SSH tunnel
- Saved connection manager with keyring
- LSP bridge for SQL
- Plugin API
- Server-side cursor streaming for huge plain SELECTs

## Prototype ideas, not in v1

- ER diagrams — explored in `prototype/`, explicitly a v1 non-goal.
- Full-screen app-wide tabs — rejected in favour of the existing pane layout.

## Open decisions (from master plan §11)

- Run keys: keep `Alt-Enter` / `<space>r` or choose another.
- Theme importer vs built-in themes only.

## psql compatibility (deferred from M6)

- `\x` persistence — grid and meta `\x` now share `grid.expanded`; still no separate per-connection expanded mode.
- `\o` in TUI works for plain SQL and meta batches and persists; nested `\i` files apply `\o` recursively.
- Bit-exact `psql` output comparison — M6 asserts semantic equivalence (fields, rows), not layout; raw psql is unavailable in the test environment.

## Autocomplete (M7 gaps)

- The context scanner remains heuristic (no full SQL parser).
- Column completion for schema-qualified aliases (`schema.table AS alias`) maps to the bare relation name only.
- Completion refresh after DDL is best-effort; reconnect or manual refresh remains the reliable path.

## History and snippets (M8 gaps)

- Per-connection history filtering uses the masked connection label; two connections to the same database share a tag.
- Snippet placeholders prompt sequentially only; no rich placeholder editor.
- Picker search is substring-first with capped fuzzy refinement; pure fuzzy over very large sets is deferred.

## Export and pager (M9 gaps)

- `\pset` format/null/border drive grid rendering and `\o` output; aligned/unaligned formats fall back to CSV in redirected files.
- OSC 52 clipboard path is escape-only; terminal support varies and cannot be verified headless.
- `\copy` accepts only the `table from|to 'file'` shape; full COPY option parsing (WITH clauses, DELIMITER, etc.) is not implemented.

## Polish and release (M10 gaps)

- NOTIFY delivery depends on tokio-postgres `poll_message` driving a dedicated connection; server NOTICE/WARNING messages are forwarded to the notifications inbox and toasts.
- EXPLAIN viewer triggers on any single-column result containing `cost=`; a dedicated EXPLAIN action would be more precise.
- AUR publish, tag creation, and the clean-container install test are user actions.
- `.deb`, musl, macOS/Windows: out of scope by locked decision.
- `pgx/src/action.rs` and `pgx/src/main.rs` remain large; split by feature module for maintainability.

## Packaging notes

- `.deb` and static musl builds are out of scope; Arch Linux glibc only.
- User builds with `makepkg -sif`; PKGBUILD builds the release binary with Cargo.
