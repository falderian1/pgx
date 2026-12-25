# Full TUI Testing Plan — Visual and Logic

Goal: catch regressions in both **what the app does** (state, keys, mouse,
async DB events, persistence) and **what the user sees** (layout, clipping,
focus, colour, themes, unicode alignment, overlays), and prove real-terminal
lifecycle safety. No new crates are needed: `insta`, `proptest`,
`portable-pty`, and `vt100` are already dev-dependencies.

## 1. Current baseline

| Layer | Existing coverage | Location |
| --- | --- | --- |
| Pure logic | Reducer, editor, splitter, meta, export, catalog, keymap, picker, theme, widget helpers | `pgx/src/action/tests.rs`, `pgx-*/src/*` unit tests |
| Cycle harness | One event -> actions -> reduce -> draw cycle, state assertions, screen text, `insta` snapshots, invariant checks | `pgx/src/tui_tests.rs` (`Harness`) |
| Widget rendering | `TestBackend` render + `insta` snapshots for results, tree, pager, pages, status, command line, context menu, schema map, layout, hints | `pgx-ui/src/*` |
| Property/fuzz | Random keys/mouse/resize/paste/tick sequences over two app fixtures and pages | `pgx/src/tui_tests.rs` proptest block |
| PTY smoke | Start/help/paste/resize/tiny/clean quit; forced-panic terminal restore | `pgx/tests/pty_e2e.rs` |
| Live DB | Query, cursor streaming, cancel, transaction, copy, meta, catalog, history against real Postgres, gated by `PGX_TEST_URL` | `pgx-db/tests/*_live.rs`, `integration.rs` |

Known gaps this plan closes:

- `Harness::screen()` captures text only; colour/style, focus indication, and
  contrast are not asserted.
- `Harness::snap` is used sparsely (~14 app snapshots); most screens have no
  visual golden and no narrow/tiny/large visual matrix.
- No all-theme render pass and no contrast check across theme tokens.
- PTY coverage is two tests: no mouse, signals, OSC52 raw output, CLI flags,
  `$EDITOR`, watch, or paste-during-modal cases.
- Live DB tests cover the DB crate, not a full TUI run with real `DbEvent`s.
- Proptest event vocabulary and page coverage are narrow; no per-cycle
  invariant for overlays/streaming/scroll extents beyond the current checks.
- No deliberate performance/latency guard and no manual terminal checklist.

## 2. Test layers and rules

1. **Unit / logic (`L1`)** — pure functions and reducers, no terminal. Fastest;
   assert exact state after each action.
2. **Cycle scenario (`L2`)** — `Harness`; exactly one input event per cycle,
   assert state and screen before the next event. Covers key routing, mouse
   routing, mode transitions, async event arrival order, geometry.
3. **Visual golden (`L3`)** — inside the same cycle harness or widget tests:
   whole-screen text snapshots plus targeted buffer-cell style assertions
   (foreground, background, modifier, cursor, highlighted region).
4. **PTY end-to-end (`L4`)** — real binary under `portable-pty`, parsed with
   `vt100`, checking raw terminal sequences and screen; covers what a
   `TestBackend` cannot: raw mode, alternate screen, resize ioctl, paste,
   mouse protocol, signals, exit codes.
5. **Live database (`L5`)** — real Postgres behind an env gate; feed real
   catalog/query/cursor/cancel/reconnect events into the app or drive via PTY.
6. **Manual hardware (`L6`)** — terminal emulators, Wayland/X11, clipboard,
   key/modifier quirks, true-colour rendering. Recorded in a checklist; never
   claimed as CI coverage.

Cycle rules:

- One event, one cycle, one assertion. A failure reports the cycle number and
  full screen.
- Async work is injected as explicit `DbEvent` / queued action at the cycle
  where it should arrive; never `sleep` in L1–L3.
- Use fixed fixtures, fixed locale/theme and isolated temp `HOME`/config;
  no timestamps, paths, hostnames, random IDs, or live clipboard in snapshots.
- Resize before the next event when testing layout, and test tiny sizes too.
- A bug found live or in PTY gets a minimal failing cycle test at the lowest
  layer that can reproduce it.

## 3. Logic coverage matrix

| Area | Required scenarios | Acceptance |
| --- | --- | --- |
| Editor and modes | Normal/Insert/Select/Casual; motions/operators; undo/redo; search `/ n N`; horizontal scroll; paste; unicode; empty buffer; mode switch and back | State and visible cursor/selection after every cycle |
| Keymap | Every global/pane/page/grid/tree binding; remapping; scopes; prefix/which-key; `KeyEventKind` press/repeat/release; help and `?` reflect live keymap | No binding routes to a dead action; remapped key works on the right surface only |
| Command/meta | `:` parsing/completion/errors; `\l \d \dt \dn` etc.; `\i \o \g \watch \copy \pset`; `\set` interpolation; nested include; `\q` | Deterministic outputs and redirect targets; errors leave editor/results consistent |
| Results grid | Multi-result sets; virtual scroll; sort/search/nav; `gg/G`, `0/$`; freeze/hide columns; inspect/expanded; copy cell/row/all; client search; null vs empty; numeric alignment; truncated cap; streaming chunks; export dialog | Grid index/top/scroll clamped; data unchanged except explicit edits; style for null/search/selection proven |
| Schema tree/map | Expand/collapse; filter; detail paging; refresh/DDL replacement; context actions; insert SELECT; schema graph modes/layout/open; empty and large catalog | Focus/selection preserved or reset per spec; stale catalog replaced in place |
| Pages and overlays | All main pages/tabs; help; space menu; command palette recents; pager scroll/search/wrap; history/snippets/settings; connection CRUD/form validation; export/copy wizard/danger confirm/snippet manager/keymap editor/macro manager/notifications | Every overlay opens, routes keys/mouse exclusively, closes/reopens, and preserves or restores prior focus |
| Async/DB sequencing | Connect -> banners -> connected/error; run -> 0..n chunks -> Results/Error/Cancelled; disconnect/reconnect roundtrip; notices/toasts; catalog loads; mixed-batch DDL; export done; stale session events ignored | No state from a previous connection/session leaks; `running` always clears on terminal event |
| Mouse/input routing | Click focus; double-click word; drag select/border resize; wheel per pane; right-click context menu; overlay absorption; paste target; hidden page key isolation | Coordinates outside panes are clamped; no click leaks to covered pane; clipboard changes only on explicit copy |
| Config/persistence | `\x` per connection; session restore; history dedupe; snippets file; keymap/theme/layout persistence; bad/missing/read-only config | Parse errors reported without panic; atomic/last-known-good fallback; secrets masked in UI/history |
| Safety guards | `UPDATE`/`DELETE` without `WHERE`; `DROP`/`TRUNCATE`; read-only rejection and server flag; error caret position; password masking | First confirm warns, second runs; read-only never executes write; caret offset mapped to buffer |
| Invariants/fuzz | Expanded strategies for all pages/modes/overlays, modifiers, key kinds, paste, wheel/drag, resize 0..200, streaming and DB events; assert every cycle | No panic and all invariants hold; failing seed/shrink promoted to scenario test |
| Performance | 100k loaded rows scroll/jump/search; typing latency; large catalog filter; cursor chunk append over cap | No unbounded state growth; generous non-flaky budget assertion in a dedicated non-default or nightly test |

## 4. Visual coverage matrix

### Sizes

Run key scenes at: `10x4`, `20x8`, `40x12` (narrow), `80x24` (standard),
`120x40` (wide), and `200x60` (large). Resize mid-scenario and resize back;
check the cycle immediately after resize.

### What visual tests must assert

- **Geometry and clipping:** no border/content drawn outside its pane; no
  overlap between panes, status line, and overlays; every pane reachable at
  tiny sizes; modal content scrolls or truncates with an ellipsis; long table
  detail wraps inside results pane; no panic at 0/1 dimensions.
- **Focus and state visibility:** focused pane vs inactive pane, active
  editor mode, cursor cell visible (normal and insert), selection vs search
  match vs highlighted row, error vs success vs warning, disabled action,
  loading/connecting, transaction state in status line, truncation marker,
  NULL rendered distinctly from empty string, numbers right-aligned.
- **Colour and theme:** every built-in/custom theme renders all main scenes;
  assert semantic tokens map to expected cells and compute contrast for text
  on background/selection/status/toast using the existing luminance helpers
  (normal text >= 4.5:1, large/accent >= 3:1 where applicable). States must
  remain distinguishable without colour (glyph/border/modifier fallback).
- **Unicode and widths:** CJK, emoji, combining marks, zero-width joiners,
  tabs, long unbroken cells, accented text; grid columns and cursor cells
  align to `unicode-width`; graphemes are not split at pane edges; scrollbar
  and gutter widths stay correct.
- **Overlay z-order:** modal/popover/context menu/which-key/palette/notification
  draw above panes, dim or occlude correctly, and leave no ghost cells after
  closing; mouse hit-testing matches drawn bounds.
- **Snapshot form:** prefer focused whole-screen snapshots (cycle-prefixed) for
  layout scenes and widget snapshots for small variants. Style-only details
  use cell assertions rather than text snapshots. Avoid giant fixture dumps
  that make diffs unreviewable.

### Golden scene checklist

Every scene gets logic assertions in L2 and a visual golden in L3:

1. Boot/no connection, connecting banner, connection error, reconnect banner.
2. Editor: empty, casual, Helix normal/insert/select, selection, search,
   autocomplete list + item detail, error underline/caret.
3. Space menu/which-key, help (multiple pages), command line/palette, notifications.
4. Results: single set, multiple stacked sets, sorted/searched/filtered,
   expanded `\x`, inspector, frozen/hidden columns, NULL/empty/numeric/
   truncated markers, dml row-count tag, error result column, huge/detail text.
5. Pager: long text, wrap off/on, search match, search no-match.
6. Schema tree expanded/filtered/detail, table detail wrapped, schema map
   modes, schema diff.
7. History, snippets, settings, connections list and edit form validation.
8. Export dialog, copy wizard, snippet manager/list/editor with placeholder
   fields, keymap editor, macro manager, danger confirmation, context menu.
9. Toasts (info/error/success/notice) at expiry boundary and stacking.
10. Each scene at standard, narrow and tiny size, and at least one scene per
    built-in theme + custom theme.

## 5. PTY / real-terminal coverage (`pgx/tests/pty_e2e.rs`)

Keep this layer small and high-signal; extend the existing `Session` helper.

| Test | Assertion |
| --- | --- |
| Clean start/quit | alt-screen enter/leave, raw mode leave, bracketed paste and mouse enable/disable sequences, exit 0 |
| Forced panic | non-zero exit, alt-screen/raw mode restored, no zombie child |
| SIGTERM/SIGINT while idle and while running | terminal restored, process exits promptly, child cleanup |
| Resize during overlay + tiny + rapid sequence | vt100 screen matches new size, no panic, focus retained |
| Bracketed paste | one event inserts literal text including newlines/unicode; not interpreted as keys |
| Mouse SGR | click focuses pane, wheel scrolls pane under pointer, drag resizes border, right-click menu appears |
| OSC52/clipboard fallback | raw stream contains exact `ESC ]52;c;<base64> BEL`; no screen corruption; absent clipboard tools falls back |
| CLI startup | URL argument, `-c`, `-f`, `--read-only`; invalid arg exits non-zero with message; isolated `HOME`/`XDG_CONFIG_HOME` |
| `$EDITOR` roundtrip | fake editor script replaces buffer; cancel path preserves buffer |
| `\watch` | repeats until cancel/quit; no orphan task or terminal corruption |

PTY rules: background reader thread, poll with deadline (2–5 s) and print
screen + raw tail on timeout; fixed `TERM=xterm-256color`, fixed size, isolated
temp home; kill child in a drop guard. Assert raw escape sequences for
lifecycle and `vt100` screen for content.

### Manual hardware checklist (L6)

Document date, terminal/version, session type and result:

- Terminals: kitty, wezterm, alacritty, foot, GNOME Terminal, tmux (X11 and Wayland).
- OSC52 copy in supported terminals and fallback path; clipboard write permissions.
- Alt-Enter vs Ctrl-Enter; bracketed paste; Shift-drag native selection;
  wheel/drag mouse; resize drag; font fallback for box drawing and unicode.
- True-colour vs 256/16-colour rendering; all themes; light/dark backgrounds.
- Startup latency, typing feel, 100k-row scroll smoothness.

## 6. Live database TUI integration

Add a gated suite (`PGX_TEST_URL`, skip cleanly when unset; optional CI job
with a Postgres service) that drives the real app path with real events or
PTY and a fixture schema:

- Connect, run single/multi statement, multiple result sets, zero-row columns.
- Streaming chunks arrive in order and final result replaces them; row cap
  marks truncated; full-result COPY export still works.
- Cancel long query within 200 ms, connection remains usable; cancellation
  during streaming leaves `running = false`, no stale chunks.
- Transaction: begin/commit/rollback, failed transaction recovery, status line.
- Mixed-batch DDL refreshes catalog; nested `\i` + `\o` redirects; `\copy`
  in/out; `\watch` and notices (`NOTIFY`) appear as toast/inbox.
- Kill/restart Postgres: disconnect banner, reconnect flow, buffer preserved.
- Read-only enforcement both client-side and server-side; password masked in
  UI, history, logs.
- Error with character position renders caret at mapped editor offset.

## 7. Determinism, fixtures, tooling

- Fixture builders live next to the harness; snapshots use fixed fixture
  data and theme. Add a renderer helper for styled buffer cells and optional
  ANSI dump on failure.
- Inject or freeze time where countdowns/toasts/double-click windows depend on
  it; use tick counts where already implemented. Do not add sleeps to L1–L3.
- Isolate `HOME`, `XDG_CONFIG_HOME`, cwd and clipboard backend in PTY/live
  tests; strip/redact paths and times from snapshot settings.
- Snapshot workflow: `cargo insta test` locally, `INSTA_UPDATE=no cargo test`
  in CI; review every diff and commit intentional visual changes separately.
  Never accept a snapshot blindly; no `.snap.new` files left behind.
- CI gates: `cargo fmt --check`, `cargo clippy --workspace --all-targets
  -- -D warnings`, `cargo test --workspace`, PTY tests on Linux, snapshot check
  mode, optional live-DB job. Keep default suite fast and Docker-free.
- Every feature change updates: cycle scenario, visual golden (if UI-visible),
  relevant invariant, and PTY/live test (if terminal/DB-visible). Help/keymap
  tests must fail if a new binding lacks a scenario.

## 8. Rollout phases

1. **Phase 1 — Harness + visual foundation:** add style assertion helpers and
   deterministic fixtures, expand invariant checks, add the golden scene list
   at 80x24/40x12/10x4, and assert contrast/tokens for all themes.
2. **Phase 2 — Logic matrix closure:** fill editor/keymap/meta/grid/overlay/
   async gaps above; extend proptest vocabularies and page/overlay coverage;
   add streaming/cancel/stale-session cycles.
3. **Phase 3 — PTY hardening:** implement the PTY table (signals, mouse,
   OSC52, CLI, editor, watch) with reliable poll/drop helpers.
4. **Phase 4 — Live DB + manual + performance:** gated Postgres TUI scenarios,
   manual terminal checklist run, non-flaky scroll/typing budget checks, and
   document any remaining hardware-only items (e.g. OSC52 actual copy).

### Definition of done

- Every page, overlay, modal and focused pane has at least one cycle scenario
  and a visual golden at standard and tiny size.
- Every key family and mouse action has a routing test on each surface where
  it is valid, including isolation on surfaces where it is invalid.
- Every async lifecycle has an explicit ordered-event test and invariant.
- PTY suite proves clean quit, panic, signal restore, resize, paste, mouse,
  OSC52 bytes and CLI startup.
- Live DB suite passes with `PGX_TEST_URL` and skips without it; no flaky or
  timing-dependent default tests.
- All built-in themes pass contrast/token checks; unicode alignment tested.
- `cargo fmt --check`, clippy `-D warnings`, workspace tests and snapshot
  check are green in CI; manual checklist run is recorded for the release.

## 9. Implementation status

Implemented automated layers:

- **L2/L3 harness:** style helpers (`fg_at`, `bg_at`, `has_fg`, `has_colors`,
  `expect_fg`), expanded per-cycle invariants for streaming and snippet
  manager bounds, and cycle tests for ignored release/repeat keys, stale
  sessions, late streaming chunks after cancel, and unicode/combining/emoji
  width bounds.
- **Visual matrix:** whole-screen goldens for boot, help, space menu, results
  (80x24, 40x12, 10x4), history, connections, settings, schema, export
  dialog, copy wizard, snippet manager, keymap editor, macro manager, danger
  confirm, connecting banner and unicode; tiny 20x8 page/overlay goldens;
  cell-level token checks for all built-in themes (status, background, focus
  borders, connection banner, danger modal).
- **PTY (`pgx/tests/pty_e2e.rs`):** clean quit with alt-screen/mouse/paste
  lifecycle assertions, forced panic restore, SIGTERM/SIGINT restore, resize
  during help overlay plus rapid/tiny resizes, bracketed paste with newlines
  and unicode, SGR left/right mouse clicks, fail-fast CLI flags (`--unknown`,
  missing `-c`, missing `-f` file, `--read-only` unreachable server), and
  `PGX_TEST_URL`-gated live tests for OSC52 copy + `$EDITOR` roundtrip,
  `-f` script execution + `--read-only` server mode, and `\watch` run, cancel
  and clean quit.
- **Live DB:** `PGX_TEST_URL`-gated streaming chunks -> reducer -> final
  result, zero-row columns, transaction preservation, declare error position
  and recovery in `tui_tests`; existing gated `pgx-db` integration/live suites
  continue to cover cancel, copy, meta, catalog and reconnect paths.
- **Live verification evidence (2026-12-25):** a temporary
  local PostgreSQL 127.0.0.1:55432 cluster (`PGX_TEST_URL`) ran the gated
  suites: `pgx/tests/pty_e2e.rs` 11 passed; full workspace `cargo test
  --workspace --quiet` green including `live_db_tui_events_stream_results_
  transactions_and_errors` and `pgx-db` live integration tests. Without
  `PGX_TEST_URL`, gated tests return early and the default suite stays green.
- **Performance:** ignored `performance_100k_row_scroll_and_render_budget`
  test (`cargo test -p pgx -- --ignored`), passed in 0.50 s.
- **Manual:** `docs/TUI_MANUAL_CHECKLIST.md` records the terminal matrix and
  hardware checks. A headless dev environment has no graphical session or
  clipboard daemon, so the interactive hardware run is explicitly waived for
  this implementation pass; release sign-off remains pending on a graphical
  machine. Automated substitutes cover PTY signal/restore, resize, mouse
  routing, OSC52 escape bytes, clipboard fallback code, theme contrast and
  unicode bounds. Live-gated tests require `PGX_TEST_URL` and skip cleanly
  otherwise.
