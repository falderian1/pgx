/// Selection-first cursor: `anchor` stays fixed while `head` moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn point(index: usize) -> Self {
        Self {
            anchor: index,
            head: index,
        }
    }

    pub fn range(self) -> (usize, usize) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }

    pub fn is_empty(self) -> bool {
        self.anchor == self.head
    }

    pub fn head(self) -> usize {
        self.head
    }

    pub fn with_head(mut self, head: usize) -> Self {
        self.head = head;
        self
    }

    pub fn collapse_to_head(mut self) -> Self {
        self.anchor = self.head;
        self
    }

    pub fn collapse_to_anchor(mut self) -> Self {
        self.head = self.anchor;
        self
    }

    pub fn flip(mut self) -> Self {
        std::mem::swap(&mut self.anchor, &mut self.head);
        self
    }

    pub fn clamp(mut self, len: usize) -> Self {
        self.anchor = self.anchor.min(len);
        self.head = self.head.min(len);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::Selection;

    #[test]
    fn range_is_ordered() {
        let selection = Selection { anchor: 8, head: 3 };
        assert_eq!(selection.range(), (3, 8));
        assert!(!selection.is_empty());
    }

    #[test]
    fn collapse_and_flip() {
        let selection = Selection { anchor: 2, head: 6 }.collapse_to_head();
        assert!(selection.is_empty());
        assert_eq!(selection.flip(), Selection::point(6));
    }
}
