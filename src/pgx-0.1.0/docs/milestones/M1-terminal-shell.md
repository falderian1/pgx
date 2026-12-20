# M1 — Terminal shell

| Field | Value |
| --- | --- |
| Cycle | 2 |
| Depends on | M0 |
| Unblocks | M2 |
| Est. sessions | 1–2 |

## Goal

Build the skeleton every later milestone plugs into: a single-threaded event loop with an
`Action` reducer, the three-pane layout, status and command lines, mouse and resize
handling, panic-safe terminal restore, config loading, and a theme struct.

## Scope

**In:**
- `Action` enum + reducer mutating `AppState`; inputs (key, mouse, resize, timer) become actions.
- Layout: left schema tree (placeholder), top editor (placeholder), bottom results
  (placeholder), status line, command line. Mouse-drag and key resizing.
- Focus switching between panes (key and click).
- Panic hook: restore raw mode, leave alternate screen, disable mouse capture on panic,
  `SIGTERM`, and error exit.
- Config: `$XDG_CONFIG_HOME/pgx/config.toml` via `serde`/`toml`, optional, defaults when absent.
- Helix-like theme struct, built-in defaults.
- Dirty-only redraw.

**Out:**
- Any real editor behavior (M2), DB calls (M3), real widgets (M4/M5).
- Theme importer (open decision, M10).

## Deliverables

| Crate | Files |
| --- | --- |
| `pgx` | `src/main.rs`, `src/app.rs`, `src/action.rs`, `src/event.rs`, `src/config.rs` |
| `pgx-ui` | `src/lib.rs`, `src/layout.rs`, `src/status.rs`, `src/command.rs`, `src/theme.rs` |

## Acceptance criteria

> Panes render, focus switches by key and mouse, a forced panic leaves the terminal usable.

## Test plan

- **Unit:** reducer transitions (`Action` in → state out) without a terminal.
- **Snapshot:** layout and status line with `insta` + `TestBackend`, empty and populated states.
- **Manual:** forced panic (`panic!` behind a hidden key), `SIGTERM`, and error exit all
  restore the terminal.

## Risks addressed

- **R4** — reducer never awaits; redraw only when dirty.
- **R5** — panic hook finished and tested here.
- **R13** — mouse capture and bracketed paste enabled through crossterm correctly.

## Decisions to log

- Redraw strategy (dirty flag vs per-event draw).
- Config schema versioning approach.
- Theme TOML shape.

## Definition of done

- [ ] Focus cycles via `Ctrl-w hjkl` and click.
- [ ] Panes resize by key and mouse drag.
- [ ] Forced panic leaves a usable shell.
- [ ] Config loads defaults with no file present.
- [ ] Snapshots cover empty/loaded/stress layouts.

## Prompt

```
Role: senior Rust engineer working in this repo. Read AGENTS.md and docs/DECISIONS.md first.
Task: implement milestone M1 from docs/milestones/M1-terminal-shell.md, nothing beyond it.
Steps: 1) restate the acceptance criteria and list files you will touch,
2) write tests first for pure logic, 3) implement in small commits,
4) run fmt, clippy -D warnings, tests, 5) report what is done, what is
deferred (add to docs/BACKLOG.md), and any decision you made.
Constraints: follow the locked decisions, add no unlisted dependencies
without justification, no unwrap outside tests, keep UI non-blocking.
If something in the spec is ambiguous, stop and ask me one concise question.
```
