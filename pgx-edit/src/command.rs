use crate::{
    editor::EditorState,
    mode::Mode,
    motion::{self, Motion},
    operator::{self, Operator},
    selection::Selection,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AwaitChar {
    Find,
    Till,
    FindBack,
    TillBack,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Motion(Motion),
    Operator(Operator),
    Mode(Mode),
    InsertBefore,
    InsertAfter,
    InsertLineStart,
    InsertLineEnd,
    OpenBelow,
    OpenAbove,
    Undo,
    Redo,
    AwaitChar(AwaitChar),
    InsertText(String),
    DeleteBackward,
    DeleteForward,
    SearchStart,
    SearchNext,
    SearchPrev,
}

pub fn apply(state: &mut EditorState, command: Command) {
    match command {
        Command::Motion(motion) => apply_motion(state, motion),
        Command::Operator(operator) => apply_operator(state, operator),
        Command::Mode(mode) => {
            state.pending_operator = None;
            state.set_mode(mode);
        }
        Command::InsertBefore => {
            state.pending_operator = None;
            let head = state.buffer.snap_grapheme_boundary(state.selection.head());
            state.set_selection(Selection::point(head));
            state.set_mode(Mode::Insert);
        }
        Command::InsertAfter => {
            state.pending_operator = None;
            // Insert after the character/grapheme under the cursor head,
            // unless already at the line end (Helix semantics).
            let head = state.buffer.snap_grapheme_boundary(state.selection.head());
            let line_end = state.buffer.line_end(state.buffer.line_of(head));
            let target = if head < line_end {
                state.buffer.next_grapheme_boundary(head).min(line_end)
            } else {
                head
            };
            state.set_selection(Selection::point(target));
            state.set_mode(Mode::Insert);
        }
        Command::InsertLineStart => {
            state.pending_operator = None;
            let line = state.buffer.line_of(state.selection.head());
            state.set_selection(Selection::point(state.buffer.line_start(line)));
            state.set_mode(Mode::Insert);
        }
        Command::InsertLineEnd => {
            state.pending_operator = None;
            let line = state.buffer.line_of(state.selection.head());
            state.set_selection(Selection::point(state.buffer.line_end(line)));
            state.set_mode(Mode::Insert);
        }
        Command::OpenBelow => {
            state.pending_operator = None;
            let line = state.buffer.line_of(state.selection.head());
            let at = state.buffer.line_end(line);
            state.insert_text(at, "\n");
            state.set_mode(Mode::Insert);
        }
        Command::OpenAbove => {
            state.pending_operator = None;
            let line = state.buffer.line_of(state.selection.head());
            let at = state.buffer.line_start(line);
            state.insert_text(at, "\n");
            state.set_selection(Selection::point(at));
            state.set_mode(Mode::Insert);
        }
        Command::Undo => {
            state.pending_operator = None;
            let _ = state.undo();
        }
        Command::Redo => {
            state.pending_operator = None;
            let _ = state.redo();
        }
        Command::AwaitChar(_) => {}
        Command::InsertText(text) => {
            state.pending_operator = None;
            let (start, end) = state.selection.range();
            if start < end || !text.is_empty() {
                state.begin_change();
                if start < end {
                    state.buffer.remove(start, end);
                }
                if !text.is_empty() {
                    state.buffer.insert_str(start, &text);
                }
                let caret = start + text.chars().count();
                state.set_selection(Selection::point(caret));
            }
        }
        Command::DeleteBackward => {
            state.pending_operator = None;
            let head = state.selection.head();
            if head > 0 {
                let start = state.buffer.prev_grapheme_boundary(head);
                let mode = state.mode;
                state.set_selection(Selection {
                    anchor: start,
                    head,
                });
                operator::apply(state, Operator::Delete);
                state.set_mode(mode);
            }
        }
        Command::DeleteForward => {
            state.pending_operator = None;
            let head = state.selection.head();
            if head < state.buffer.len_chars() {
                let start = state.buffer.snap_grapheme_boundary(head);
                let end = state.buffer.next_grapheme_boundary(start);
                if start < end {
                    let mode = state.mode;
                    state.set_selection(Selection {
                        anchor: start,
                        head: end,
                    });
                    operator::apply(state, Operator::Delete);
                    state.set_mode(mode);
                }
            }
        }
        // Search is driven by the app state machine with a prompt.
        Command::SearchStart | Command::SearchNext | Command::SearchPrev => {}
    }
}

fn apply_motion(state: &mut EditorState, motion: Motion) {
    let pending = state.pending_operator.take();
    let before = state.selection.head();
    let moved = motion::apply(&state.buffer, state.selection, state.mode, motion);

    let target_selection = if state.mode == Mode::Insert {
        Selection::point(moved.head())
    } else if matches!(motion, Motion::SelectAll | Motion::SelectLine) || state.mode == Mode::Select
    {
        moved
    } else {
        Selection {
            anchor: before,
            head: moved.head(),
        }
    };
    state.set_selection(target_selection);

    if let Some(operator) = pending {
        operator::apply(state, operator);
    }
}

fn apply_operator(state: &mut EditorState, operator: Operator) {
    if matches!(operator, Operator::Paste | Operator::PasteBefore) {
        state.pending_operator = None;
        operator::apply(state, operator);
    } else if state.selection.anchor != state.selection.head {
        // Selection-first: an existing selection is acted on immediately.
        state.pending_operator = None;
        operator::apply(state, operator);
    } else {
        state.pending_operator = Some(operator);
    }
}

#[cfg(test)]
mod tests {
    use super::{Command, apply};
    use crate::{
        editor::EditorState, mode::Mode, motion::Motion, operator::Operator, selection::Selection,
    };

    #[test]
    fn delete_forward_removes_char_under_cursor() {
        let mut editor = EditorState::new("abc");
        editor.set_selection(Selection::point(1));
        apply(&mut editor, Command::DeleteForward);
        assert_eq!(editor.buffer.text(), "ac");
        assert_eq!(editor.selection.head(), 1);
    }

    #[test]
    fn delete_forward_at_eof_is_noop() {
        let mut editor = EditorState::new("abc");
        editor.set_selection(Selection::point(3));
        apply(&mut editor, Command::DeleteForward);
        assert_eq!(editor.buffer.text(), "abc");
    }

    #[test]
    fn operator_applies_to_existing_selection() {
        let mut editor = EditorState::new("abc");
        editor.set_selection(Selection { anchor: 0, head: 1 });
        apply(&mut editor, Command::Operator(Operator::Delete));
        assert_eq!(editor.buffer.text(), "bc");
    }

    #[test]
    fn delete_word_motion() {
        let mut editor = EditorState::new("one two three");
        editor.set_selection(crate::selection::Selection::point(0));
        apply(&mut editor, Command::Operator(Operator::Delete));
        apply(&mut editor, Command::Motion(Motion::WordForward));
        assert_eq!(editor.buffer.text(), "two three");
    }

    #[test]
    fn insert_after_command() {
        let mut editor = EditorState::new("abc");
        apply(&mut editor, Command::InsertAfter);
        assert_eq!(editor.mode, Mode::Insert);
        assert_eq!(editor.selection.head(), 3);
    }

    #[test]
    fn insert_after_moves_past_cursor_char() {
        let mut editor = EditorState::new("abc");
        editor.set_selection(Selection::point(1));
        apply(&mut editor, Command::InsertAfter);
        assert_eq!(editor.selection.head(), 2);
    }

    #[test]
    fn undo_command_restores() {
        let mut editor = EditorState::new("a");
        apply(&mut editor, Command::InsertText("bc".into()));
        apply(&mut editor, Command::Undo);
        assert_eq!(editor.buffer.text(), "a");
    }

    #[test]
    fn insert_text_replaces_active_selection() {
        let mut editor = EditorState::new("hello world");
        editor.set_selection(Selection {
            anchor: 6,
            head: 11,
        });
        apply(&mut editor, Command::InsertText("pgx".into()));
        assert_eq!(editor.buffer.text(), "hello pgx");
        assert_eq!(editor.selection.head(), 9);
        apply(&mut editor, Command::Undo);
        assert_eq!(editor.buffer.text(), "hello world");
    }

    #[test]
    fn select_mode_motion_preserves_original_anchor() {
        let mut editor = EditorState::new("abcdef");
        editor.set_selection(Selection::point(2));
        apply(&mut editor, Command::Mode(Mode::Select));
        apply(&mut editor, Command::Motion(Motion::Right));
        assert_eq!(editor.selection, Selection { anchor: 2, head: 3 });
        apply(&mut editor, Command::Motion(Motion::Right));
        assert_eq!(editor.selection, Selection { anchor: 2, head: 4 });
        apply(&mut editor, Command::Motion(Motion::Left));
        assert_eq!(editor.selection, Selection { anchor: 2, head: 3 });
    }

    #[test]
    fn delete_backward_removes_grapheme_cluster() {
        let mut editor = EditorState::new("ae\u{0301}b");
        editor.set_selection(Selection::point(3));
        apply(&mut editor, Command::DeleteBackward);
        assert_eq!(editor.buffer.text(), "ab");
        assert_eq!(editor.selection.head(), 1);
    }

    #[test]
    fn delete_forward_removes_combining_and_zwj_grapheme_clusters() {
        let mut editor = EditorState::new("ae\u{0301}b");
        editor.set_selection(Selection::point(1));
        apply(&mut editor, Command::DeleteForward);
        assert_eq!(editor.buffer.text(), "ab");

        let mut editor = EditorState::new("a👩\u{200D}💻b");
        editor.set_selection(Selection::point(1));
        apply(&mut editor, Command::DeleteForward);
        assert_eq!(editor.buffer.text(), "ab");
    }

    #[test]
    fn insert_before_and_after_use_cursor_head_not_range_endpoints() {
        // Reverse selection: head=1 ('b'), InsertAfter goes after 'b' -> index 2.
        let mut editor = EditorState::new("abc");
        editor.set_selection(Selection { anchor: 2, head: 1 });
        apply(&mut editor, Command::InsertAfter);
        assert_eq!(editor.selection.head(), 2);
        assert_eq!(editor.mode, Mode::Insert);

        // Forward selection: head=2 ('c'), InsertBefore stays before 'c' -> 2.
        let mut editor = EditorState::new("abc");
        editor.set_selection(Selection { anchor: 1, head: 2 });
        apply(&mut editor, Command::InsertBefore);
        assert_eq!(editor.selection.head(), 2);
        assert_eq!(editor.mode, Mode::Insert);

        // gg from EOF creates a reverse selection anchored at EOF; 'a' must
        // follow the cursor head at 0, not the old range end at EOF.
        let mut editor = EditorState::new("abc");
        apply(&mut editor, Command::Motion(Motion::DocStart));
        assert_eq!(editor.selection, Selection { anchor: 3, head: 0 });
        apply(&mut editor, Command::InsertAfter);
        assert_eq!(editor.selection.head(), 1);
        assert_eq!(editor.mode, Mode::Insert);
    }

    #[test]
    fn insert_before_and_after_do_not_split_combining_mark() {
        let mut editor = EditorState::new("ae\u{0301}b");
        editor.set_selection(Selection::point(2));
        apply(&mut editor, Command::InsertBefore);
        assert_eq!(editor.selection.head(), 1);
        apply(&mut editor, Command::InsertText("X".into()));
        assert_eq!(editor.buffer.text(), "aXe\u{0301}b");

        let mut editor = EditorState::new("ae\u{0301}b");
        editor.set_selection(Selection::point(1));
        apply(&mut editor, Command::InsertAfter);
        assert_eq!(editor.selection.head(), 3);
        apply(&mut editor, Command::InsertText("X".into()));
        assert_eq!(editor.buffer.text(), "ae\u{0301}Xb");
    }
}
