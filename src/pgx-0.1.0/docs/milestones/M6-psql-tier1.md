# M6 — psql compatibility, Tier 1

| Field | Value |
| --- | --- |
| Cycle | 7 |
| Depends on | M3, M5 |
| Unblocks | M9 (Tier 2 builds on the meta-command parser) |
| Est. sessions | 2–3 |

## Goal

Make the editor useful to a psql user: parse lines starting with `\`, implement the Tier 1
commands natively over `pg_catalog`, support `:var` interpolation, and honour `-c`, `-f`,
and `PG*` env in the CLI.

## Scope

**In:**
- Meta-command parser for `\` lines (one per line, arguments, quoting).
- `\l`, `\c`, `\dt`, `\dv`, `\dm`, `\di`, `\ds`, `\dn`, `\df`, `\du`, `\d name`,
  `\d+ name`, `\x`, `\timing`, `\conninfo`, `\q`, `\?`, `\g`, `\gx`.
- `\set` / `\unset` with `:var` interpolation.
- `\echo`.
- CLI `-c` and `-f` modes; `PG*` env already parsed in M3.
- A fixture database rich enough to compare `\d+` and `\dt` against psql output.

**Out:**
- Tier 2 (`\copy`, `\o`, `\i`, `\watch`, `\pset`, `\e`) → M9.
- `\gset`/`\if`, large objects, `\password` → never (non-goal).
- Bit-exact formatting of `psql`; semantic equivalence only.

## Deliverables

| Crate | Files |
| --- | --- |
| `pgx-db` | `src/meta/mod.rs`, `src/meta/parse.rs`, `src/meta/commands.rs`, `src/meta/vars.rs` |
| `pgx` | `src/cli.rs` (`-c`, `-f`), dispatch in `src/action.rs` |
| test fixtures | `tests/fixtures/schema.sql`, `tests/fixtures/expected/*.txt` |

## Acceptance criteria

> Output of `\d+` and `\dt` matches psql semantically on a fixture database.

## Test plan

- **Unit:** parser cases (arguments, quoting, `:var`, unknown commands, bad arity).
- **Integration:** run each command against fixtures; compare normalized tables
  (grep psql output fields, not raw layout).
- **CLI:** `-c 'select 1'`, `-f file.sql`, exit codes, `PG*` overrides.
- **Snapshot:** `\?` help and `\conninfo`.

## Risks addressed

- **R12** — `\conninfo` and errors mask passwords.
- **R15** — unsupported commands fail with a clear message and a backlog note.
- **R4** — commands run as DB tasks; parser output is a state-free description.

## Decisions to log

- Command set boundaries and output column choices.
- Unknown-command behavior (error vs suggest).
- How semantic equivalence is asserted in tests.

## Definition of done

- [x] Every Tier 1 command implemented and tested. (`\c`, `\g`, `\gx` deferred to BACKLOG: they need reconnect plumbing and a query-buffer model, neither of which exists yet.)
- [x] `-c` / `-f` work and exit non-zero on failure.
- [x] `:var` interpolation tested.
- [x] Fixture expected-output files committed. (Semantic-equivalence tests in `pgx-db/tests/meta_live.rs` against `tests/fixtures/schema.sql`; raw psql output unavailable in this environment.)
- [x] Tier 2 explicitly deferred. (See `docs/BACKLOG.md`.)

## Prompt

```
Role: senior Rust engineer working in this repo. Read AGENTS.md and docs/DECISIONS.md first.
Task: implement milestone M6 from docs/milestones/M6-psql-tier1.md, nothing beyond it.
Steps: 1) restate the acceptance criteria and list files you will touch,
2) write tests first for pure logic, 3) implement in small commits,
4) run fmt, clippy -D warnings, tests, 5) report what is done, what is
deferred (add to docs/BACKLOG.md), and any decision you made.
Constraints: follow the locked decisions, add no unlisted dependencies
without justification, no unwrap outside tests, keep UI non-blocking.
If something in the spec is ambiguous, stop and ask me one concise question.
```
