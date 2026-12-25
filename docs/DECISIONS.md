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
- 2026-12-05 — resolved — `\c`, `\g`, `\gx` — implemented after initial M6 deferral: `\c`/`:connect` reconnect via `ConnectionConfig::from_target` (URL, keyword string, service, or bare dbname), and `\g`/`\gx` re-run the tracked last SQL, with `\gx` forcing expanded output.

## M6 — psql compatibility, Tier 1

- 2026-12-05 — meta commands — `\`-line parsing, variables, and Tier 1 commands live in `pgx-db::meta` (parse/vars/commands); the binary stays a thin dispatcher — keeps pure logic testable and the UI non-blocking, per the locked architecture.
- 2026-12-05 — `\d` detail — reuses the existing M5 `catalog::detail_by_name` text instead of new SQL; one detail implementation serves tree, `\d`, and `\d+`.
- 2026-12-05 — unknown commands — fail with `unsupported command \x` and a pointer to `\?`; no fuzzy suggestions in M6 — R15 wants a clear message, suggestions can come later.
- 2026-12-05 — listing visibility — `\dt`-family uses `pg_table_is_visible` plus explicit `pg_catalog`/`information_schema` exclusion, and a `*` name pattern, matching psql semantics (the argument is a pattern, not a schema).
- 2026-12-05 — `:var` — interpolates in SQL lines and backslash lines alike, outside single quotes; unknown vars stay literal — matches psql and keeps `::` casts safe.
- 2026-12-05 — error text — `DbError::message` unwraps `tokio_postgres::Error` to the server's DB error text; the default Display is just "db error" and useless to users.
- 2026-12-05 — CLI — `-c`/`-f` run through the same meta pipeline as the TUI and exit non-zero on any failure; `--read-only` is rejected until M10 rather than silently ignored.
- 2026-12-05 — Tier 2 — initially deferred from M6; implemented in M9 (`\copy`, `\o`, `\i`, `\watch`, `\pset`, `\e`).

## M7 — autocomplete

- 2026-12-05 — trigger — completion opens on typing in insert mode and `Ctrl-x`; `Tab`/`Enter` accept, `Esc`/other keys close — matches the master plan's "triggered on typing and Ctrl-x" without a debounce timer in v1.
- 2026-12-05 — context — `pgx-edit::context` classifies the text before the cursor into General / Relation (after FROM/JOIN) / SchemaQualified (trailing dot); aliases come from a FROM/JOIN scan. No parser, per R15.
- 2026-12-05 — snapshot — `CatalogSnapshot` in `pgx-db` indexes loaded `CatalogNode`s by schema and relation; rebuilt in the reducer when tree nodes arrive. Ranking is pure in-memory work, off the DB path (R4).
- 2026-12-05 — ranking — nucleo fuzzy scores with a `catch_unwind` guard: nucleo 0.3.1 asserts on some valid mixed-case inputs (reproduced with `SERIALIZABLE` + `seLe`); a failed candidate drops out rather than crashing the popup.
- 2026-12-05 — alias resolution — `alias.` completes columns of the alias's relation when the alias appears in a FROM/JOIN of the same statement; otherwise `schema.` completes that schema's relations.
- 2026-12-05 — keywords — 457-entry v1 keyword list in `pgx-db::completion::KEYWORDS`; not exhaustive, enough for common SQL.

## M8 — history and snippets

- 2026-12-05 — history file — `$XDG_DATA_HOME/pgx/history.jsonl`, append-only, capped at 100k in-memory entries; dedupe by (sql, connection) replaces in place on load and record — JSONL keeps the file appendable and greppable; SQLite stays out per the plan.
- 2026-12-05 — masking — `mask_secrets` covers `postgres://user:pass@` URLs and `PASSWORD '…'` / `IDENTIFIED BY '…'` clauses; applied before every record and append. SQL itself is assumed operator-clean; over-masking would corrupt recorded statements.
- 2026-12-05 — picker — substring pre-filter over all items, then nucleo fuzzy refinement capped at 512 candidates: 100k entries filter interactively in debug builds; uncapped fuzzy over 11k matches took 1.9 s.
- 2026-12-05 — tabs — buffers live in `pgx-ui::tabs` with per-tab text and cursor; the binary syncs the editor on switch/create/close. Names are `buffer N`; no file-backed buffers in v1.
- 2026-12-05 — keys — `<space>h` history picker, `<space>s` snippets picker, `<space>n` new tab, `<space>w` close tab, `<space>1-9` switch; picker captures all keys while open.
- 2026-12-05 — CLI records too — `-c`/`-f` runs append to the same history file, so one-shot use builds the picker's dataset.

## M9 — export, pager, psql tier 2

- 2026-12-05 — CSV dialect — RFC 4180: quote fields containing the separator, quote, CR or LF; double internal quotes; LF line endings. NULL is empty in text formats, `null` in JSON.
- 2026-12-05 — streaming — `COPY (query) TO STDOUT` via `tokio_postgres::copy_out` streamed through a `BufWriter` to disk; measured 8 KB RSS growth over a 5M-row export. Client-side `\copy` feeds `copy_in` in 64 KB chunks.
- 2026-12-05 — deps — `bytes` and `futures-util` added to `pgx-db`: both are tokio-postgres' own copy-API surface (`CopyOutStream`/`CopyInSink` are `!Unpin`, need `StreamExt`/`SinkExt`); no new functionality beyond the locked COPY decision.
- 2026-12-05 — pager — full text held in memory, line count cached on open; scrolling walks only the visible window. 10 MB opens and scrolls within budget. Search highlights matches, `n`/`N` jump.
- 2026-12-05 — clipboard — on Wayland `wl-copy` is tried first; otherwise arboard for local sessions; when both fail (typical over SSH) an OSC 52 base64 escape goes to stdout instead. Unsupported terminals ignore it.
- 2026-12-05 — tier 2 — `\i`, `\o`, `\copy` implemented in CLI and TUI (`\o` persists per session); `\watch N` immediately re-runs the tracked previous query and repeats every N seconds (cancelable); `\e` hands the buffer to `$VISUAL`/`$EDITOR`; `\pset format|null|border` drives output format, grid null marker and grid border; `\g`/`\gx` re-run tracked SQL.
- 2026-12-05 — export keys — grid `E` and `<space>e` export the current result set as CSV next to the working directory; `<space>p` / grid `P` open the pager.

## M10 — polish and release

- 2026-12-05 — guards — `pgx/src/guard.rs`: light keyword scan (strings, quoted idents, comments skipped) flags UPDATE/DELETE without WHERE, DROP, TRUNCATE; first run prompts (status line), second Alt-Enter runs. Read-only mode rejects writes client-side and sets `default_transaction_read_only` server-side.
- 2026-12-05 — theme importer — no: built-in themes only, per the locked §11 decision.
- 2026-12-05 — run keys — stay `Alt-Enter` / `<space>r`, per the locked §11 decision.
- 2026-12-05 — EXPLAIN viewer — line-scan builder over EXPLAIN text (indent depth, `actual time` end value); slowest node highlighted; renders full-screen when the result is a single-column plan.
- 2026-12-05 — toasts — one-line transient messages, 180-frame lifetime; LISTEN/NOTIFY uses a dedicated connection driven by `poll_message` (simple_query cannot deliver async messages).
- 2026-12-05 — help — generated from `keymap.all_bindings()` plus hardcoded app bindings; `?` opens, Esc/q closes.
- 2026-12-05 — release — glibc tarballs for x86_64 + aarch64 via `release.yml` on `v*` tags; PKGBUILD installs binary, man page, and all three completions; musl and `.deb` stay out per the locked platform decision.
- 2026-12-05 — AUR name — `pgx`, maintainer placeholder; publish is a user action.

## VS Code page tabs

- 2026-12-16 — layout — top page tabs (SQL Editor / History / Connections / Settings) above everything, VS Code style; SQL page keeps sidebar + editor tabs + bottom panel (Results/Output), blue status bar with amber Helix mode chip — user approved the `prototype/vscode-tabs.html` mock; supersedes the earlier “app-wide tabs rejected” prototype note.
- 2026-12-16 — keys — Helix bindings unchanged; pages switch via `Alt-1..4`, `<space>h/c/,`, `:history/:connections/:settings`; `<space>h` was the history picker (now the History page; picker stays on `:history`) and `<space>c` was connection-info pager (now the Connections page; pager stays on `:conninfo`).
- 2026-12-16 — settings — Settings page edits live session state only (theme, widths, read-only, confirm-dangerous); not persisted to `config.toml`, matching the existing `:theme`/`:set` behavior — no config rewriting in v1.
- 2026-12-16 — connections store — saved connections live in `$XDG_CONFIG_HOME/pgx/connections.toml` (fallback `~/.config/pgx/`), written 0600 and re-tightened on every save; passwords stored in that file because the user chose it over `.pgpass`-only, with an empty password still falling back to `~/.pgpass`; CRUD via the Connections page (`n`/`e`/`d`, delete needs two presses) and `:conn add|remove|connect`; no new crate (hand-rolled TOML via `serde` + `toml`, already in the tree).
- 2026-12-16 — connections url-first — the form's first row is a `url`; typing or pasting `postgres://…` (or a bare `user:pass@host:port/db`) and pressing Enter parses it into host/port/user/db/sslmode/password and derives the name from the database when empty; every field stays manually editable afterwards, with a dim password-free URL preview when the row is empty; `:conn add <url>` saves by URL alone (name from dbname), `:conn add <name> <url>` still names it.

## Recent UI/workflow pass

- 2026-12-05 — layout — query page is stacked 1x2 beside the sidebar: editor above results; `editor_height` is the canonical config key (`editor_width` kept as legacy alias); drag divider uses persistent drag state and pixel-length splits — fixes chunky resize and matches the 1x2 request.
- 2026-12-05 — results — multi-statement runs render as one scrollable stacked document with section headers; `z` folds/unfolds the active block; `[`/`]` jump blocks; no `results 1/N` title counter — matches the single-file results workflow.
- 2026-12-05 — editor keys — Ctrl-Backspace/Ctrl-h deletes a word back, Ctrl-Delete a word forward, Ctrl-k deletes the current line, Ctrl-l clears the editor — faster typing without leaving Insert mode.
- 2026-12-05 — files — `:open` with no path and `:recent` open a picker of recently opened/written SQL files, persisted in `config.toml`; `:open <path>`, `:write`, `:runfile`, `:rename` remain — file-backed tabs stay simple.
- 2026-12-05 — psql — `\watch` without an argument defaults to 2 seconds — matches psql; history JSONL compacts at `MAX_FILE_LINES`; release profile uses thin LTO, single codegen unit, strip.
- 2026-12-05 — packaging — `.gitignore` excludes `pkg/` and `*.pkg.tar.zst`; PKGBUILD pkgrel 18; user builds with `makepkg -sif`.

## pgx-gui MVP

- Dec 23 2026 — GUI — new `pgx-gui` crate using `egui`/`eframe` 0.36 with the `glow` renderer; reuses `pgx-db` (connection, SQL/meta execution, catalog, history/snippets/connections stores) and keeps the TUI `pgx` binary alongside; layout is schema tree sidebar + SQL editor + resizable results/detail panel — chosen over iced/GTK4/web for fastest native MVP and single binary.
- Dec 23 2026 — GUI MVP scope — connection bar with URL and saved connections, lazy schema tree with filter, virtualized result grid with result tabs/copy cell/double-click copy, detail tab, Ctrl+Enter run selection/statement, Cancel; no history page/pager/export dialogs yet — deferred to follow-up after validating daily use.
- Dec 23 2026 — GUI Fieldnote skin — implemented option 1 (`prototype/gui-option-1-fieldnote.html`): light paper/slate palette, Roboto + Caskaydia/Hack optional system fonts, custom top bar, sidebar tree with glyph rows, line-numbered syntax-highlighted editor, styled virtualized results grid with footer actions, right-hand parsed structure inspector (columns/indexes/constraints/total size) replacing the bottom detail tab; PKGBUILD pkgrel 17.
- <PII type="DATE" id="118"/> — GUI parity — added file-backed SQL tabs/open/save/recent files, autocomplete and format, multi-page navigation (Query/History/Snippets/Pinned/Connections/Schema/Settings/Macros), history/snippets/macros persistence, result sort/filter/expanded/inspect/edit/delete staging + commit/rollback, export/copy dialog for all formats, pager, pinned compare/lineage, schema graph SVG/text export, connection CRUD/test, LISTEN notifications, help and command palette, guard/read-only modal, `\o`/`\watch`/`\c`/`\i`/`\g`/`\pset`/`\copy`/`\e` hooks; PKGBUILD pkgrel 18.

## Resolved decisions

- Run keys: `Alt-Enter` / `<space>r` (§11 item 3, resolved above).
- Themes: built-in themes only, no importer (§11 item 4, resolved above).
- Design directions: three complete selectable presets (`beacon`, `atrium`, `velvet`) span palette, chrome borders, panel proportions, grid density, compact hint layout and editing mode; applied via `:design <name>`, live `:designs` picker or Settings, with every field remaining individually editable and persisted. Existing palettes stay built-in for compatibility. No new crates.

## Post-v1 scope decision

- Dec 23 2026 — post-v1 — multi-cursor, SSH tunnel, keyring saved-connection manager, SQL LSP bridge, plugin API, and server-side cursor streaming stay deferred beyond v1. Existing connection store stays TOML (0600), no keyring dependency; huge SELECTs keep the 50k row cap + `COPY (query) TO STDOUT` full export until cursor streaming (`DECLARE CURSOR` + chunked `FETCH`) is scheduled. This records the explicit scope boundary rather than leaving the items ambiguous.
- 2026-12-25 — cursor streaming — promoted from post-v1. Eligible plain single-statement SELECTs now run via `run_streaming`: implicit transaction when idle, `DECLARE ... CURSOR`, chunked `FETCH FORWARD` (5000 rows default), `ResultChunk` progress events rendered incrementally, existing 50k cap with truncation marker, rollback/cleanup on errors, position remapped to the user query. `run()` uses the same cursor path with a no-op callback so CLI/meta/catalog queries remain consistent; a per-connection async query lock prevents interleaving. Multi-statement and non-SELECT statements keep `simple_query`. No new crates; `COPY` remains the full-export path.
