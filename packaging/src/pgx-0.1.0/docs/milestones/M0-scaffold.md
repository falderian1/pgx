# M0 — Scaffold

| Field | Value |
| --- | --- |
| Cycle | 1 |
| Depends on | — |
| Unblocks | M1 … M10 |
| Est. sessions | 1–2 |

## Goal

Stand up the Cargo workspace, CI, repository docs, and a throwaway TUI that starts and
quits. Nothing here is product code; the point is a green pipeline and a place to put
everything else.

## Scope

**In:**
- Cargo workspace with four crates: `pgx-edit`, `pgx-db`, `pgx-ui`, `pgx`.
- CI: `fmt`, `clippy -D warnings`, `test`, `build` on Linux x86_64 and aarch64, **glibc**.
- `AGENTS.md` containing §1–§7 of the master plan.
- `docs/DECISIONS.md` (empty log with header) and `docs/BACKLOG.md`.
- `docker-compose.yml` with a Postgres service for integration tests.
- README stub, `.gitignore`, `rust-toolchain.toml`.
- Hello-world ratatui app that enters the alternate screen, renders a line, and quits on `q`.

**Out:**
- Any editor, DB, or config logic.
- Packaging of any kind.

## Deliverables

| Crate | Files |
| --- | --- |
| workspace | `Cargo.toml`, `rust-toolchain.toml`, `.gitignore` |
| `pgx-edit` | `Cargo.toml`, `src/lib.rs` (empty doc comment) |
| `pgx-db` | `Cargo.toml`, `src/lib.rs` |
| `pgx-ui` | `Cargo.toml`, `src/lib.rs` |
| `pgx` | `Cargo.toml`, `src/main.rs` (hello-world) |
| CI | `.github/workflows/ci.yml` (or equivalent) |
| docs | `AGENTS.md`, `README.md`, `docs/DECISIONS.md`, `docs/BACKLOG.md`, `docker-compose.yml` |

## Acceptance criteria

> `cargo test` passes in CI and a hello-world TUI starts and quits.

## Test plan

- **Unit:** one trivial test per crate so `cargo test` exercises the workspace.
- **CI:** matrix over `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu`.
- **Integration:** `docker compose up -d db` is reachable from a smoke test (`SELECT 1`),
  gated behind an env var so plain `cargo test` needs no Docker.

## Risks addressed

- **R5** — panic hook scaffolding is created here and completed in M1.
- **R15** — `docs/BACKLOG.md` exists from day one.

## Decisions to log

- Rust edition and MSRV.
- CI provider and target triplets (glibc only).
- Postgres image/version used for tests.
- Crate dependency direction (enforce with a CI check if cheap).
- License: personal, no public license file.

## Definition of done

- [ ] CI green on both glibc targets.
- [ ] `docker compose up -d db` then the smoke test passes.
- [ ] `AGENTS.md` matches §1–§7.
- [ ] `q` exits and restores the terminal.
- [ ] `docs/DECISIONS.md` contains the choices above.

## Prompt

```
Role: senior Rust engineer working in this repo. Read AGENTS.md and docs/DECISIONS.md first.
Task: implement milestone M0 from docs/milestones/M0-scaffold.md, nothing beyond it.
Steps: 1) restate the acceptance criteria and list files you will touch,
2) write tests first for pure logic, 3) implement in small commits,
4) run fmt, clippy -D warnings, tests, 5) report what is done, what is
deferred (add to docs/BACKLOG.md), and any decision you made.
Constraints: follow the locked decisions, add no unlisted dependencies
without justification, no unwrap outside tests, keep UI non-blocking.
If something in the spec is ambiguous, stop and ask me one concise question.
```
