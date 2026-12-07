# M8 — History and snippets

| Field | Value |
| --- | --- |
| Cycle | 9 |
| Depends on | M2, M3 |
| Unblocks | — |
| Est. sessions | 2–3 |

## Goal

Persist every executed statement to an append-only JSONL history, make it findable with a
fuzzy picker, and add pinned snippets plus multiple editor buffers.

> Scope note: multiple buffers/tabs is carried verbatim from the master plan. If it grows,
> split it into its own cycle later — do not silently drop it.

## Scope

**In:**
- Append-only JSONL history with dedupe, loaded into memory on start.
- Record per statement: SQL, connection tag, timestamp, duration, success.
- Fuzzy picker with preview (`nucleo-matcher`).
- Per-connection filtering.
- Pinned snippets in `snippets.toml`.
- Multiple editor buffers / tabs.
- Password masking before persistence.

**Out:**
- SQLite (explicitly deferred).
- Sync across machines.
- Query plan history (backlog).

## Deliverables

| Crate | Files |
| --- | --- |
| `pgx-db` | `src/history.rs`, `src/snippets.rs` |
| `pgx-ui` | `src/picker.rs`, `src/tabs.rs` |
| `pgx` | buffer list in `src/app.rs`, actions in `src/action.rs` |

## Acceptance criteria

> History survives restarts and handles 100k entries quickly.

## Test plan

- **Unit:** dedupe, append/load round-trip, masking, snippet merge precedence.
- **Perf:** load and fuzzy-filter 100k entries; record timing.
- **Integration:** execute statements, restart process, verify history and preview.
- **Snapshot:** picker, tabs bar, empty history.

## Risks addressed

- **R12** — masked connection strings and no secrets in history.
- **R4** — load and filter off the reducer path.
- **R15** — tabs are in scope; anything else goes to backlog.

## Decisions to log

- History file location and rotation policy.
- Dedupe key definition.
- Buffer/tab model (one open buffer per file? unnamed buffers?).

## Definition of done

- [x] History survives a restart. (`pgx-db/tests/history_live.rs` simulates first-process/restart; live check: two `pgx -c` runs append to one JSONL file, masked.)
- [x] 100k-entry filter measured and interactive. (`picker::tests::hundred_thousand_filter_is_fast`: load < 500 ms, 7-keystroke filter < 500 ms in debug; substring pre-filter + capped fuzzy refinement.)
- [x] No password or secret in the history file. (`mask_secrets` covers URL passwords and `PASSWORD`/`IDENTIFIED BY` clauses; `masked_sql_never_reaches_disk` proves it.)
- [x] Snippets load from `snippets.toml`. (`pgx-db::snippets`, `$XDG_CONFIG_HOME/pgx/snippets.toml`.)
- [x] Tabs create, switch, and close without losing buffers. (`pgx-ui::tabs`; `<space>n` create, `<space>1-9` switch, `<space>w` close; editor text and cursor sync per tab.)

## Prompt

```
Role: senior Rust engineer working in this repo. Read AGENTS.md and docs/DECISIONS.md first.
Task: implement milestone M8 from docs/milestones/M8-history-snippets.md, nothing beyond it.
Steps: 1) restate the acceptance criteria and list files you will touch,
2) write tests first for pure logic, 3) implement in small commits,
4) run fmt, clippy -D warnings, tests, 5) report what is done, what is
deferred (add to docs/BACKLOG.md), and any decision you made.
Constraints: follow the locked decisions, add no unlisted dependencies
without justification, no unwrap outside tests, keep UI non-blocking.
If something in the spec is ambiguous, stop and ask me one concise question.
```
