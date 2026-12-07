# M7 — Autocomplete

| Field | Value |
| --- | --- |
| Cycle | 8 |
| Depends on | M2, M5 |
| Unblocks | — |
| Est. sessions | 2–3 |

## Goal

Context-aware completion in the editor using the M5 catalog cache plus a lightweight scan
of the current statement's `FROM` clause. No full SQL parser.

## Scope

**In:**
- Catalog cache consumed from M5, refreshed in the background on connect and after DDL.
- Keyword completion.
- Schema, table, column, function completion.
- Table completion after `FROM` / `JOIN`.
- Column completion after alias resolution via a lightweight `FROM`-clause scan.
- `schema.` dot completion.
- Popup widget with fuzzy ranking (`nucleo-matcher`), triggered on typing and `Ctrl-x`.
- Background refresh; never blocks typing.

**Out:**
- Full parser / tree-sitter (non-goal for v1).
- AI suggestions (non-goal).
- Cross-statement context.

## Deliverables

| Crate | Files |
| --- | --- |
| `pgx-db` | `src/catalog.rs` additions (column/alias metadata) |
| `pgx-edit` | `src/context.rs` (statement scan, alias map) |
| `pgx-ui` | `src/completion.rs` |
| `pgx` | trigger wiring in `src/action.rs`, `src/app.rs` |

## Acceptance criteria

> A documented list of 30 completion scenarios passes as tests.

## Test plan

- **Unit:** 30 documented scenarios (keywords, schemas, `FROM`/`JOIN` tables, aliases,
  columns, functions, dot completion, empty context, mid-word, after semicolon).
- **Snapshot:** popup empty, ranked, no-match, truncated list.
- **Perf:** popup opens within one frame on a 5k-table catalog.

## Risks addressed

- **R4** — ranking and catalog refresh off the reducer path.
- **R15** — no parser scope creep.

## Decisions to log

- Trigger policy (debounce, minimum prefix length).
- Alias-scan heuristic limits.
- Ranking weights.

## Definition of done

- [x] 30 scenarios green and documented in the test file. (`pgx/src/action.rs` tests, `scenario_01`–`scenario_30`.)
- [x] Popup never blocks typing. (Ranking runs in the reducer over the in-memory snapshot; catalog loads stay in background tasks. Perf test: 5k candidates rank under 16 ms.)
- [x] Catalog refresh observable in logs. (Snapshot rebuilds on `CatalogSchemas`/`CatalogChildren` events; status line reports schema loaded/expanded.)
- [x] Known false-positive cases documented as backlog. (See `docs/BACKLOG.md`.)

## Prompt

```
Role: senior Rust engineer working in this repo. Read AGENTS.md and docs/DECISIONS.md first.
Task: implement milestone M7 from docs/milestones/M7-autocomplete.md, nothing beyond it.
Steps: 1) restate the acceptance criteria and list files you will touch,
2) write tests first for pure logic, 3) implement in small commits,
4) run fmt, clippy -D warnings, tests, 5) report what is done, what is
deferred (add to docs/BACKLOG.md), and any decision you made.
Constraints: follow the locked decisions, add no unlisted dependencies
without justification, no unwrap outside tests, keep UI non-blocking.
If something in the spec is ambiguous, stop and ask me one concise question.
```
