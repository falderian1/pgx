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
            let start = state.selection.range().0;
            state.set_selection(Selection::point(start));
            state.set_mode(Mode::Insert);
        }
        Command::InsertAfter => {
            state.pending_operator = None;
            let end = state.selection.range().1;
            state.set_selection(Selection::point(end));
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
            let index = state.selection.range().1;
            state.insert_text(index, &text);
        }
        Command::DeleteBackward => {
            state.pending_operator = None;
            let head = state.selection.head();
            if head > 0 {
                let mode = state.mode;
                state.set_selection(Selection {
                    anchor: head - 1,
                    head,
                });
                operator::apply(state, Operator::Delete);
                state.set_mode(mode);
            }
        }
    }
}

fn apply_motion(state: &mut EditorState, motion: Motion) {
    let pending = state.pending_operator.take();
    let before = state.selection.head();
    let moved = motion::apply(&state.buffer, state.selection, state.mode, motion);

    let target_selection = if matches!(motion, Motion::SelectAll | Motion::SelectLine) {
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
    } else {
        state.pending_operator = Some(operator);
    }
}

#[cfg(test)]
mod tests {
    use super::{Command, apply};
    use crate::{editor::EditorState, mode::Mode, motion::Motion, operator::Operator};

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
    fn undo_command_restores() {
        let mut editor = EditorState::new("a");
        apply(&mut editor, Command::InsertText("bc".into()));
        apply(&mut editor, Command::Undo);
        assert_eq!(editor.buffer.text(), "a");
    }
}
