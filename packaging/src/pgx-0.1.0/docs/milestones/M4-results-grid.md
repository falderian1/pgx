# M4 — Results grid

| Field | Value |
| --- | --- |
| Cycle | 5 |
| Depends on | M3 |
| Unblocks | M9 (streaming export), M10 (EXPLAIN viewer) |
| Est. sessions | 2–3 |

## Goal

Render result sets as a fast virtualized table with full keyboard and mouse navigation,
inspection, and client-side search/sort over loaded rows.

## Scope

**In:**
- Virtualized table rendering; column sizing with drag-to-resize.
- NULL styling distinct from empty string; numeric right-alignment heuristic
  (all non-null values parse as numeric).
- Navigation: `hjkl`, `gg/G`, `0/$`, page moves.
- Mouse: row/cell select, drag, wheel under pointer, column-border drag, right-click menu
  (copy cell/row, export).
- Expanded (`\x`) mode.
- Cell inspector popup with JSON/JSONB pretty printing.
- `y` copy cell, `Y` copy row.
- `/` search with `n N`.
- `s` client-side sort on loaded rows.
- `f` freeze first column.
- Row cap with visible `truncated` notice and one-key full export hook (wired in M9).
- Huge-cell truncation with ellipsis; full value retained for inspect/copy (1 MB cap).

**Out:**
- Server-side cursor chunking (backlog if the cap is enough).
- Type OIDs from `PREPARE`-describe (optional later).

## Deliverables

| Crate | Files |
| --- | --- |
| `pgx-ui` | `src/grid.rs`, `src/inspector.rs`, `src/context_menu.rs`, `src/pager.rs` (stub) |
| `pgx` | grid state in `src/app.rs`, actions in `src/action.rs` |

## Acceptance criteria

> 100k rows scroll smoothly and snapshot tests cover all states.

## Test plan

- **Snapshot:** normal, NULL-heavy, wide-cell, truncated, expanded, inspector, search,
  sorted, frozen-column, empty result.
- **Unit:** numeric-alignment heuristic, sort stability, cell truncation, copy payload.
- **Perf:** scripted 100k-row scroll stays within frame budget; record numbers in `docs/DECISIONS.md`.

## Risks addressed

- **R2** — truncation notice and export affordance.
- **R6** — Unicode alignment in cells.
- **R7** — huge-cell cap and inspect path.
- **R13** — mouse wheel/selection behavior across terminals.

## Decisions to log

- Column-width algorithm (content vs fixed vs hybrid).
- Numeric heuristic thresholds.
- Cell size cap.

## Definition of done

- [ ] 100k-row scroll measured and smooth.
- [ ] All grid states snapshotted.
- [ ] Mouse and keyboard reach the same actions.
- [ ] Truncation notice visible and copy preserves full value.
- [ ] Deferred rendering features in `docs/BACKLOG.md`.

## Prompt

```
Role: senior Rust engineer working in this repo. Read AGENTS.md and docs/DECISIONS.md first.
Task: implement milestone M4 from docs/milestones/M4-results-grid.md, nothing beyond it.
Steps: 1) restate the acceptance criteria and list files you will touch,
2) write tests first for pure logic, 3) implement in small commits,
4) run fmt, clippy -D warnings, tests, 5) report what is done, what is
deferred (add to docs/BACKLOG.md), and any decision you made.
Constraints: follow the locked decisions, add no unlisted dependencies
without justification, no unwrap outside tests, keep UI non-blocking.
If something in the spec is ambiguous, stop and ask me one concise question.
```
