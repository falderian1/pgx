use crate::{buffer::Buffer, mode::Mode, selection::Selection};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    WordForward,
    WordBackward,
    WordEnd,
    LineStart,
    LineEnd,
    DocStart,
    DocEnd,
    Find(char),
    Till(char),
    FindBack(char),
    TillBack(char),
    SelectAll,
    SelectLine,
    Collapse,
}

/// Compute a new selection. In Select mode the anchor is kept; otherwise motions collapse.
pub fn apply(buffer: &Buffer, selection: Selection, mode: Mode, motion: Motion) -> Selection {
    if matches!(motion, Motion::SelectAll) {
        return Selection {
            anchor: 0,
            head: buffer.len_chars(),
        };
    }
    if matches!(motion, Motion::SelectLine) {
        let line = buffer.line_of(selection.head());
        let start = buffer.line_start(line);
        let end = if line + 1 < buffer.line_count() {
            buffer.line_start(line + 1)
        } else {
            buffer.len_chars()
        };
        return Selection { anchor: start, head: end };
    }
    if matches!(motion, Motion::Collapse) {
        return selection.collapse_to_head();
    }

    let head = selection.head();
    let target = match motion {
        Motion::Left => head.saturating_sub(1),
        Motion::Right => (head + 1).min(buffer.len_chars()),
        Motion::Up | Motion::Down => {
            let line = buffer.line_of(head);
            let column = buffer.column(head);
            let next_line = if motion == Motion::Up {
                line.saturating_sub(1)
            } else {
                (line + 1).min(buffer.line_count().saturating_sub(1))
            };
            let start = buffer.line_start(next_line);
            let end = buffer.line_end(next_line);
            (start + column).min(end)
        }
        Motion::WordForward => buffer.word_forward(head),
        Motion::WordBackward => buffer.word_backward(head),
        Motion::WordEnd => buffer.word_end(head),
        Motion::LineStart => buffer.line_start(buffer.line_of(head)),
        Motion::LineEnd => buffer.line_end(buffer.line_of(head)),
        Motion::DocStart => 0,
        Motion::DocEnd => buffer.len_chars(),
        Motion::Find(ch) => buffer
            .find_char(head + 1, ch)
            .unwrap_or_else(|| buffer.len_chars()),
        Motion::Till(ch) => buffer
            .find_char(head + 1, ch)
            .map(|found| found.saturating_sub(1))
            .unwrap_or_else(|| buffer.len_chars()),
        Motion::FindBack(ch) => buffer
            .find_char_backward(head, ch)
            .unwrap_or(0),
        Motion::TillBack(ch) => buffer
            .find_char_backward(head, ch)
            .map(|found| (found + 1).min(buffer.len_chars()))
            .unwrap_or(0),
        Motion::SelectAll | Motion::SelectLine | Motion::Collapse => head,
    };

    let target = target.min(buffer.len_chars());
    if mode == Mode::Select {
        selection.with_head(target)
    } else {
        Selection::point(target)
    }
}

#[cfg(test)]
mod tests {
    use super::{apply, Motion};
    use crate::{buffer::Buffer, mode::Mode, selection::Selection};

    #[test]
    fn word_and_line_motions() {
        let buffer = Buffer::new("one two\nthree four");
        let mut selection = Selection::point(0);
        selection = apply(&buffer, selection, Mode::Normal, Motion::WordForward);
        assert_eq!(selection.head(), 4);
        selection = apply(&buffer, selection, Mode::Normal, Motion::LineEnd);
        assert_eq!(selection.head(), 7);
        selection = apply(&buffer, selection, Mode::Normal, Motion::DocEnd);
        assert_eq!(selection.head(), 18);
    }

    #[test]
    fn select_mode_keeps_anchor() {
        let buffer = Buffer::new("abcdef");
        let selection = apply(
            &buffer,
            Selection::point(2),
            Mode::Select,
            Motion::Right,
        );
        assert_eq!(selection.range(), (2, 3));
    }
}
