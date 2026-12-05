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

## psql compatibility (M6 gaps)

- `\c [dbname]` — switch database or user on the live connection; needs reconnect plumbing through `Action::Reconnect`.
- `\g` / `\gx` — re-run the previous SQL chunk, optionally expanded; needs a query-buffer model the editor does not have yet.
- Fixture database plus `tests/fixtures/expected/*.txt` to assert `\d` / `\dt` semantic equivalence (M6 definition-of-done item).

## Packaging notes

- `.deb` and static musl builds are out of scope; Arch Linux glibc only.
