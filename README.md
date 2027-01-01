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
mode (`Esc` closes overlays and returns to the SQL page). Try `:designs` for
the Beacon, Atrium and Velvet design directions, or `:design beacon` directly.
The static UI prototype lives in [`prototype/`](prototype/) and needs no build
step.

On Arch Linux the package is built and installed with `makepkg -sif` from the
repository root; `PKGBUILD` builds both the TUI (`pgx`) and GUI (`pgx-gui`)
binaries, plus the man page, desktop entry and shell completions.

```sh
pgx postgres://user:pass@localhost:5432/db   # TUI
pgx-gui postgres://user:pass@localhost:5432/db
```

`pgx-gui` is the egui/eframe GUI with the Fieldnote (option 1) visual design:
light paper canvas, blue accent, schema tree, file-backed SQL tabs with
syntax highlighting, autocomplete and formatting, results grid with
sort/filter/expanded views, inline cell edit/delete staging, export/copy
dialogs, copy wizard (`:copywizard` preview/import/export), pager, history/snippets/pinned/macros/connections/schema-graph pages,
schema inspector, settings persisted to `gui.toml`, notifications listener,
guard/read-only protection, help and command palette.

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
- [`docs/DESIGNS.md`](docs/DESIGNS.md) — three TUI design directions.
- [`docs/BACKLOG.md`](docs/BACKLOG.md) — deferred work.
- [`docs/ROADMAP.md`](docs/ROADMAP.md) — prioritized roadmap.
- [`docs/milestones/README.md`](docs/milestones/README.md) — milestone index.

## Releasing

Releases are tag-triggered by `.github/workflows/release.yml`:

```sh
scripts/release.sh          # bump patch, test, commit, tag vX.Y.Z, push
scripts/release.sh minor
scripts/release.sh 0.3.0
scripts/release.sh --no-push
```

The script updates `PKGBUILD`, the workspace `Cargo.toml` version, and all
workspace member entries in `Cargo.lock`, runs
`cargo test --locked --workspace --all-targets`, creates a release commit,
tags `vX.Y.Z`, and pushes the branch and tag atomically. The workflow then
builds the package, `.sha256`, and `pakt.json`.

Enable the local pre-push guard once per clone:

```sh
git config core.hooksPath .githooks
```

It refuses `master` pushes unless the matching `v<pkgver>` tag is included,
so forgotten version bumps cannot silently skip a release.
