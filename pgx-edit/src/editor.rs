use crate::{
    buffer::Buffer,
    mode::Mode,
    operator::Operator,
    register::Register,
    selection::Selection,
    undo::UndoStack,
};

#[derive(Debug, Clone)]
struct Snapshot {
    text: String,
    selection: Selection,
    mode: Mode,
}

/// All editor state. Pure logic: no I/O, no UI, no DB.
#[derive(Debug)]
pub struct EditorState {
    pub buffer: Buffer,
    pub selection: Selection,
    pub mode: Mode,
    pub register: Register,
    pub pending_operator: Option<Operator>,
    pub scroll: usize,
    undo: UndoStack<Snapshot>,
}

impl EditorState {
    pub fn new(text: &str) -> Self {
        let len = text.chars().count();
        Self {
            buffer: Buffer::new(text),
            selection: Selection::point(len),
            mode: Mode::Normal,
            register: Register::default(),
            pending_operator: None,
            scroll: 0,
            undo: UndoStack::default(),
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            text: self.buffer.text(),
            selection: self.selection,
            mode: self.mode,
        }
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.buffer = Buffer::new(&snapshot.text);
        self.selection = snapshot.selection.clamp(self.buffer.len_chars());
        self.mode = snapshot.mode;
        self.pending_operator = None;
    }

    pub fn begin_change(&mut self) {
        self.undo.push(self.snapshot());
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
    }

    pub fn set_selection(&mut self, selection: Selection) {
        self.selection = selection.clamp(self.buffer.len_chars());
    }

    pub fn insert_text(&mut self, index: usize, text: &str) {
        if text.is_empty() {
            return;
        }
        self.begin_change();
        self.buffer.insert_str(index, text);
        let caret = index + text.chars().count();
        self.selection = Selection::point(caret);
    }

    pub fn delete_range(&mut self, start: usize, end: usize) {
        if start >= end {
            return;
        }
        self.begin_change();
        self.buffer.remove(start, end);
        self.selection = Selection::point(start.min(self.buffer.len_chars()));
    }

    pub fn undo(&mut self) -> bool {
        if let Some(snapshot) = self.undo.undo(self.snapshot()) {
            self.restore(snapshot);
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        if let Some(snapshot) = self.undo.redo(self.snapshot()) {
            self.restore(snapshot);
            true
        } else {
            false
        }
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }
}

#[cfg(test)]
mod tests {
    use super::EditorState;
    use crate::selection::Selection;

    #[test]
    fn undo_restores_text_and_selection() {
        let mut editor = EditorState::new("hello");
        editor.insert_text(5, " world");
        assert_eq!(editor.buffer.text(), "hello world");
        assert!(editor.undo());
        assert_eq!(editor.buffer.text(), "hello");
        assert_eq!(editor.selection, Selection::point(5));
    }

    #[test]
    fn redo_restores_change() {
        let mut editor = EditorState::new("a");
        editor.insert_text(1, "b");
        assert!(editor.undo());
        assert!(editor.redo());
        assert_eq!(editor.buffer.text(), "ab");
    }
}
