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

`cargo run -p pgx` opens a hello-world TUI; press `q` or `Esc` to quit.
The static UI prototype lives in [`prototype/`](prototype/) and needs no build step.

## Test database

```sh
docker compose up -d db
PGX_TEST_URL=postgres://pgx:pgx@localhost:5432/pgx_test cargo test -p pgx
```

The smoke test is skipped when `PGX_TEST_URL` is unset.

## Docs

- [`AGENTS.md`](AGENTS.md) — engineering rules for coding agents.
- [`docs/DECISIONS.md`](docs/DECISIONS.md) — decisions log.
- [`docs/BACKLOG.md`](docs/BACKLOG.md) — deferred work.
- [`docs/milestones/README.md`](docs/milestones/README.md) — milestone index.
