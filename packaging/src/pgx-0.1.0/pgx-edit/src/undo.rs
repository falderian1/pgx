/// Snapshot-based undo/redo with a bounded history.
#[derive(Debug)]
pub struct UndoStack<T: Clone> {
    past: Vec<T>,
    future: Vec<T>,
    cap: usize,
}

impl<T: Clone> Default for UndoStack<T> {
    fn default() -> Self {
        Self {
            past: Vec::new(),
            future: Vec::new(),
            cap: 200,
        }
    }
}

impl<T: Clone> UndoStack<T> {
    /// Record the state *before* a mutation.
    pub fn push(&mut self, before: T) {
        if self.past.len() == self.cap {
            self.past.remove(0);
        }
        self.past.push(before);
        self.future.clear();
    }

    pub fn undo(&mut self, current: T) -> Option<T> {
        let previous = self.past.pop()?;
        self.future.push(current);
        Some(previous)
    }

    pub fn redo(&mut self, current: T) -> Option<T> {
        let next = self.future.pop()?;
        self.past.push(current);
        Some(next)
    }

    pub fn len(&self) -> usize {
        self.past.len()
    }

    pub fn is_empty(&self) -> bool {
        self.past.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::UndoStack;

    #[test]
    fn undo_and_redo_round_trip() {
        let mut stack = UndoStack::default();
        stack.push("a");
        stack.push("b");
        assert_eq!(stack.undo("c"), Some("b"));
        assert_eq!(stack.undo("b"), Some("a"));
        assert_eq!(stack.redo("a"), Some("b"));
        assert_eq!(stack.redo("b"), Some("c"));
        assert_eq!(stack.redo("c"), None);
    }

    #[test]
    fn new_edit_clears_redo() {
        let mut stack = UndoStack::default();
        stack.push("a");
        let _ = stack.undo("b");
        stack.push("c");
        assert_eq!(stack.redo("c"), None);
    }
}
