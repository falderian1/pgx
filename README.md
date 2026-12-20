# pgx

A fast, keyboard-first PostgreSQL TUI. Helix-style editing, results grid, schema
browser, and native psql commands — Linux only, Arch Linux, glibc.

Status: **v1 — M10 polish and release done**. See [`docs/milestones/`](docs/milestones/) for the
milestone plan and current status.

The `spec/` directory holds CLI-level cases for the rust-anything workflow. The
interactive TUI is verified by the milestone tests instead.

## Build

```sh
cargo fmt --check
cargo clippy -D warnings
cargo test
cargo run -p pgx
```

`cargo run -p pgx` opens the interactive TUI; press `q` to quit in Normal
mode (`Esc` closes overlays and returns to the SQL page). The static UI
prototype lives in [`prototype/`](prototype/) and needs no build step.

## Tests

```sh
cargo test --workspace --all-targets
cargo test -p pgx --test pty_e2e
```

The app-level cycle tests live in `pgx/src/tui_tests.rs`; the PTY smoke tests
in `pgx/tests/pty_e2e.rs`.

## Test database

```sh
docker compose up -d db
docker port pgx_test_db
PGX_TEST_URL=postgres://pgx:pgx@localhost:<mapped-port>/pgx_test \
  cargo test --workspace
```

Live database tests skip when `PGX_TEST_URL` is unset. When it is set, a
connection or fixture failure fails the test loudly instead of skipping.

## Docs

- [`AGENTS.md`](AGENTS.md) — engineering rules for coding agents.
- [`docs/DECISIONS.md`](docs/DECISIONS.md) — decisions log.
- [`docs/BACKLOG.md`](docs/BACKLOG.md) — deferred work.
- [`docs/milestones/README.md`](docs/milestones/README.md) — milestone index.
