use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthChar;

/// Rope-backed text buffer. All positions are character indices, not bytes.
#[derive(Debug, Clone)]
pub struct Buffer {
    rope: Rope,
}

impl Buffer {
    pub fn new(text: &str) -> Self {
        Self {
            rope: Rope::from_str(text),
        }
    }

    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    pub fn len_chars(&self) -> usize {
        self.rope.len_chars()
    }

    pub fn is_empty(&self) -> bool {
        self.len_chars() == 0
    }

    pub fn char_at(&self, index: usize) -> Option<char> {
        (index < self.len_chars()).then(|| self.rope.char(index))
    }

    pub fn slice(&self, start: usize, end: usize) -> String {
        if start >= end || start >= self.len_chars() {
            return String::new();
        }
        let end = end.min(self.len_chars());
        self.rope.slice(start..end).to_string()
    }

    pub fn insert_str(&mut self, index: usize, text: &str) {
        let index = index.min(self.len_chars());
        self.rope.insert(index, text);
    }

    pub fn remove(&mut self, start: usize, end: usize) {
        if start < end && start < self.len_chars() {
            let end = end.min(self.len_chars());
            self.rope.remove(start..end);
        }
    }

    pub fn line_count(&self) -> usize {
        self.rope.len_lines()
    }

    pub fn line_of(&self, index: usize) -> usize {
        self.rope.char_to_line(index.min(self.len_chars()))
    }

    pub fn line_start(&self, line: usize) -> usize {
        self.rope
            .line_to_char(line.min(self.line_count().saturating_sub(1)))
    }

    /// Character index of the newline terminating `line`, or EOF for the last line.
    pub fn line_end(&self, line: usize) -> usize {
        let start = self.line_start(line);
        let next_start = if line + 1 < self.line_count() {
            self.rope.line_to_char(line + 1)
        } else {
            self.len_chars()
        };
        if next_start > start && self.char_at(next_start - 1) == Some('\n') {
            next_start - 1
        } else {
            next_start
        }
    }

    pub fn column(&self, index: usize) -> usize {
        index.saturating_sub(self.line_start(self.line_of(index)))
    }

    /// Character index at or after `column` display cells on a line.
    pub fn char_at_visual_column(&self, line: usize, column: usize) -> usize {
        let start = self.line_start(line);
        let end = self.line_end(line);
        let mut width = 0;
        for index in start..end {
            if width >= column {
                return index;
            }
            width += self
                .char_at(index)
                .and_then(UnicodeWidthChar::width)
                .unwrap_or(0);
        }
        end
    }

    /// Display-cell column of a character index on its line.
    pub fn visual_column(&self, index: usize) -> usize {
        let start = self.line_start(self.line_of(index));
        (start..index.min(self.len_chars()))
            .filter_map(|i| self.char_at(i))
            .map(|ch| ch.width().unwrap_or(0))
            .sum()
    }

    /// Grapheme count, used by tests that check combining marks stay intact.
    pub fn grapheme_count(&self, start: usize, end: usize) -> usize {
        self.slice(start, end).graphemes(true).count()
    }

    pub fn word_forward(&self, from: usize) -> usize {
        let mut i = from.min(self.len_chars());
        while let Some(ch) = self.char_at(i) {
            if !is_word_char(ch) {
                break;
            }
            i += 1;
        }
        while let Some(ch) = self.char_at(i) {
            if is_word_char(ch) {
                break;
            }
            i += 1;
        }
        i
    }

    pub fn word_backward(&self, from: usize) -> usize {
        let mut i = from.min(self.len_chars());
        while i > 0 && self.char_at(i - 1).is_some_and(|ch| !is_word_char(ch)) {
            i -= 1;
        }
        while i > 0 && self.char_at(i - 1).is_some_and(is_word_char) {
            i -= 1;
        }
        i
    }

    pub fn word_end(&self, from: usize) -> usize {
        let mut i = from.min(self.len_chars());
        while let Some(ch) = self.char_at(i) {
            if is_word_char(ch) {
                break;
            }
            i += 1;
        }
        while let Some(ch) = self.char_at(i + 1) {
            if !is_word_char(ch) {
                break;
            }
            i += 1;
        }
        i.min(self.len_chars())
    }

    pub fn find_char(&self, from: usize, ch: char) -> Option<usize> {
        (from..self.len_chars()).find(|&i| self.rope.char(i) == ch)
    }

    pub fn find_char_backward(&self, from: usize, ch: char) -> Option<usize> {
        (0..from.min(self.len_chars()))
            .rev()
            .find(|&i| self.rope.char(i) == ch)
    }
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

#[cfg(test)]
mod tests {
    use super::Buffer;

    #[test]
    fn line_and_column_positions() {
        let buffer = Buffer::new("abc\ndéf\n");
        assert_eq!(buffer.line_count(), 3);
        assert_eq!(buffer.line_of(4), 1);
        assert_eq!(buffer.line_start(1), 4);
        assert_eq!(buffer.line_end(1), 7);
        assert_eq!(buffer.column(6), 2);
    }

    #[test]
    fn word_motions() {
        let buffer = Buffer::new("one two_three");
        assert_eq!(buffer.word_forward(0), 4);
        assert_eq!(buffer.word_forward(4), 13);
        assert_eq!(buffer.word_backward(13), 4);
        assert_eq!(buffer.word_end(0), 2);
    }

    #[test]
    fn insert_and_remove_use_char_indices() {
        let mut buffer = Buffer::new("aéz");
        buffer.insert_str(2, "X");
        assert_eq!(buffer.text(), "aéXz");
        buffer.remove(1, 3);
        assert_eq!(buffer.text(), "az");
    }
}
