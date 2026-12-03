# Master Plan: Helix-style Postgres TUI in Rust (working name `pgx`)

A minimalist, fast, keyboard-first (plus mouse) terminal client for PostgreSQL, built for daily driving: debug, inspect, develop. This doc is both the plan and the master prompt for AI coding agents.

## 0. How to use this doc with an AI agent

1. Save sections 1 to 7 as `AGENTS.md` (or `CLAUDE.md`) in the repo root. The agent reads it every session.
2. Work **one milestone per session** (section 8). Paste the milestone block plus the prompt template from section 10.
3. Never let the agent do two milestones at once. Merge only when the acceptance criteria pass.
4. Keep `docs/DECISIONS.md` as a running log. Every time the agent makes a non-obvious choice, it appends one line there.

## 1. Vision and non-goals

**Vision:** open a terminal, type `pgx postgres://...`, and have a fast modal editor, a results grid, a schema tree, autocomplete, history and export, all without leaving the keyboard.

**Non-goals (v1):** SSH tunnels, ER diagrams, multi-database dashboards, plugin system, wrapping the real `psql` binary, macOS and Windows support (Linux only, no portability layers), multi-cursor editing.

**Principles:** small dependency tree, UI never blocks on the network, every feature reachable by keyboard and mouse, sane defaults with zero config required, single Linux-only binary (x86\_64 and aarch64, static musl build preferred).

## 2. Locked decisions (change only deliberately)

| Area | Decision |
| --- | --- |
| DB access | Native `tokio-postgres`, no libpq, no psql subprocess. Implement the common psql backslash commands natively over `pg_catalog` queries. |
| Query protocol | `simple_query` for user SQL (matches psql: text results, multiple statements, NULL vs empty string preserved). Typed/extended protocol only for internal catalog queries. |
| TLS | `rustls` via `tokio-postgres-rustls`; honour `sslmode` in URL. |
| UI | `ratatui` + `crossterm` (mouse, bracketed paste, resize). |
| Text engine | Own minimal engine on `ropey`: selection-first, Helix-style modes. Do NOT depend on `helix-core` (unstable API). |
| Fuzzy matching | `nucleo-matcher` (same as Helix). |
| Config | TOML (`serde` + `toml`), in `$XDG_CONFIG_HOME/pgx/config.toml`. Optional. |
| History | Append-only JSONL file with dedupe, loaded into memory. No SQLite in v1. |
| Async | `tokio`, single UI task owning all state; DB work in spawned tasks that send messages back. |
| Errors | `anyhow` in the binary, `thiserror` in library crates. No `unwrap` outside tests. |
| Testing | Unit tests for engine, snapshot tests (`insta`) with ratatui `TestBackend`, integration tests against a real Postgres (docker or `testcontainers`). |

## 3. Architecture

Cargo workspace:

- `pgx-edit`: buffer (ropey), selections, modes, motions, undo tree/stack, keymap trie. Pure logic, zero UI or DB dependencies, heavily unit tested.
- `pgx-db`: connection config/URL/`.pgpass`/env, execution, statement splitter, cancellation, catalog introspection, COPY, result model.
- `pgx-ui`: ratatui widgets (editor view, table grid, tree, popup, picker, status line, command line).
- `pgx` (bin): app state, event loop, action dispatch, config, wiring.

**Event loop:** one `Action` enum. Inputs (key, mouse, resize, DB event, timer) become `Action`s, a reducer mutates `AppState`, the UI renders from state. DB tasks never touch UI state; they send `DbEvent` over an `mpsc` channel. Redraw only when dirty.

**Result model:** `ResultSet { columns: Vec<String>, rows: Vec<Vec<Option<String>>>, command_tag, elapsed, truncated: bool }`. Hard cap on in-memory rows (default 50k, configurable) with a visible `truncated` marker and a one-key action to export the full result via `COPY (...) TO STDOUT`.

## 4. UX spec

**Layout:** left schema tree (toggleable), top editor, bottom results, status line, command line. Panes resize by mouse drag and keys.

**Modes (Helix-like):** Normal, Insert, Select, Command (`:`), Picker, plus a Results-grid focus. Selection-first: motion moves/extends selection, then an operator acts on it (`w` then `d`).

**Core keys (v1 subset):**

- Motions: `h j k l`, `w b e`, `0`-style `gh gl`, `gg ge`, `f/t` + char, `%` select all, `x` select line, `;` collapse, `v` select mode.
- Edit: `i a I A o O`, `d c y p P`, `u U` undo/redo, `>` `<` indent, `~` case, `.` is NOT required in v1.
- Search: `/`, `n N` in editor and results.
- Pane focus: `Ctrl-w` + `h j k l` (Helix style), or click.
- Run: `Ctrl-Enter` where the terminal supports it, always `Alt-Enter` and `<space>r`. Runs the selection if any, else the statement under the cursor (split on `;` respecting quotes, dollar-quoting, comments). `<space>R` runs the whole buffer.
- Space menu (`<space>`) with a which-key popup: `t` tables/tree, `h` history, `e` export, `c` connections, `s` snippets, `x` toggle expanded, `?` help.
- `:` commands: `:run`, `:cancel`, `:export csv path`, `:connect`, `:theme`, `:set`, `:q`. Lines starting with `\` in the editor are psql meta-commands.

**Mouse (hybrid requirement):** click to place cursor, drag to select, double click selects word, wheel scrolls the pane under the pointer, click a table row/cell to select, drag column borders to resize, click tree nodes to expand, click pane to focus, right-click opens a small context menu (copy cell/row, export). Shift-drag falls back to terminal-native selection.

**Results grid:** virtualized rendering; `hjkl` cell nav, `gg/G`, `0/$`, `y` copy cell, `Y` copy row, `Enter` inspect cell in a popup (auto pretty-print JSON/JSONB), `/` search, `s` client-side sort on loaded rows, `x` expanded (`\x` style) mode, `f` freeze first column, NULL rendered distinctly, numbers right-aligned (heuristic: all non-null values parse as numeric, since `simple_query` gives no type OIDs; optionally `PREPARE`-describe single statements for real types later).

**Schema browser:** tree schemas > tables / views / matviews / functions / sequences / types > columns / indexes / constraints / triggers. `/` fuzzy filter, `Enter` shows `\d+`-style detail in the results pane, `s` inserts `SELECT * FROM x LIMIT 100` into the editor, `r` refreshes cache.

**Autocomplete:** triggered on typing and via `Ctrl-x`. Context-aware: keywords, schemas, tables after `FROM/JOIN`, columns after alias resolution (lightweight scan of the current statement's FROM clause, not a full parser), functions, `schema.` dot completion. Catalog cache loaded in background on connect, refreshed on DDL or manually.

**History and snippets:** every executed statement saved (dedupe, per-connection tag, timestamp, duration, success). Fuzzy picker with preview. Pinned snippets in `snippets.toml`.

**Export and pager:** formats csv, tsv, json, ndjson, markdown, SQL `INSERT`. Targets: file, clipboard (`arboard`, with OSC 52 fallback for SSH, covering both Wayland and X11). Full-result export re-runs via `COPY (query) TO STDOUT` streaming straight to disk. Built-in pager for long text output (EXPLAIN, function bodies, `\x` rows): scroll, search, wrap toggle.

## 5. psql compatibility (native implementations)

- **Tier 1 (M6):** `\l`, `\c`, `\dt`, `\dv`, `\dm`, `\di`, `\ds`, `\dn`, `\df`, `\du`, `\d name`, `\d+ name`, `\x`, `\timing`, `\conninfo`, `\q`, `\?`, `\g`, `\gx`, `\set`/`\unset` with `:var` interpolation, `\echo`.
- **Tier 2 (M9):** `\copy` (client-side via `copy_out`/`copy_in`), `\o`, `\i`, `\watch N`, `\pset` (format, null, border subset), `\e` (open `$EDITOR`).
- **Out of scope:** `\gset` conditionals (`\if`), large objects, `\password`.
- Support `-c`, `-f`, and `PG*` env variables, `~/.pgpass`, `pg_service.conf`, and URL/keyword connection strings.

## 6. Known risks and issues (the agent must plan for these)

1. **Statement splitting:** needs a small hand-written lexer for `'...'`, `E'...'`, `$tag$...$tag$`, `"ident"`, `--`, nested `/* */`. Fuzz or table-test heavily. Do not use a regex.
2. **Huge results:** `simple_query` buffers everything. Mitigate with a row cap plus optional server-side cursor mode (`DECLARE ... CURSOR` inside a transaction, `FETCH` in chunks) for plain SELECTs, and `COPY` for export.
3. **Cancellation:** use `CancelToken` and make `Ctrl-c` cancel the running query first, quit only when idle. Must work over TLS.
4. **Long-running UI:** UI thread must stay under about 16 ms per frame; never `await` DB inside the reducer.
5. **Terminal hygiene:** restore raw mode, alt screen and mouse capture on panic, on `SIGTERM`, and on error exit (install a panic hook early, in M1).
6. **Unicode:** use `unicode-width` and `unicode-segmentation`; wide chars and combining marks must not break column alignment or cursor positions.
7. **Huge cells:** truncate display with an ellipsis, keep the full value for inspect/copy, cap very large values (default 1 MB) with a notice.
8. **Errors with position:** Postgres returns a character position; render a caret/underline in the editor at that offset (offset is in characters of the executed statement, map back to the buffer).
9. **Transaction state:** show `idle / in transaction / failed` in the status line (from the ReadyForQuery status). Warn on quit with an open transaction.
10. **Dangerous statements:** optional guard prompting for `UPDATE`/`DELETE` without `WHERE`, `DROP`, `TRUNCATE`; plus a `--read-only` flag (`SET default_transaction_read_only = on`).
11. **Connection loss:** detect, show clearly, offer reconnect with `Enter`, keep the buffer intact.
12. **Passwords:** never log connection strings with passwords; mask in UI and history.
13. **Terminal quirks:** `Ctrl-Enter` often unavailable (hence `Alt-Enter`); bracketed paste must be handled as one insert; mouse protocol differences across terminals; test in at least kitty, wezterm, alacritty, foot, GNOME Terminal and tmux (X11 and Wayland).
14. **LISTEN/NOTIFY:** surface notifications in a status toast (nice-to-have, M10).
15. **Scope creep:** anything not in a milestone goes to `docs/BACKLOG.md`, not into the current PR.

## 7. Engineering rules for the agent

- Keep each milestone in small commits; the build must stay green (`cargo fmt`, `cargo clippy -D warnings`, `cargo test`).
- Prefer boring code and few dependencies; justify any new crate in `docs/DECISIONS.md`.
- Pure logic lives in `pgx-edit` / `pgx-db` with tests; `pgx-ui` stays thin.
- Every keybinding goes through the keymap table (data, not scattered `match` arms) so it is remappable and shown in help and the which-key popup.
- Add snapshot tests for each new widget state.
- Do not invent features, keys or crates not listed here; ask when the spec is ambiguous.
- Performance budget: startup under 100 ms to first frame; scroll 100k loaded rows smoothly; typing latency imperceptible.

## 8. Milestones

**M0: Scaffold.** Workspace, CI (fmt, clippy, test, build on Linux x86\_64 and aarch64), `AGENTS.md`, `docs/`, Postgres docker-compose for tests, license, README stub. *Done when:* `cargo test` passes in CI and a hello-world TUI starts and quits.

**M1: Terminal shell.** Event loop, `Action` reducer, layout with three panes, status line, command line, resize, panic-safe terminal restore, config loading with defaults, theme struct (Helix-like theme TOML subset). *Done when:* panes render, focus switches by key and mouse, a forced panic leaves the terminal usable.

**M2: Editor engine.** Rope buffer, selection model, Normal/Insert/Select modes, motions and operators from section 4, undo/redo, registers (yank, system clipboard), keymap trie with which-key popup, mouse cursor/selection/scroll, bracketed paste, basic SQL syntax highlighting via a simple lexer. *Done when:* a 200-case table-driven test suite on motions/operators passes and the editor is comfortable for real SQL editing.

**M3: Connect and run.** URL/env/pgpass parsing, TLS, connect screen/CLI, statement splitter, run statement/selection/buffer, multi result sets, status tag, timing, cancel, error caret, transaction indicator, reconnect. *Done when:* integration tests run mixed multi-statement scripts and cancel `pg_sleep(30)` within 200 ms.

**M4: Results grid.** Virtualized table, column sizing, NULL styling, numeric alignment, cell nav, mouse selection/resize/scroll, expanded mode, cell inspector with JSON pretty print, copy cell/row, search, sort, row cap with truncation notice. *Done when:* 100k rows scroll smoothly and snapshot tests cover all states.

**M5: Schema browser.** Catalog queries, tree widget, lazy loading, fuzzy filter, detail view (columns, types, defaults, indexes, constraints, FKs, size), `SELECT *` insertion, refresh. *Done when:* works on a database with 5k+ tables without lag.

**M6: psql compat tier 1.** Meta-command parser, all Tier 1 commands, `:var` interpolation, `-c` / `-f` CLI modes, `PG*` env. *Done when:* output of `\d+` and `\dt` matches psql semantically on a fixture database.

**M7: Autocomplete.** Catalog cache, FROM-clause alias scanner, popup widget, fuzzy ranking, schema-qualified and column completion, background refresh. *Done when:* a documented list of 30 completion scenarios passes as tests.

**M8: History and snippets.** JSONL history, fuzzy picker with preview, per-connection filtering, pinned snippets, multiple editor buffers/tabs. *Done when:* history survives restarts and handles 100k entries quickly.

**M9: Export, pager, psql tier 2.** All export formats, clipboard with OSC 52 fallback, streaming `COPY` export, pager, `\copy`, `\o`, `\i`, `\watch`, `\pset` subset, `\e`. *Done when:* a 5M-row table exports to CSV in constant memory.

**M10: Polish and release.** EXPLAIN / EXPLAIN ANALYZE viewer (readable plan, slowest node highlighted), `LISTEN`/`NOTIFY` toasts, danger guards and read-only mode, theme gallery, help screen generated from the keymap, man page, shell completions, release binaries (linux x86\_64/aarch64, static musl), AUR package, .deb. *Done when:* a fresh user can install and be productive in 5 minutes.

## 9. Post-v1 backlog (do not build yet)

Multi-cursor, SSH tunnel, saved connection manager with keyring, schema diff, query plan history, tree-sitter based highlighting, macros, LSP bridge for SQL, plugin API.

## 10. Prompt template per milestone

```
Role: senior Rust engineer working in this repo. Read AGENTS.md and docs/DECISIONS.md first.
Task: implement milestone <Mx> from the plan, nothing beyond it.
Steps: 1) restate the acceptance criteria and list files you will touch,
2) write tests first for pure logic, 3) implement in small commits,
4) run fmt, clippy -D warnings, tests, 5) report what is done, what is
deferred (add to docs/BACKLOG.md), and any decision you made.
Constraints: follow the locked decisions, add no unlisted dependencies
without justification, no unwrap outside tests, keep UI non-blocking.
If something in the spec is ambiguous, stop and ask me one concise question.
```

## 11. Open decisions to confirm

1. Final project name and license.
2. Linux only (decided): static musl or glibc binary? Which distros do you want packaged first?
3. Keep `Alt-Enter` / `<space>r` as run keys, or do you want a different one?
4. Do you want a Helix theme file importer in v1 or just built-in themes?
5. Any AI features inside the tool itself (e.g. natural-language to SQL), or only AI used to build it? Currently: not included.
