# pgx usage test spec

Interactive usage cases for the `pgx` TUI and CLI, every behavior the app
promises end to end. `spec/SPEC.md` + `spec/cases/` remain the automated CLI
contract; this file covers the full usage surface, manual and automated.

## Markers

- `[auto]` — covered (or coverable) by `cargo test`: unit, snapshot or live.
- `[manual]` — needs a terminal session (tmux, foot, or real WM).
- `[gap]` — expected by `AGENTS.md` but not implemented/verified yet.

## Environment

- Build: `cargo build --workspace`.
- Test DB: `docker compose up -d db`, container `pgx_test_db` (user `pgx`,
  pass `pgx`, db `pgx_test`). Confirm the mapped port; this workstation maps
  it to **55432**, not 5432.
- Live URL: `PGX_TEST_URL=postgres://pgx:pgx@localhost:55432/pgx_test`.
- Automated run: `PGX_TEST_URL=... cargo test --workspace --no-fail-fast`.
- Manual session:
  `tmux new-session -d -s pgx -x 140 -y 45 'target/debug/pgx $PGX_TEST_URL'`,
  then `tmux send-keys -t pgx ...` and `tmux capture-pane -t pgx -p`.
- Keys start in **Normal** mode; send `i` first to type SQL text.

## 1. Connection (CONN)

- **CONN-01** [auto: smoke] `pgx postgres://pgx:pgx@localhost:55432/pgx_test`
  → connects, tree loads schemas, status shows URL with `:***@`.
- **CONN-02** [manual] no URL, `PGHOST/PGPORT/PGUSER/PGPASSWORD/PGDATABASE` set
  → connects using env; defaults: user `$USER`/`postgres`, db=user, port 5432.
- **CONN-03** [auto] URL without password + matching `~/.pgpass` line → password
  filled; `*` wildcards match host/port/db/user.
- **CONN-04** [auto] `?sslmode=disable|prefer|require|verify-full` parsed;
  unknown value rejected with error, not panic.
- **CONN-05** [auto: CLI cases] malformed URL (no `postgres://` prefix) → clear
  `InvalidConnection` error, non-zero exit in CLI.
- **CONN-06** [auto: smoke] wrong password → `password authentication failed`
  surfaced; password never printed.
- **CONN-07** [manual] unreachable host/port → clear connect error, UI usable
  (no hang, no panic).
- **CONN-08** [manual] missing database → clear FATAL message.
- **CONN-09** [manual] `:connect <url>` switches connection; tree reloads,
  status shows new masked URL; history entries tagged with new connection.
- **CONN-10** [manual] `\c <db|url>` switches connection (uses same path as
  `:connect`); `\c` with no arg → usage message.
- **CONN-11** [manual] kill DB mid-session → connection-lost banner shown;
  buffer intact; `Enter` reconnects; tree/results state consistent.
- **CONN-12** [manual] after reconnect nothing re-runs automatically; next run
  works.
- **CONN-13** [auto] keyword connection string (`host=... user=... dbname=...`)
  parsed by `from_url`; malformed input rejected.
- **CONN-14** [auto] `pg_service.conf` lookup (`service=`/`PGSERVICE`,
  `PGSERVICEFILE`/`~/.pg_service.conf`) implemented and parsed.

## 2. CLI modes (CLI)

- **CLI-01** [auto: spec/cases] `-c "select 1"` prints result, exit 0.
- **CLI-02** [auto: file-script] `-f script.sql` runs all statements in order,
  exit 0.
- **CLI-03** [auto: missing-file] `-f missing.sql` → non-zero exit, stderr.
- **CLI-04** [auto: bad-flag] unknown flag → non-zero exit.
- **CLI-05** [auto] `-c` without value → argument error, non-zero exit.
- **CLI-06** [auto: read-only-write] `--read-only` rejects writes (client-side
  check before sending), exit non-zero; `select` still runs.
- **CLI-07** [manual] failed SQL → error printed, non-zero exit.
- **CLI-08** [manual] `-c "select 1; select 2"` executes all statements.
- **CLI-09** [manual] position arguments: URL + `-c`/`-f` combined.
- **CLI-10** [manual] CLI output does not contain URL password.

## 3. Editor (EDIT)

- **EDIT-01** [auto] starts in Normal; `i` enters Insert; `Esc` returns Normal.
- **EDIT-02** [auto] `h j k l` and arrows move; selection-first: motion extends
  selection, next operator acts on it.
- **EDIT-03** [auto] `w b e` word motions across punctuation/whitespace.
- **EDIT-04** [auto] `gh gl` line start/end; `gg ge` buffer start/end.
- **EDIT-05** [auto] `f/t/F/T` + char find/till forward/back.
- **EDIT-06** [auto] `%` select all, `x` select line, `;` collapse selection to
  cursor.
- **EDIT-07** [auto] `v` enters Select mode; motions extend selection.
- **EDIT-08** [auto] `d` delete and `c` change selected range (change enters
  Insert); `y` yank; `p`/`P` paste after/before.
- **EDIT-09** [auto] `i a I A` enter Insert before/after/line start/line end;
  `o O` open line below/above in Insert.
- **EDIT-10** [auto] `>` `<` indent/outdent selected lines; `Tab` in Insert
  inserts two spaces.
- **EDIT-11** [auto] `~` swaps case of selection.
- **EDIT-12** [auto] `u` undo / `U` redo; undo restores text, selection and mode
  per unit tests.
- **EDIT-13** [auto] `/` search prompt, Enter finds next (case-insensitive,
  wraps); `n`/`N` next/prev; missing match reports.
- **EDIT-14** [manual] Insert-mode `Enter`, `Backspace`, `Delete` behave
  normally at buffer start/end/empty buffer (no panic).
- **EDIT-15** [manual] bracketed paste of multi-line SQL inserts the whole text
  once; no keymap execution, no autocomplete popup.
- **EDIT-16** [manual] `Ctrl-x` in Insert opens completion popup; Up/Down move
  selection; `Tab`/`Enter` accept; `Esc` closes; while open, keys are consumed
  by popup only for navigation/accept.
- **EDIT-17** [manual] completion contexts: SQL keywords; tables after
  `FROM`/`JOIN`; columns after alias resolution; schema dot `schema.` lists
  relations; functions.
- **EDIT-18** [manual] typing while popup is open re-ranks candidates; moving
  out of context closes popup.
- **EDIT-19** [auto] `:` inside Insert inserts a literal colon; `now()::date`
  works (`colon_in_insert_mode_is_text_not_command`).
- **EDIT-20** [manual] `?` in Insert inserts `?`; in Normal opens Help.
- **EDIT-21** [manual] empty buffer + motions/operators does not panic.
- **EDIT-22** [manual] multi-line buffer: cursor column clamps on shorter line;
  newline inside selection handled.
- **EDIT-23** [manual] `x` / line selection + `d` on final line without newline
  leaves valid buffer.
- **EDIT-24** [auto] autocomplete `Ctrl-x` outside Insert does not open popup.

## 4. Running queries (RUN)

- **RUN-01** [manual] `Alt-Enter` runs selection if present, else statement
  under cursor.
- **RUN-02** [manual] `Space r` same as RUN-01; `Space R` runs whole buffer;
  `:run` runs selection/stmt; `:run all` (or `:run buffer`) runs whole buffer.
- **RUN-03** [manual] multi-statement buffer: only the statement under cursor
  is sent; other statements untouched.
- **RUN-04** [auto] splitter: `;` inside `'...'` and `E'...'` with escaped
  quotes does not split.
- **RUN-05** [auto] splitter: `$tag$...$tag$`, `--` comments and nested
  `/* /* */ */` do not split; `"ident"` quote handling.
- **RUN-06** [auto] splitter: comments/whitespace-only statements skipped;
  statement boundaries preserved for caret mapping.
- **RUN-07** [manual] empty buffer or comment-only run → nothing executed, no
  error.
- **RUN-08** [manual] successful SELECT shows columns, rows, command tag,
  elapsed time and row count in status.
- **RUN-09** [manual] INSERT/UPDATE/DELETE shows command tag (`INSERT 0 1`),
  no grid rows crash.
- **RUN-10** [manual] SQL error shows message; caret/underline at error
  position in editor (character offset of executed statement mapped back).
- **RUN-11** [manual] error in second statement maps caret inside that
  statement, not statement 1's start.
- **RUN-12** [manual] one run returning multiple result sets: all sets render
  as one scrollable stack with section headers; `[`/`]` jump active blocks and
  reset grid scroll/sort without losing other sets; `z` folds the active block.
- **RUN-13** [manual] NULL renders distinctly (dim marker), empty string
  renders differently from NULL.
- **RUN-14** [manual] numeric columns right-aligned (heuristic: all non-null
  values parse numeric); text left-aligned; mixed left-aligned.
- **RUN-15** [manual] result over 50,000 rows: grid holds cap, truncated marker
  visible.
- **RUN-16** [manual] cell over 1 MB: display truncated with ellipsis/notice;
  full value retained for inspect/copy/export.
- **RUN-17** [auto: integration] `Ctrl-c` cancels running `pg_sleep` under
  200 ms; `CancelToken` works.
- **RUN-18** [manual] `Ctrl-c` while idle quits; while running first cancels,
  does not quit.
- **RUN-19** [manual] `:cancel` while running sets `cancelling`; when idle
  reports `nothing running`.
- **RUN-20** [manual] while query runs, UI still redraws/scrolls (<16 ms
  frame); status shows running state.
- **RUN-21** [manual] run again while a query is in flight: no overlapping
  writes, state stays consistent.
- **RUN-22** [manual] lines starting with `\` in editor run as psql meta
  commands.
- **RUN-23** [manual] `timeout`/huge query then cancel: connection reusable
  for next query.

## 5. Results grid (GRID)

- **GRID-01** [manual] focus via `Ctrl-w j` or click; status focus label
  changes.
- **GRID-02** [manual] `h j k l` move active cell; visible selection highlight
  follows; scrolling keeps cell on screen.
- **GRID-03** [manual] `gg` first row / `G` last row; `0` first column / `$`
  last column.
- **GRID-04** [manual] `s` sorts by current column ascending/descending; NULL
  order deterministic; unsort restores original order (or cycles).
- **GRID-05** [manual] `/` grid search; Enter jumps to next match; `n`/`N`
  next/prev; `Esc` cancels/clears search.
- **GRID-06** [manual] `x` toggles expanded (`\x`) row-per-line view; toggle
  back restores grid; `\x` meta command shares the state.
- **GRID-07** [manual] `f` freezes/unfreezes first column; horizontal scroll
  keeps frozen column visible.
- **GRID-08** [manual] `y` copies current cell to clipboard; `Y` copies row;
  status confirms what was copied.
- **GRID-09** [manual] copy without clipboard daemon (simulate SSH) emits OSC
  52 fallback; terminal receives it.
- **GRID-10** [manual] `Enter` inspects cell in popup/pager; JSON/JSONB
  auto-pretty-printed; long values scrollable; Esc closes.
- **GRID-11** [manual] double-click cell opens inspect; single click selects
  cell.
- **GRID-12** [manual] `E` exports CSV to default `export.csv`; status reports
  row count and path; file contents valid CSV.
- **GRID-13** [manual] `P` opens pager with current result/expanded text.
- **GRID-14** [manual] right-click opens context menu at pointer: copy cell,
  copy row, inspect cell, export CSV; `j/k` move, Enter accepts, Esc/q closes.
- **GRID-15** [manual] drag column border resizes column; layout updates.
- **GRID-16** [manual] wheel scrolls only pane under pointer (results, editor,
  tree).
- **GRID-17** [manual] zero-row SELECT shows headers/empty grid, no crash.
- **GRID-18** [manual] fresh start shows `No results`.
- **GRID-19** [manual] very wide cell shows ellipsis in grid; full value on
  inspect/export.
- **GRID-20** [manual] many columns: horizontal scroll works; off-screen
  columns reachable.

## 6. Schema tree (TREE)

- **TREE-01** [auto: catalog_live] after connect tree loads namespaces and
  relations (tables, views, matviews, functions, sequences, types).
- **TREE-02** [manual] `Ctrl-w h` or click focuses tree.
- **TREE-03** [manual] `j/k` move selection; `gg`/`G` top/bottom.
- **TREE-04** [manual] `l`/click expands node; `h`/`x` collapses; leaf nodes
  show detail on Enter.
- **TREE-05** [auto: meta_live] `Enter` or `d` on relation shows `\d+`-style
  detail in results pane; unknown relation gives clear error.
- **TREE-06** [manual] `/` opens fuzzy filter; typing narrows; `Esc` cancels;
  `Enter` submits.
- **TREE-07** [auto] filter keeps ancestors of matches; zero matches → empty
  tree, no panic.
- **TREE-08** [auto] `s` inserts `SELECT * FROM <ident> LIMIT 100` into editor;
  identifiers with uppercase/spaces/quotes are quoted correctly.
- **TREE-09** [manual] `r` refreshes catalog; a newly created table appears.
- **TREE-10** [auto: catalog_live] 5,000-table schema lists/bench within
  budget.
- **TREE-11** [manual] tree toggle/width resize; layout survives redraw.
- **TREE-12** [manual] expanding a node does not trigger a DB query on the UI
  thread (UI stays responsive).

## 7. Command line (CMD)

- **CMD-01** [manual] `:` in Normal opens command line empty, mode Command.
- **CMD-02** [manual] `Esc` cancels command mode back to Normal; Backspace
  edits; Enter submits and returns to Normal.
- **CMD-03** [auto] `:q` / `:quit` quits.
- **CMD-04** [manual] `:run` runs selection/statement; `:run all` runs buffer.
- **CMD-05** [manual] `:cancel` behaves per RUN-19.
- **CMD-06** [manual] `:export` defaults csv + `export.csv`; `:export json out.json`;
  unknown format falls back to csv; path with spaces not mangled beyond split.
- **CMD-07** [manual] `:connect <url>` switches; `:connect` empty → usage.
- **CMD-08** [manual] `:listen a,b` subscribes; `:listen` empty → usage.
- **CMD-09** [manual] `:theme` prints current; `:theme petrol` or
  `:theme terminal` (ANSI terminal palette, alias `auto`) switches;
  unknown name falls back default without error state.
- **CMD-10** [manual] `:set read-only on|off` (alias `readonly`), `:expand on|off`
  (alias `expanded`), `:wrap on|off` toggle; status confirms; bad value →
  unknown setting or usage, no panic.
- **CMD-11** [manual] `:help` opens Help overlay.
- **CMD-12** [manual] unknown verb → `unknown command: x`; state resets.
- **CMD-13** [manual] `:set` with missing key/value shows usage.

## 8. Space menu and which-key (MENU)

- **MENU-01** [manual] `Space` in Normal opens which-key menu listing:
  `r R t h s n w e c x ? p 1-9`.
- **MENU-02** [manual] menu entries: `r` run stmt, `R` run buffer, `t` focus
  tree, `h` history picker, `s` snippets picker.
- **MENU-03** [manual] `n` new tab, `w` close tab, `1-9` switch tab, `p` pager.
- **MENU-04** [manual] `e` export CSV, `c` conninfo, `x` toggle expanded, `?`
  help.
- **MENU-05** [manual] unbound second key closes menu, no action.
- **MENU-06** [manual] `Space` in Insert inserts a literal space (menu not
  opened); paste containing spaces unaffected.
- **MENU-07** [auto] partial normal prefix (`g`, `f`) shows which-key with
  command labels; completes on next key.
- **MENU-08** [manual] `Esc` cancels pending prefix/menu.

## 9. Tabs (TAB)

- **TAB-01** [manual] `Space n` creates new tab with empty buffer; toast
  `tab created`.
- **TAB-02** [manual] `Space w` closes current tab; no panic on last tab.
- **TAB-03** [manual] `1-9` switches tabs; each tab keeps its own buffer/cursor.
- **TAB-04** [manual] tab titles strip shows buffers; active tab highlighted;
  switching redraws editor content.
- **TAB-05** [manual] closing active tab focuses neighbor; results pane stays
  consistent.
- **TAB-06** [manual] `:open` / `:open <path>` / `:write [path]` support
  file-backed buffers; `:rename` names tabs; `:recent` reopens recent files.

## 10. History (HIST)

- **HIST-01** [manual] every executed statement is saved: SQL, connection tag,
  timestamp, duration, success; failures recorded too.
- **HIST-02** [auto] dedupe by `(sql, connection)`: rerun moves entry to front.
- **HIST-03** [auto] dedupe is per connection; entries filter by current
  connection (`for_connection`).
- **HIST-04** [auto: history_live] history survives restart (JSONL reload).
- **HIST-05** [auto] malformed JSONL lines skipped; valid lines load.
- **HIST-06** [auto] history caps at max entries, drops oldest.
- **HIST-07** [auto: history_live] URL passwords and `password=...` clauses
  masked before disk; raw password never reaches the file.
- **HIST-08** [manual] `Space h`/`:history` opens picker; fuzzy filter; preview
  shows SQL; Enter inserts into editor (does not auto-run).
- **HIST-09** [manual] picker Up/Down move, Tab accepts, Esc cancels; empty
  history is inert, no crash.
- **HIST-10** [auto] 100,000-item picker filter stays fast.
- **HIST-11** [negative] history file is local only — no network/DB meta copy.

## 11. Snippets (SNIP)

- **SNIP-01** [auto] `snippets.toml` loaded from `$XDG_CONFIG_HOME/pgx/`
  (fallback `~/.config/pgx/`); missing file → empty list.
- **SNIP-02** [auto] parses snippets with optional description; empty table ok.
- **SNIP-03** [manual] `Space s` picker; fuzzy filter; Enter inserts into editor.
- **SNIP-04** [manual] invalid snippets TOML → empty/error state, no crash.
- **SNIP-05** [manual] snippet with multi-line SQL inserts with indentation.

## 12. Pager (PAGER)

- **PAGER-01** [manual] open via `P`, `Space p`, or long/cell/EXPLAIN output
  from results/inspect.
- **PAGER-02** [manual] `j/k`/arrows scroll; `d`/`u` scroll 10 lines.
- **PAGER-03** [manual] `g`/`G` jump top/bottom.
- **PAGER-04** [manual] `/` search inside pager; Enter submits; `n`/`N`
  next/prev; Esc cancels search input.
- **PAGER-05** [manual] `w` toggles wrap; long lines readable both ways.
- **PAGER-06** [manual] `q`/Esc closes pager, restores prior focus and screen.
- **PAGER-07** [auto] 10 MB pager scrolls fast (unit perf test).
- **PAGER-08** [manual] search with no match reports, doesn't hang.

## 13. psql meta commands — Tier 1 (M1)

- **M1-01** [auto: meta_live] `\l` lists databases.
- **M1-02** [auto: meta_live] `\c db` / `\c <url>` switches connection;
  missing arg → `\c requires a connection string or database name`.
- **M1-03** [auto: meta_live] `\dt` tables, `\dv` views, `\dm` matviews.
- **M1-04** [auto: meta_live] `\di` indexes, `\ds` sequences, `\dn` schemas.
- **M1-05** [auto: meta_live] `\df` functions, `\du` roles.
- **M1-06** [auto: meta_live] `\d name` relation detail; `\d+ name` expanded
  detail; unknown name → clear error.
- **M1-07** [manual] `\x` toggles expanded output (same as grid `x`).
- **M1-08** [manual] `\timing` toggles timing display.
- **M1-09** [auto: meta_live] `\conninfo` shows connection info; password
  never present.
- **M1-10** [auto: meta_live] `\q` quits.
- **M1-11** [manual] `\?` lists the meta command help.
- **M1-12** [manual] `\g` re-runs the last tracked SQL; `\gx` also expands
  output (`\g` after SQL in the same batch does not double-run).
- **M1-13** [auto: meta_live] `\set var value` then `:var` interpolation in SQL.
- **M1-14** [auto] `\set` with no name errors `\set requires a name`; `\unset`
  likewise.
- **M1-15** [auto: meta_live] `\echo text` interpolates variables and never
  leaks passwords.
- **M1-16** [auto: meta_live] unknown `\cmd` reports clearly.
- **M1-17** [auto: meta_live] mixed script of meta + SQL runs in order.
- **M1-18** [auto] `\g` / `\gx` return `Outcome::Run(false/true)`; no previous
  query reports `\g: no previous query`.

## 14. psql meta commands — Tier 2 (M2)

- **M2-01** [manual] `\copy table from/to file` runs client-side via copy_in/out.
- **M2-02** [auto] `\copy` without COPY statement errors `\copy requires a COPY
  statement`.
- **M2-03** [manual] `\o file` redirects output; `\o` resets to normal output.
- **M2-04** [manual] `\i file` runs script in editor context; `\i` without path
  errors.
- **M2-05** [manual] `\watch [N]` runs once immediately then repeats every N
  seconds (default 2); Ctrl-c cancels; non-positive N errors.
- **M2-06** [auto] `\pset name value` sets format/null/border subset; missing
  args error `\pset requires name [value]`.
- **M2-07** [manual] `\e` opens `$EDITOR` for current buffer; returns edited
  text; missing `$EDITOR` handled.

## 15. Guard and safety (GUARD)

- **GUARD-01** [manual] `UPDATE t SET ...` without WHERE prompts confirmation.
- **GUARD-02** [manual] `DELETE FROM t` without WHERE prompts.
- **GUARD-03** [manual] `DROP ...` and `TRUNCATE ...` prompt.
- **GUARD-04** [manual] UPDATE/DELETE **with** WHERE runs immediately.
- **GUARD-05** [auto] keywords inside string literals, quoted identifiers or
  comments do not trigger guard.
- **GUARD-06** [manual] prompt: confirm runs statement; cancel discards; Enter
  path uses `RunConfirmed` when prompt pending.
- **GUARD-07** [manual] `--read-only` rejects INSERT/UPDATE/DELETE/DROP/CREATE/
  ALTER/TRUNCATE etc. client-side; SELECT allowed; server
  sets `default_transaction_read_only`.
- **GUARD-08** [manual] `:set read-only on` rejects writes in-session; status
  shows read-only; `:set read-only off` restores.
- **GUARD-09** [auto: meta_live] passwords masked in status, `\conninfo`,
  history, errors, toasts; never logged.

## 16. Transactions and state (TXN)

- **TXN-01** [manual] fresh connection status shows `idle`.
- **TXN-02** [manual] `BEGIN` then status shows `in transaction`; `COMMIT`
  returns `idle`.
- **TXN-03** [manual] error inside transaction → `failed` state; only
  ROLLBACK/COMMIT accepted until resolved.
- **TXN-04** [auto] quitting with open transaction warns once; second quit
  request exits (`quit_warns_once_with_open_transaction`).
- **TXN-05** [manual] connection loss state visible in status/banner.
- **TXN-06** [manual] status shows read-only flag state.

## 17. LISTEN/NOTIFY (NOTIFY)

- **NOTIFY-01** [manual] `:listen ch`; another session `NOTIFY ch, 'payload'` →
  toast appears with channel and payload.
- **NOTIFY-02** [manual] `:listen a,b` subscribes to both channels.
- **NOTIFY-03** [manual] `:listen` empty → usage message.
- **NOTIFY-04** [manual] notification toast does not steal editor focus and
  expires automatically.

## 18. Mouse (MOUSE)

- **MOUSE-01** [manual] click a pane focuses it; status focus updates.
- **MOUSE-02** [manual] click in editor places cursor; drag extends selection.
- **MOUSE-03** [manual] double-click editor selects word.
- **MOUSE-04** [manual] click results cell selects; double-click opens inspect.
- **MOUSE-05** [manual] right-click results opens context menu at pointer,
  selecting cell under it first.
- **MOUSE-06** [manual] wheel over editor/results/tree scrolls that pane only.
- **MOUSE-07** [manual] drag tree/editor border resizes panes (`ResizeTree`,
  `ResizeEditor`).
- **MOUSE-08** [manual] drag results column border resizes that column.
- **MOUSE-09** [manual] click tree node focuses tree and selects row;
  expand/collapse by keyboard still works.
- **MOUSE-10** [manual] shift-drag falls back to terminal-native selection.
- **MOUSE-11** [manual] right-click outside results does nothing adverse.
- **MOUSE-12** [manual] mouse capture released on quit/panic (terminal usable).

## 19. Configuration (CONF)

- **CONF-01** [auto] `$XDG_CONFIG_HOME/pgx/config.toml` parses `theme`,
  `tree_width`, `editor_height` (legacy alias `editor_width` accepted).
- **CONF-02** [auto] missing file → defaults (`vscode`, 0.20, 0.50).
- **CONF-03** [auto] invalid TOML → defaults, no panic.
- **CONF-04** [auto] partial config fills unspecified fields with defaults.
- **CONF-05** [auto] unknown theme name falls back to default theme.
- **CONF-06** [manual] `XDG_CONFIG_HOME` honored; else `~/.config/pgx/`.
- **CONF-07** [manual] layout values apply at startup (tree width, editor
  height split).
- **CONF-08** [manual] inside tmux/foot, default theme and layout render without
  glyph corruption.

## 20. Terminal hygiene (TERM)

- **TERM-01** [manual] trigger panic (F12 force-panic) → terminal restored (raw
  mode off, alt screen left, mouse off), error message visible.
- **TERM-02** [manual] `SIGTERM` while running → same cleanup.
- **TERM-03** [manual] normal `q`/Ctrl-c exit restores terminal and shell.
- **TERM-04** [manual] terminal resize redraws layout without artifacts.
- **TERM-05** [manual] bracketed paste inserts text as one block (see EDIT-15).
- **TERM-06** [manual] Alt-Enter works in tmux and foot where Ctrl-Enter may
  not be delivered.
- **TERM-07** [manual] mouse reporting enabled at start, disabled at exit.
- **TERM-08** [manual] F12 force-panic is test-only and not advertised in
  which-key/help.

## 21. Performance (PERF)

- **PERF-01** [manual] cold start to first frame under ~100 ms.
- **PERF-02** [auto] render draws 100k rows without walking them; scroll stays
  bounded.
- **PERF-03** [auto] 10k tree nodes render bounded; fuzzy filter fast.
- **PERF-04** [auto] tree/picker filter on 100k entries fast.
- **PERF-05** [auto: copy_live] 5M-row export streams in constant memory.
- **PERF-06** [manual] frame time stays under ~16 ms while a query runs.

## 22. Unicode (UNI)

- **UNI-01** [manual] CJK wide chars align columns in grid and editor.
- **UNI-02** [manual] combining marks do not shift cursor position.
- **UNI-03** [manual] emoji width handled; cursor movement across emoji sane.
- **UNI-04** [manual] `/` search matches non-ASCII text.
- **UNI-05** [auto] tree insert-select quotes non-ASCII/uppercase identifiers.

## 23. Known regressions (REG)

- **REG-01** [auto] fixed: `:` in Insert mode inserts text, not command line
  (`colon_in_insert_mode_is_text_not_command`).
- **REG-02** [auto] tree does not duplicate table nodes; detail constraints
  correct (M6 fix; covered by catalog/meta live tests).

## Out of scope

- SSH tunnels, ER diagrams, multi-database dashboards, plugin system, wrapping
  the real `psql`, macOS/Windows, static musl, `.deb`.
- `\gset` conditionals, large objects, `\password`.
- Multi-cursor editing, `.` repeat (not required in v1).
