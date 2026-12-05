# pgx — Milestone Index

Source of truth: [`Master Plan`](../Master%20Plan%20Helix-style%20Postgres%20TUI%20in%20Rust%20(pgx).md).
Status lives here only; do not duplicate it in the milestone files.

## Pre-flight decisions (locked)

| Decision | Value |
| --- | --- |
| Name | `pgx` |
| Audience | Personal use |
| Libc | glibc (not musl) |
| OS | Arch Linux only |
| Architectures | x86_64, aarch64 (Arch Linux ARM) |
| License | Personal project, no public license file required |
| Packaging | AUR; `.deb` is out of scope |

Remaining §11 items still open: run keys (blocks M2), theme importer vs built-in (blocks M10).

## Status

| Cycle | Milestone | Goal | Depends on | Status |
| --- | --- | --- | --- | --- |
| 1 | [M0](M0-scaffold.md) | Workspace, CI, docs, test Postgres, hello-world TUI | — | Done — local checks pass |
| 2 | [M1](M1-terminal-shell.md) | Event loop, actions, panes, status/command line, config, themes | M0 | Done — local checks pass |
| 3 | [M2](M2-editor-engine.md) | Rope editor: modes, motions, operators, undo, keymap | M1 | Done — local checks pass |
| 4 | [M3](M3-connect-run.md) | Connect, split, run, cancel, transactions, errors | M1, M2 | Done — local checks pass, live DB test pending |
| 5 | [M4](M4-results-grid.md) | Virtualized result grid and inspector | M3 | Done — local checks pass |
| 6 | [M5](M5-schema-browser.md) | Catalog tree, filter, detail, quick SELECT | M3 | Done — local checks pass, live DB test pending |
| 7 | [M6](M6-psql-tier1.md) | Tier 1 backslash commands, `:var`, `-c`/`-f` | M3, M5 | Not started |
| 8 | [M7](M7-autocomplete.md) | Catalog cache + context-aware completion | M2, M5 | Not started |
| 9 | [M8](M8-history-snippets.md) | JSONL history, snippets, buffers | M2, M3 | Not started |
| 10 | [M9](M9-export-pager-psql2.md) | Export formats, clipboard, pager, Tier 2 | M3, M4, M6 | Not started |
| 11 | [M10](M10-polish-release.md) | EXPLAIN, NOTIFY, guards, help, man, AUR | all | Not started |

Cycles are ordinal, not dates. M5 may run parallel with M4 once M3 lands.

## Dependency graph

```
M0
└─ M1
   └─ M2 ────────────────┐
      └─ M3 ──┬─ M4 ─────┤
              ├─ M5 ──┬──┴─ M6
              │       └───── M7
              └─ M8
              M3+M4+M6 ──── M9
                          M10 (all)
```

Shared artifacts to respect:

- Statement splitter: M3 → reused by M6, M9.
- Keymap trie: M2 → drives which-key, help, M10.
- Catalog cache: M5 → reused by M7.
- `ResultSet` model: M3 → drives M4, M9.

## Cycle conventions

1. One milestone per cycle. Never open the next milestone before the exit gate passes.
2. Commit per logical change; keep `cargo fmt`, `cargo clippy -D warnings`, `cargo test` green.
3. Start by reading `AGENTS.md` and `docs/DECISIONS.md`; append every non-obvious choice there.
4. Anything outside the milestone goes to `docs/BACKLOG.md`, never into the cycle.
5. Update the status table above at cycle start and close.
6. Use the per-file **Prompt** block verbatim when handing the milestone to an agent.

## Files

- [`_template.md`](_template.md) — skeleton for a new milestone.
- [`RISKS.md`](RISKS.md) — §6 risks mapped to owning milestones.
- `M0` … `M10` — one file per milestone.
