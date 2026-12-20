# AGENTS.md — pgx engineering rules

Extracted from sections 1–7 of the master plan. Full plan:
[`Master Plan Helix-style Postgres TUI in Rust (pgx).md`](Master%20Plan%20Helix-style%20Postgres%20TUI%20in%20Rust%20(pgx).md).
Decisions: [`docs/DECISIONS.md`](docs/DECISIONS.md).

## 1. Vision and non-goals

**Vision:** open a terminal, type `pgx postgres://...`, and have a fast modal editor, a results grid, a schema tree, autocomplete, history and export, all without leaving the keyboard.

**Non-goals (v1):** SSH tunnels, ER diagrams, multi-database dashboards, plugin system, wrapping the real `psql` binary, macOS and Windows support (Linux only, no portability layers), multi-cursor editing.

**Principles:** small dependency tree, UI never blocks on the network, every feature reachable by keyboard and mouse, sane defaults with zero config required, single Linux-only binary (x86_64 and aarch64, static musl build preferred).

> Locked by the user: name `pgx`, personal use, glibc, Arch Linux only. Static musl and `.deb` are not targets.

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
