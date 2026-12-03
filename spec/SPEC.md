# pgx spec

Derived from `Master Plan Helix-style Postgres TUI in Rust (pgx).md` and
`docs/milestones/`. This spec covers what a terminal case can check: arguments,
stdin, files, stdout/stderr and exit codes. The interactive TUI is verified by
the milestone test suites, not by these cases.

## What goes in

- Arguments: `-c <sql>`, `-f <file>`, `--read-only` (M6, M10).
- Environment: `PG*` variables and `PGX_TEST_URL` for the test database.
- Files: SQL scripts passed to `-f`; optional `$XDG_CONFIG_HOME/pgx/config.toml`.
- Stdin: reserved for future pager/pipe input; unused in v1 CLI cases.

## What comes out

- CLI modes: stdout/stderr and an exit code. `0` means success; non-zero means
  the command failed.
- Interactive mode: a full-screen ratatui TUI (not case-testable here).
- Exports: files written by `COPY … TO STDOUT` streaming (M9, not case-tested yet).

## Bad input

- Unknown flags fail with a non-zero exit code.
- A missing `-f` file fails with a non-zero exit code.
- Failed SQL fails with a non-zero exit code and a caret at the error position in TUI mode.
- `--read-only` rejects writes.

## Out of scope

- SSH tunnels, ER diagrams, multi-database dashboards, plugins.
- macOS, Windows, glibc builds for anything other than Arch Linux x86_64/aarch64.
- `.deb` and static musl packages.

## Plan

1. M0–M1: workspace, terminal shell, action reducer.
2. M2: editor engine.
3. M3–M5: connect/run, results grid, schema browser.
4. M6: psql Tier 1 and CLI modes (`-c`, `-f`).
5. M7–M9: autocomplete, history, export, psql Tier 2.
6. M10: polish, help, AUR release.

## Questions

- [x] Name and audience: `pgx`, personal use.
- [x] Platform: Arch Linux only, glibc, x86_64 and aarch64.
- [x] License: personal, no public license file.
- [ ] Run keys: keep `Alt-Enter` / `<space>r` or change them?
- [ ] Theme importer in v1, or built-in themes only?
