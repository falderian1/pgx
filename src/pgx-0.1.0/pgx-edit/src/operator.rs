use crate::{editor::EditorState, mode::Mode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operator {
    Delete,
    Change,
    Yank,
    Paste,
    PasteBefore,
    Indent,
    Outdent,
    SwapCase,
}

pub fn apply(state: &mut EditorState, operator: Operator) {
    match operator {
        Operator::Delete => delete(state, Mode::Normal),
        Operator::Change => delete(state, Mode::Insert),
        Operator::Yank => yank(state),
        Operator::Paste => paste(state, false),
        Operator::PasteBefore => paste(state, true),
        Operator::Indent => shift_lines(state, true),
        Operator::Outdent => shift_lines(state, false),
        Operator::SwapCase => swap_case(state),
    }
}

fn targets(state: &EditorState) -> (usize, usize) {
    let (start, end) = state.selection.range();
    if start < end {
        (start, end)
    } else {
        let head = state.selection.head();
        let end = (head + 1).min(state.buffer.len_chars());
        (head, end)
    }
}

fn yank(state: &mut EditorState) {
    let (start, end) = targets(state);
    state.register.yank(&state.buffer, start, end);
    state.selection = state.selection.collapse_to_anchor();
}

fn delete(state: &mut EditorState, mode: Mode) {
    let (start, end) = targets(state);
    state.register.yank(&state.buffer, start, end);
    state.delete_range(start, end);
    state.set_mode(mode);
}

fn paste(state: &mut EditorState, before: bool) {
    let value = state.register.get().to_owned();
    if value.is_empty() {
        return;
    }
    let (start, end) = state.selection.range();
    let index = if before { start } else { end };
    state.insert_text(index, &value);
}

fn shift_lines(state: &mut EditorState, indent: bool) {
    let (start, end) = state.selection.range();
    let first = state.buffer.line_of(start);
    let last = state.buffer.line_of(end.saturating_sub(1).max(start));
    let starts: Vec<usize> = (first..=last)
        .map(|line| state.buffer.line_start(line))
        .collect();

    state.begin_change();
    if indent {
        for &position in starts.iter().rev() {
            state.buffer.insert_str(position, "  ");
        }
    } else {
        for &position in starts.iter().rev() {
            let mut remove = 0;
            while remove < 2 && state.buffer.char_at(position + remove) == Some(' ') {
                remove += 1;
            }
            if remove > 0 {
                state.buffer.remove(position, position + remove);
            }
        }
    }
}

fn swap_case(state: &mut EditorState) {
    let (start, end) = targets(state);
    if start >= end {
        return;
    }
    let swapped: String = state
        .buffer
        .slice(start, end)
        .chars()
        .map(|ch| {
            if ch.is_uppercase() {
                ch.to_lowercase().collect::<String>()
            } else {
                ch.to_uppercase().collect::<String>()
            }
        })
        .collect();

    state.begin_change();
    state.buffer.remove(start, end);
    state.buffer.insert_str(start, &swapped);
}

#[cfg(test)]
mod tests {
    use super::{Operator, apply};
    use crate::{editor::EditorState, mode::Mode, selection::Selection};

    #[test]
    fn delete_yanks_and_clears_selection() {
        let mut editor = EditorState::new("hello world");
        editor.set_selection(Selection {
            anchor: 6,
            head: 11,
        });
        apply(&mut editor, Operator::Delete);
        assert_eq!(editor.buffer.text(), "hello ");
        assert_eq!(editor.register.get(), "world");
        assert_eq!(editor.mode, Mode::Normal);
    }

    #[test]
    fn indent_and_outdent_lines() {
        let mut editor = EditorState::new("a\nb");
        editor.set_selection(Selection { anchor: 0, head: 3 });
        apply(&mut editor, Operator::Indent);
        assert_eq!(editor.buffer.text(), "  a\n  b");
        editor.set_selection(Selection {
            anchor: 0,
            head: editor.buffer.len_chars(),
        });
        apply(&mut editor, Operator::Outdent);
        assert_eq!(editor.buffer.text(), "a\nb");
    }

    #[test]
    fn swap_case() {
        let mut editor = EditorState::new("Hello");
        editor.set_selection(Selection { anchor: 0, head: 5 });
        apply(&mut editor, Operator::SwapCase);
        assert_eq!(editor.buffer.text(), "hELLO");
    }

    #[test]
    fn swap_case_handles_expanding_case_mappings() {
        let mut editor = EditorState::new("Straße");
        editor.set_selection(Selection { anchor: 0, head: 6 });
        apply(&mut editor, Operator::SwapCase);
        assert_eq!(editor.buffer.text(), "sTRASSE");
    }

    #[test]
    fn yank_at_eof_keeps_previous_register() {
        let mut editor = EditorState::new("abc");
        editor.register.set("keep".into());
        editor.set_selection(Selection::point(3));
        apply(&mut editor, Operator::Yank);
        assert_eq!(editor.register.get(), "keep");
    }
}
