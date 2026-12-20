# M2 — Editor engine

| Field | Value |
| --- | --- |
| Cycle | 3 |
| Depends on | M1 |
| Unblocks | M3 (run selection), M7 (completion popup), M8 (buffers) |
| Est. sessions | 3–4 |

## Goal

Implement the selection-first Helix-style text engine on `ropey` as a pure, heavily tested
crate, then wire it to the M1 shell with mouse, paste, and a data-driven keymap.

## Scope

**In:**
- Rope buffer, cursor/selection model, Normal / Insert / Select modes.
- Motions from §4: `hjkl`, `w b e`, `gh gl`, `gg ge`, `f/t` + char, `%`, `x`, `;`, `v`.
- Operators: `d c y p P`, `u U` undo/redo, `>` `<` indent, `~` case.
- Registers: yank ring plus system clipboard.
- Keymap trie (data, not `match` arms) and which-key popup.
- Mouse: click to place cursor, drag select, double-click word, wheel scroll.
- Bracketed paste as a single insert.
- SQL syntax highlighting via a small hand-written lexer (no tree-sitter).
- `.` repeat is explicitly out of scope for v1.

**Out:**
- Multi-cursor, LSP, macros (backlog).
- Statement splitting (M3).

## Deliverables

| Crate | Files |
| --- | --- |
| `pgx-edit` | `src/lib.rs`, `src/buffer.rs`, `src/selection.rs`, `src/mode.rs`, `src/motion.rs`, `src/operator.rs`, `src/undo.rs`, `src/register.rs`, `src/keymap.rs`, `src/highlight.rs` |
| `pgx-ui` | `src/editor.rs`, `src/which_key.rs` |
| `pgx` | keymap wiring in `src/action.rs`, `src/event.rs` |

## Acceptance criteria

> A 200-case table-driven test suite on motions/operators passes and the editor is
> comfortable for real SQL editing.

## Test plan

- **Unit:** 200+ table-driven motion/operator cases, including Unicode and edge-of-buffer.
- **Property:** undo/redo returns the buffer to the prior state for random edit sequences.
- **Snapshot:** cursor, selection, which-key, and highlight states under `TestBackend`.
- **Perf:** keystroke → redraw stays under the frame budget on a 10k-line buffer.

## Risks addressed

- **R6** — `unicode-width` / `unicode-segmentation` for cursor and highlight alignment.
- **R13** — bracketed paste, mouse protocol differences.
- **R4** — editing stays pure/synchronous; no I/O in motions.

## Decisions to log

- Undo model (stack vs tree) and its memory cap.
- Clipboard crate and OSC 52 fallback trigger.
- Highlighting token set for v1.

## Definition of done

- [ ] 200-case suite green.
- [ ] Every binding lives in the keymap table.
- [ ] Which-key renders from the keymap, not hardcoded text.
- [ ] Unicode and wide-char cases pass.
- [ ] Deferred editing features listed in `docs/BACKLOG.md`.

## Prompt

```
Role: senior Rust engineer working in this repo. Read AGENTS.md and docs/DECISIONS.md first.
Task: implement milestone M2 from docs/milestones/M2-editor-engine.md, nothing beyond it.
Steps: 1) restate the acceptance criteria and list files you will touch,
2) write tests first for pure logic, 3) implement in small commits,
4) run fmt, clippy -D warnings, tests, 5) report what is done, what is
deferred (add to docs/BACKLOG.md), and any decision you made.
Constraints: follow the locked decisions, add no unlisted dependencies
without justification, no unwrap outside tests, keep UI non-blocking.
If something in the spec is ambiguous, stop and ask me one concise question.
```
