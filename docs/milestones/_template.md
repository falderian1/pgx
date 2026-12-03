# Mx — <Milestone name>

| Field | Value |
| --- | --- |
| Cycle | x |
| Depends on | — |
| Unblocks | — |
| Est. sessions | 1–2 |

## Goal

One paragraph, taken from §8 of the master plan.

## Scope

**In:**
- …

**Out (explicit):**
- …

## Deliverables

| Crate | Files |
| --- | --- |
| `pgx-…` | `src/…` |

## Acceptance criteria

> Verbatim `Done when:` line from §8.

## Test plan

- **Unit:** pure logic in `pgx-edit` / `pgx-db`.
- **Snapshot:** `insta` + ratatui `TestBackend` per widget state.
- **Integration:** real Postgres via docker-compose.

## Risks addressed

- R? — …

## Decisions to log

- …

## Definition of done

- [ ] Acceptance criteria pass.
- [ ] `cargo fmt`, `cargo clippy -D warnings`, `cargo test` green.
- [ ] Snapshot tests cover new widget states.
- [ ] `docs/DECISIONS.md` updated.
- [ ] Deferred items in `docs/BACKLOG.md`.

## Prompt

```
Role: senior Rust engineer working in this repo. Read AGENTS.md and docs/DECISIONS.md first.
Task: implement milestone <Mx> from docs/milestones/<file>, nothing beyond it.
Steps: 1) restate the acceptance criteria and list files you will touch,
2) write tests first for pure logic, 3) implement in small commits,
4) run fmt, clippy -D warnings, tests, 5) report what is done, what is
deferred (add to docs/BACKLOG.md), and any decision you made.
Constraints: follow the locked decisions, add no unlisted dependencies
without justification, no unwrap outside tests, keep UI non-blocking.
If something in the spec is ambiguous, stop and ask me one concise question.
```
