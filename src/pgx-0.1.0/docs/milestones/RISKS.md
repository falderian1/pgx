# Risk register

Maps §6 of the master plan to the milestone that owns mitigation. A risk is closed only
when its owning milestone has a test or documented procedure proving it.

| ID | Risk | Owner | Mitigation | Closed by |
| --- | --- | --- | --- | --- |
| R1 | Statement splitting (`'…'`, `E'…'`, `$tag$`, `"ident"`, `--`, nested `/* */`) | M3 | Hand-written lexer, no regex; table-driven + fuzz tests | Splitter test suite |
| R2 | Huge results buffer in `simple_query` | M3, M4, M9 | Row cap (default 50k) + `truncated` flag; server-side cursor mode; `COPY … TO STDOUT` export | M4 cap test, M9 constant-memory test |
| R3 | Cancellation, including over TLS | M3 | `CancelToken`; `Ctrl-c` cancels first, quits only when idle | `pg_sleep(30)` cancelled <200 ms |
| R4 | UI thread blocked / slow frames | M1, all | No DB `await` in reducer; dirty-only redraw; perf gate each cycle | Frame budget check |
| R5 | Terminal left broken on panic/error | M0, M1 | Panic hook installed early; restore raw mode, alt screen, mouse on panic/SIGTERM/error | Forced-panic test |
| R6 | Unicode width / segmentation | M2, M4 | `unicode-width`, `unicode-segmentation`; wide + combining tests | Layout/cursor tests |
| R7 | Huge cell values | M4 | Ellipsis in grid; full value kept for inspect/copy; 1 MB cap with notice | Snapshot + unit tests |
| R8 | Error position mapping | M3 | Character offset → buffer position; caret/underline rendering | Integration test with bad SQL |
| R9 | Transaction state | M3 | `ReadyForQuery` → status line; warn on quit with open txn | Integration test |
| R10 | Dangerous statements | M10 | Prompt on `UPDATE`/`DELETE` without `WHERE`, `DROP`, `TRUNCATE`; `--read-only` | Unit tests on guard classifier |
| R11 | Connection loss | M3 | Detect, show, `Enter` to reconnect, buffer intact | Kill-connection integration test |
| R12 | Password leakage | M3, M8 | Mask in UI and history; never log connection strings | History/log inspection test |
| R13 | Terminal quirks (`Ctrl-Enter`, mouse, bracketed paste) | M1, M4 | `Alt-Enter` + `<space>r` fallbacks; paste as one insert; test kitty/wezterm/alacritty/foot/GNOME/tmux | Manual matrix in `docs/TERMINALS.md` |
| R14 | LISTEN/NOTIFY not surfaced | M10 | Status toast on notification | Manual + unit test on decoder |
| R15 | Scope creep | All | Non-milestone work goes to `docs/BACKLOG.md` | Cycle review |

## Cross-cutting notes

- The performance budget (§7) is not a milestone of its own: every milestone reports
  startup, scroll, and typing latency where applicable.
- Password masking (R12) is implemented in M3 but re-checked in M8 when history persists SQL.
