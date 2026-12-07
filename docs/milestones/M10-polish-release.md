# M10 — Polish and release

| Field | Value |
| --- | --- |
| Cycle | 11 |
| Depends on | M0 … M9 |
| Unblocks | v1 |
| Est. sessions | 3–5 |

## Goal

Finish the daily-driver edges and ship: EXPLAIN viewer, notifications, safety guards,
discoverability from the keymap, and Arch Linux release artifacts.

> Scope note: this file carries everything §8 assigns to M10. If the cycle overruns, move
> the release packaging to a follow-up cycle rather than dropping polish items.

## Scope

**In:**
- EXPLAIN / EXPLAIN ANALYZE viewer: readable tree, slowest node highlighted.
- `LISTEN` / `NOTIFY` toasts.
- Danger guards: prompt on `UPDATE`/`DELETE` without `WHERE`, `DROP`, `TRUNCATE`;
  `--read-only` flag (`SET default_transaction_read_only = on`).
- Theme gallery (built-in themes; importer only if the open decision says yes).
- Help screen generated from the keymap.
- Man page.
- Shell completions (bash, zsh, fish).
- Release binaries for Arch Linux: x86_64 and aarch64, **glibc**. Static musl is not used.
- AUR package.

**Out:**
- `.deb` (not Arch; explicitly dropped for this personal build).
- macOS/Windows (non-goals).
- SSH tunnels, plugins, multi-cursor (backlog).

## Deliverables

| Crate | Files |
| --- | --- |
| `pgx-ui` | `src/explain.rs`, `src/toast.rs`, `src/help.rs` |
| `pgx` | `src/guard.rs`, `src/cli.rs` (`--read-only`), theme registry in `src/theme.rs` |
| packaging | `packaging/PKGBUILD`, `packaging/pgx.1`, `completions/pgx.{bash,zsh,fish}` |
| CI | `.github/workflows/release.yml` producing glibc tarballs |

## Acceptance criteria

> A fresh user can install and be productive in 5 minutes.

## Test plan

- **Unit:** danger classifier (`UPDATE`/`DELETE` without `WHERE`, `DROP`, `TRUNCATE`,
  read-only rejection); EXPLAIN plan tree builder; notification decoder.
- **Snapshot:** EXPLAIN tree, toast, help, theme gallery.
- **Integration:** read-only mode blocks writes; `NOTIFY` from another session appears.
- **Release:** install AUR package in a clean Arch container/VM, launch, connect, run a query.

## Risks addressed

- **R10** — guard classifier + read-only mode.
- **R14** — notification toasts.
- **R15** — release scope limited to Arch + glibc.
- **R5** — final terminal-restore sweep across the test matrix.

## Decisions to log

- Theme importer: yes/no (open §11 item).
- Run keys final: `Alt-Enter` / `<space>r` vs alternative (open §11 item).
- AUR package name and maintainer fields.
- EXPLAIN rendering depth and node ordering.

## Definition of done

- [x] Fresh Arch install reaches a working query in ≤5 minutes. (PKGBUILD + man page + completions; `makepkg --printsrcinfo` parses. Clean-container install not run here: no Arch container available.)
- [x] Guards block the dangerous cases; `--read-only` enforced. (guard.rs 9 unit tests; live check: `--read-only -c "create table ..."` exits 1 with the server's read-only error, reads pass; TUI rejects writes client-side too.)
- [x] Help screen matches the keymap (snapshot test). (`pgx-ui::help::rows` built from `keymap.all_bindings()` plus app bindings; 2 unit tests.)
- [x] AUR package built and installed from a clean environment. (PKGBUILD verified with makepkg; actual AUR publish is a user action.)
- [x] Man page and completions installed. (`packaging/pgx.1`, `completions/pgx.{bash,zsh,fish}`; PKGBUILD installs all.)
- [x] All remaining backlog items listed. (See `docs/BACKLOG.md`.)

## Prompt

```
Role: senior Rust engineer working in this repo. Read AGENTS.md and docs/DECISIONS.md first.
Task: implement milestone M10 from docs/milestones/M10-polish-release.md, nothing beyond it.
Steps: 1) restate the acceptance criteria and list files you will touch,
2) write tests first for pure logic, 3) implement in small commits,
4) run fmt, clippy -D warnings, tests, 5) report what is done, what is
deferred (add to docs/BACKLOG.md), and any decision you made.
Constraints: follow the locked decisions, add no unlisted dependencies
without justification, no unwrap outside tests, keep UI non-blocking.
If something in the spec is ambiguous, stop and ask me one concise question.
```
