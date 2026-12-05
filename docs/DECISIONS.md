# Decisions log

Append one line per non-obvious choice. Format: `YYYY-MM-DD — area — decision — why`.

## Locked by the user

- 2026-12-03 — identity — name is `pgx`; personal use only — user choice.
- 2026-12-03 — platform — glibc, Arch Linux only, x86_64 and aarch64 — user choice; static musl and `.deb` are not wanted.

## Prototype exploration (not committed to v1 scope)

- 2026-12-03 — prototype — plan view stays in-page as a results-pane tab — user preferred it to a full-screen tab.
- 2026-12-03 — prototype — schema diagram is an ~80% modal, not a full-screen app-wide tab — user wanted it large but dismissible; avoids inventing a tab manager.
- 2026-12-03 — prototype — app-wide tabs rejected — M8 already owns editor buffers; a second tab system is unnecessary.
- 2026-12-03 — prototype — ER diagram remains a v1 non-goal — prototype is exploration only; no change to the master plan.
- 2026-12-03 — prototype — palette uses elephant blue and role-specific amber/violet instead of near-black plus acid green — avoids the generic generated-UI look.
- 2026-12-03 — prototype — one monospace family instead of display serif plus mono — mono is the TUI's vernacular, not a label trick.
- 2026-12-03 — prototype — muted dot grid in the schema canvas — spatial reference for panning, not decoration.

## M0 — scaffold

- 2026-12-03 — toolchain — Rust edition 2024, MSRV pinned to 1.100.1 via `rust-toolchain.toml` — matches the installed Arch toolchain.
- 2026-12-03 — CI — GitHub Actions: native x86_64 build/test, cross build for aarch64 glibc via `actions-rust-cross` — no new project dependencies.
- 2026-12-03 — lint — clippy is invoked as `cargo clippy -- -D warnings` — the separator is required by cargo.
- 2026-12-03 — test DB — `postgres:16-alpine` in docker-compose, smoke test gated on `PGX_TEST_URL` — keeps plain `cargo test` Docker-free.
- 2026-12-03 — dependencies — ratatui 0.29, crossterm 0.28, tokio 1, tokio-postgres 0.7 — lowest versions compatible with the locked stack.
- 2026-12-03 — license — personal project, no public LICENSE file — user choice.
- 2026-12-03 — terminal hygiene — M0 restores raw mode, alt screen, and mouse capture on normal exit; panic hook deferred to M1 — matches milestone scope.

## M1 — terminal shell

- 2026-12-03 — deps — `serde`/`toml` for optional config, `insta` for widget snapshots — all locked by the plan's testing/config decisions.
- 2026-12-03 — dependency — `signal-hook` added for SIGTERM handling — required by M1 terminal hygiene; the handler only sets an atomic flag, terminal restore stays on the main thread.
- 2026-12-03 — architecture — `Action` enum + pure reducer in `pgx/src/action.rs`, event translation in `pgx/src/event.rs` — matches the locked event-loop design.
- 2026-12-03 — layout — pane sizes stored as ratios and clamped in the reducer — survives terminal resizes without extra state.
- 2026-12-03 — debug key — `F12` forces a panic to verify terminal restore — hidden test hook required by M1 acceptance criteria.
- 2026-12-03 — themes — hex strings in TOML converted to ratatui colors at render time — avoids enabling ratatui serde features.

## M2 — editor engine

- 2026-12-04 — deps — `ropey`, `unicode-width`, `unicode-segmentation`, `arboard` — all locked by the plan; arboard is used only in the binary to mirror the yank register to the system clipboard.
- 2026-12-04 — positions — all editor positions are character indices; display columns use Unicode width — wide chars and combining marks stay aligned.
- 2026-12-04 — undo — snapshot stack capped at 200 states — simple and bounded; per-op trees are deferred.
- 2026-12-04 — operators — `d/c/y` are pending operators completed by the next motion; `p/P` apply immediately — matches selection-first Helix behavior.
- 2026-12-04 — proof — 200-case table-driven suite covers motions, operators and edits — required by M2 acceptance.
- 2026-12-04 — spec — `spec/` generated from the master plan; CLI cases only — TUI behavior stays covered by milestone tests.

- 2026-12-04 — UX — run keys stay `Alt-Enter` / `<space>r` — user confirmed.
- 2026-12-04 — themes — no Helix theme importer in v1; built-in themes only — user confirmed.

## M3 — connect and run

- 2026-12-04 — deps — `tokio` with full features, `rustls`, `rustls-native-certs`, `tokio-postgres-rustls`, `thiserror` — required by the locked TLS/async/error decisions.
- 2026-12-04 — TLS — native root store, `sslmode=disable` uses NoTls; all other modes use rustls — honours the URL setting without adding a new root bundle.
- 2026-12-04 — statements — hand-written splitter handles quotes, `E''`, dollar tags and nested block comments; no regex — required by R1.
- 2026-12-04 — tags — `simple_query` yields row counts, not tag text; the tag is synthesized as `N rows` — M4 can refine with typed protocol later.
- 2026-12-04 — txn — tracked from SQL verbs and query outcomes because `simple_query` exposes no status method — approximates `ReadyForQuery` for the status line.
- 2026-12-04 — run keys — `Alt-Enter`, `Ctrl-Enter`, `<space>r`, `<space>R` — as locked in §4.

## M4 — results grid

- 2026-12-04 — dep — `serde_json` for JSON cell pretty-printing — locked by the inspector requirement.
- 2026-12-04 — grid model — sort/search/numeric detection live in `pgx-db::grid`; rendering stays thin in `pgx-ui` — matches the crate boundary rule.
- 2026-12-04 — virtualization — only visible rows render; numeric column detection is computed once per frame, not per row — keeps 100k-row scrolling within budget.
- 2026-12-04 — tags — `simple_query` exposes row counts, not command tag text; grid header uses synthesized tag — revisit with typed protocol if needed.

## M5 — schema browser

- 2026-12-05 — dep — `nucleo-matcher` for the tree filter — locked by the plan; same matcher as Helix.
- 2026-12-05 — catalog — SQL lives inline in `pgx-db::catalog` with a `quote` helper instead of an embedded `.sql` file or a query builder — the simple-query path has no parameter binding; one file keeps queries and parsers together.
- 2026-12-05 — cache — tree loads on connect and on manual `r`; children load lazily on first expand and stay for the session — no DDL invalidation in M5.
- 2026-12-05 — detail — `\d+`-style text is assembled from four catalog queries and rendered in the results pane as single-column rows — reuses the existing pane, no new widget.

## M6 — psql Tier 1

- 2026-12-05 — parser — line-based, one `\` command per line; `#` comments outside single quotes; SQL lines between meta commands run as one batch — matches psql's line model without a full SQL lexer.
- 2026-12-05 — variables — `Vars` travels back to the UI as one snapshot in `DbEvent::BatchDone` — a per-key diff lost `\timing` and turned a bare `\set x` into `\unset x`.
- 2026-12-05 — relation detail — `\d`/`\d+` call `DbConnection::detail_by_name`, the same four-query builder the tree uses; only `\d+` adds total size — one implementation, no drift between tree and meta output.
- 2026-12-05 — expanded output — `\x` returns an `Outcome::Expanded` signal and the grid flag lives in UI state, applied via `DbEvent::SetExpanded` — keeps `pgx-db` free of UI state.
- 2026-12-05 — deferral — `\c`, `\g`, `\gx` go to the backlog — `\c` needs reconnect plumbing and `\g`/`\gx` need a query-buffer model the editor does not have yet.

## Open

- Run keys: `Alt-Enter` / `<space>r` or alternative (§11 item 3).
- Theme importer vs built-in themes (§11 item 4).
