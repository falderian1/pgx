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

## Packaging notes

- `.deb` and static musl builds are out of scope; Arch Linux glibc only.
