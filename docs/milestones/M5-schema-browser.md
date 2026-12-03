# M5 — Schema browser

| Field | Value |
| --- | --- |
| Cycle | 6 |
| Depends on | M3 |
| Unblocks | M6 (`\d` commands share catalog queries), M7 (completion cache) |
| Est. sessions | 2–3 |

## Goal

Browse the database without typing SQL: a lazy tree over `pg_catalog`, fuzzy filtering,
detail views, and a one-key `SELECT *` into the editor. The catalog query layer built here
is reused by M6 and M7, so keep it in `pgx-db`.

## Scope

**In:**
- Catalog introspection queries in `pgx-db`.
- Tree: schemas → tables / views / matviews / functions / sequences / types →
  columns / indexes / constraints / triggers.
- Lazy loading and caching.
- `/` fuzzy filter (`nucleo-matcher`), `Enter` detail view, `s` inserts
  `SELECT * FROM x LIMIT 100`, `r` refresh, `x` toggle expand.
- Detail view: columns, types, defaults, indexes, constraints, FKs, size (`\d+`-style).
- Mouse: click node to expand, click to focus.

**Out:**
- DDL editing / schema diff (backlog).
- ER diagrams (non-goal).

## Deliverables

| Crate | Files |
| --- | --- |
| `pgx-db` | `src/catalog.rs`, `src/catalog_queries.sql` (embedded) |
| `pgx-ui` | `src/tree.rs`, `src/detail.rs` |
| `pgx` | tree state/actions in `src/app.rs`, `src/action.rs` |

## Acceptance criteria

> Works on a database with 5k+ tables without lag.

## Test plan

- **Integration:** fixture database with 5k+ tables; measure open/filter/expand latency.
- **Unit:** node model, filter ranking, cache invalidation.
- **Snapshot:** collapsed, expanded, filtered, detail, empty schema, error state.

## Risks addressed

- **R4** — catalog loads in a spawned task, never in the reducer.
- **R15** — anything beyond inspection goes to the backlog.

## Decisions to log

- Catalog cache refresh policy (connect, DDL, manual).
- Detail query set and performance on large schemas.
- Embedded SQL vs builder style.

## Definition of done

- [ ] 5k-table fixture loads and filters without visible lag.
- [ ] Detail view matches `\d+` semantically.
- [ ] `s` inserts a valid statement at the cursor.
- [ ] Catalog layer is reusable by M6/M7.
- [ ] Deferred schema features in `docs/BACKLOG.md`.

## Prompt

```
Role: senior Rust engineer working in this repo. Read AGENTS.md and docs/DECISIONS.md first.
Task: implement milestone M5 from docs/milestones/M5-schema-browser.md, nothing beyond it.
Steps: 1) restate the acceptance criteria and list files you will touch,
2) write tests first for pure logic, 3) implement in small commits,
4) run fmt, clippy -D warnings, tests, 5) report what is done, what is
deferred (add to docs/BACKLOG.md), and any decision you made.
Constraints: follow the locked decisions, add no unlisted dependencies
without justification, no unwrap outside tests, keep UI non-blocking.
If something in the spec is ambiguous, stop and ask me one concise question.
```
