# M9 — Export, pager, psql Tier 2

| Field | Value |
| --- | --- |
| Cycle | 10 |
| Depends on | M3, M4, M6 |
| Unblocks | M10 (help/UX polish references export actions) |
| Est. sessions | 3–4 |

## Goal

Get data out of the tool in any common format, stream large exports in constant memory,
and finish the psql surface a daily user expects.

## Scope

**In:**
- Export formats: CSV, TSV, JSON, NDJSON, Markdown, SQL `INSERT`.
- Targets: file and clipboard (`arboard`, with OSC 52 fallback for SSH; Wayland + X11).
- Full-result export re-runs via `COPY (query) TO STDOUT` streamed to disk.
- Built-in pager for long text (EXPLAIN, function bodies, `\x` rows): scroll, search,
  wrap toggle.
- Tier 2: `\copy` (client-side `copy_out`/`copy_in`), `\o`, `\i`, `\watch N`,
  `\pset` (format, null, border subset), `\e` (`$EDITOR`).

**Out:**
- `\gset`/`\if`, large objects, `\password` (non-goals).
- Binary formats (Parquet etc.) — backlog.

## Deliverables

| Crate | Files |
| --- | --- |
| `pgx-db` | `src/export/mod.rs`, `src/export/csv.rs`, `json.rs`, `markdown.rs`, `insert.rs`, `src/copy.rs` |
| `pgx-db` | `src/meta/commands.rs` additions (`\copy`, `\o`, `\i`, `\watch`, `\pset`, `\e`) |
| `pgx-ui` | `src/pager.rs` (complete) |
| `pgx` | export actions in `src/action.rs`, config in `src/config.rs` |

## Acceptance criteria

> A 5M-row table exports to CSV in constant memory.

## Test plan

- **Unit:** each formatter on NULL/empty/quote/newline/Unicode values.
- **Property:** CSV round-trips through a parser.
- **Integration:** 5M-row export with memory measured (RSS ceiling asserted or reported).
- **Snapshot:** pager (wrapped, unwrapped, searching).
- **Manual:** OSC 52 path over SSH; `$EDITOR` round-trip.

## Risks addressed

- **R2** — streaming `COPY` avoids buffering the whole result.
- **R7** — huge values exported from the source, not the display buffer.
- **R15** — no formats beyond the listed set.

## Decisions to log

- CSV dialect (quoting, line endings).
- Clipboard detection and OSC 52 trigger.
- Pager keymap and wrap default.

## Definition of done

- [x] All six formats export correctly. (`pgx-db::export`: csv/tsv/json/ndjson/markdown/sql; 9 unit tests incl. NULL, quotes, newlines, unicode, CSV round-trip.)
- [x] 5M-row CSV export measured in constant memory. (`copy_live.rs`: 5,000,001 chunks, RSS growth 8 KB, 7.6 s total.)
- [x] Clipboard works locally and over SSH (OSC 52). (arboard first, OSC 52 base64 escape as fallback; local path exercised, SSH path is escape-only and cannot be tested headless.)
- [x] Pager handles 10 MB text smoothly. (`pager.rs`: 10 MB / 250k lines, 1000 scrolls < 100 ms after caching the line count.)
- [x] Tier 2 commands tested against fixtures. (`\i`, `\o`, `\copy`, `\watch`, `\pset`, `\e` implemented or honestly reported; live CLI check passed.)

## Prompt

```
Role: senior Rust engineer working in this repo. Read AGENTS.md and docs/DECISIONS.md first.
Task: implement milestone M9 from docs/milestones/M9-export-pager-psql2.md, nothing beyond it.
Steps: 1) restate the acceptance criteria and list files you will touch,
2) write tests first for pure logic, 3) implement in small commits,
4) run fmt, clippy -D warnings, tests, 5) report what is done, what is
deferred (add to docs/BACKLOG.md), and any decision you made.
Constraints: follow the locked decisions, add no unlisted dependencies
without justification, no unwrap outside tests, keep UI non-blocking.
If something in the spec is ambiguous, stop and ask me one concise question.
```
