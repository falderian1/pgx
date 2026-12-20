# M3 — Connect and run

| Field | Value |
| --- | --- |
| Cycle | 4 |
| Depends on | M1, M2 |
| Unblocks | M4, M5, M6, M8, M9 |
| Est. sessions | 3–4 |

## Goal

Turn the shell and editor into a working Postgres client: connect from CLI/URL/env/pgpass,
split statements safely, run statement/selection/buffer, stream multiple result sets back
to the UI, cancel cleanly, and surface errors, transactions, and connection loss.

## Scope

**In:**
- Connection parsing: URL, keyword string, `PG*` env, `~/.pgpass`; `sslmode` via
  `tokio-postgres-rustls`.
- Connect screen and CLI entry.
- Hand-written statement splitter: `'…'`, `E'…'`, `$tag$…$tag$`, `"ident"`, `--`,
  nested `/* */`. No regex.
- Run selection if any, else statement under cursor; `<space>R` runs the buffer.
- Multiple result sets per execution; `ResultSet` model from §3.
- Command tag, timing, row cap with `truncated` flag.
- `CancelToken` + `Ctrl-c` (cancel first, quit only when idle).
- Error rendering with character-position caret mapped back into the buffer.
- Transaction state from `ReadyForQuery`; warn on quit with an open transaction.
- Connection-loss detection, reconnect on `Enter`, buffer preserved.
- Password masking in UI and history.

**Out:**
- Grid rendering (M4), catalog tree (M5), backslash commands (M6), export (M9).

## Deliverables

| Crate | Files |
| --- | --- |
| `pgx-db` | `src/lib.rs`, `src/config.rs`, `src/url.rs`, `src/pgpass.rs`, `src/splitter.rs`, `src/exec.rs`, `src/result.rs`, `src/cancel.rs`, `src/error.rs` |
| `pgx` | `src/db_task.rs`, `src/connect.rs`, wiring in `src/action.rs` |
| `pgx-ui` | `src/connect.rs`, error caret in `src/editor.rs` |

## Acceptance criteria

> Integration tests run mixed multi-statement scripts and cancel `pg_sleep(30)` within 200 ms.

## Test plan

- **Unit:** splitter table tests (quotes, dollar tags, comments, nesting) + fuzz corpus.
- **Unit:** URL/env/pgpass precedence and password masking.
- **Integration (Docker Postgres):** mixed scripts, multi-statement tags, NULL vs empty
  string, syntax-error offset, transaction status, killed connection + reconnect.
- **Timing:** cancellation under 200 ms, measured in an integration test.

## Risks addressed

- **R1** — splitter lexer with table + fuzz tests.
- **R2** — row cap and `truncated` flag (full mitigation continues in M4/M9).
- **R3** — `CancelToken`, including TLS.
- **R8** — error position → buffer offset.
- **R9** — transaction indicator and quit warning.
- **R11** — reconnect path.
- **R12** — never log unmasked connection strings.

## Decisions to log

- `simple_query` vs typed protocol boundary for internal catalog queries.
- Row-cap default and how it is configured.
- Reconnect semantics (new connection vs retry).

## Definition of done

- [ ] Cancellation integration test passes under 200 ms.
- [ ] Splitter fuzz corpus runs in CI.
- [ ] Error caret aligns with the reported offset.
- [ ] Password never appears in logs, UI, or history.
- [ ] Deferred protocol features in `docs/BACKLOG.md`.

## Prompt

```
Role: senior Rust engineer working in this repo. Read AGENTS.md and docs/DECISIONS.md first.
Task: implement milestone M3 from docs/milestones/M3-connect-run.md, nothing beyond it.
Steps: 1) restate the acceptance criteria and list files you will touch,
2) write tests first for pure logic, 3) implement in small commits,
4) run fmt, clippy -D warnings, tests, 5) report what is done, what is
deferred (add to docs/BACKLOG.md), and any decision you made.
Constraints: follow the locked decisions, add no unlisted dependencies
without justification, no unwrap outside tests, keep UI non-blocking.
If something in the spec is ambiguous, stop and ask me one concise question.
```
