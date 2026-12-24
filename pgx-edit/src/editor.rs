use crate::{
    buffer::Buffer,
    highlight::{self, TokenKind},
    mode::Mode,
    operator::Operator,
    register::Register,
    selection::Selection,
    undo::UndoStack,
};
use std::{cell::RefCell, rc::Rc};

#[derive(Debug, Clone)]
struct Snapshot {
    buffer: Buffer,
    selection: Selection,
    mode: Mode,
}

#[derive(Debug, Default)]
struct RenderCache {
    revision: u64,
    tokens: Rc<Vec<(usize, usize, TokenKind)>>,
    content_width: Option<usize>,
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
    pub left_col: usize,
    /// Render spaces/tabs with visible glyphs.
    pub show_whitespace: bool,
    /// Soft-wrap long lines instead of clipping at the pane edge.
    pub wrap: bool,
    undo: UndoStack<Snapshot>,
    revision: u64,
    cache: RefCell<RenderCache>,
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
            left_col: 0,
            show_whitespace: false,
            wrap: false,
            undo: UndoStack::default(),
            revision: 1,
            cache: RefCell::new(RenderCache::default()),
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            buffer: self.buffer.clone(),
            selection: self.selection,
            mode: self.mode,
        }
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.buffer = snapshot.buffer;
        self.selection = snapshot.selection.clamp(self.buffer.len_chars());
        self.mode = snapshot.mode;
        self.pending_operator = None;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn begin_change(&mut self) {
        self.undo.push(self.snapshot());
        self.revision = self.revision.wrapping_add(1);
    }

    /// Char-offset highlight tokens for the current buffer, cached per revision.
    pub fn highlighted_tokens(&self) -> Rc<Vec<(usize, usize, TokenKind)>> {
        let mut cache = self.cache.borrow_mut();
        if cache.revision != self.revision || cache.tokens.is_empty() {
            let text = self.buffer.text();
            let mut tokens = Vec::new();
            let mut previous_end = 0;
            let mut chars_so_far = 0;
            for token in highlight::lex(&text) {
                let start = chars_so_far + text[previous_end..token.start].chars().count();
                let end = start + text[token.start..token.end].chars().count();
                previous_end = token.end;
                chars_so_far = end;
                tokens.push((start, end, token.kind));
            }
            cache.tokens = Rc::new(tokens);
            cache.revision = self.revision;
            cache.content_width = None;
        }
        Rc::clone(&cache.tokens)
    }

    /// Widest visual line in cells, cached per revision.
    pub fn content_width(&self) -> usize {
        let mut cache = self.cache.borrow_mut();
        if cache.revision != self.revision {
            drop(cache);
            let _ = self.highlighted_tokens();
            cache = self.cache.borrow_mut();
        }
        if let Some(width) = cache.content_width {
            return width;
        }
        let width = (0..self.buffer.line_count())
            .map(|line| self.buffer.line_visual_width(line))
            .max()
            .unwrap_or(0);
        cache.content_width = Some(width);
        width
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
            let mode = self.mode;
            self.restore(snapshot);
            self.mode = mode;
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        if let Some(snapshot) = self.undo.redo(self.snapshot()) {
            let mode = self.mode;
            self.restore(snapshot);
            self.mode = mode;
            true
        } else {
            false
        }
    }

    /// Replace the buffer text as one undoable edit.
    pub fn set_text(&mut self, text: &str) {
        self.begin_change();
        let len = text.chars().count();
        self.buffer = Buffer::new(text);
        self.selection = Selection::point(len);
    }

    fn regex_matches(&self, pattern: &str, use_regex: bool) -> Result<Vec<(usize, usize)>, String> {
        if pattern.is_empty() {
            return Ok(Vec::new());
        }
        let source = if use_regex {
            pattern.to_owned()
        } else {
            regex::escape(pattern)
        };
        let re = regex::RegexBuilder::new(&source)
            .case_insensitive(true)
            .build()
            .map_err(|error| error.to_string())?;
        let text = self.buffer.text();
        let mut matches = Vec::new();
        for found in re.find_iter(&text) {
            if found.start() == found.end() {
                continue;
            }
            let start = text[..found.start()].chars().count();
            let end = start + text[found.start()..found.end()].chars().count();
            matches.push((start, end));
        }
        Ok(matches)
    }

    /// Number of matches for the pattern (literal or regex, case-insensitive).
    pub fn search_count(&self, pattern: &str, use_regex: bool) -> Result<usize, String> {
        Ok(self.regex_matches(pattern, use_regex)?.len())
    }

    /// Find the next/previous match, select it, and return total match count.
    pub fn search_with(
        &mut self,
        pattern: &str,
        forward: bool,
        use_regex: bool,
    ) -> Result<usize, String> {
        let matches = self.regex_matches(pattern, use_regex)?;
        let count = matches.len();
        if count == 0 {
            return Ok(0);
        }
        let (anchor, head) = self.selection.range();
        let cursor = if anchor != head {
            if forward { head } else { anchor }
        } else {
            head
        };
        let chosen = if forward {
            matches
                .iter()
                .find(|(start, _)| *start >= cursor)
                .or_else(|| matches.first())
        } else {
            matches
                .iter()
                .rev()
                .find(|(_, end)| *end <= cursor)
                .or_else(|| matches.last())
        };
        if let Some(&(start, end)) = chosen {
            self.set_selection(Selection {
                anchor: start,
                head: end,
            });
        }
        Ok(count)
    }

    /// Replace all matches; returns the number of replacements. Regex
    /// replacements support `$1` capture references, literals are verbatim.
    pub fn replace_all(
        &mut self,
        pattern: &str,
        replacement: &str,
        use_regex: bool,
    ) -> Result<usize, String> {
        let count = self.search_count(pattern, use_regex)?;
        if count == 0 {
            return Ok(0);
        }
        let source = if use_regex {
            pattern.to_owned()
        } else {
            regex::escape(pattern)
        };
        let re = regex::RegexBuilder::new(&source)
            .case_insensitive(true)
            .build()
            .map_err(|error| error.to_string())?;
        let text = self.buffer.text();
        let replaced = if use_regex {
            re.replace_all(&text, replacement).into_owned()
        } else {
            re.replace_all(&text, regex::NoExpand(replacement))
                .into_owned()
        };
        self.begin_change();
        self.buffer = Buffer::new(&replaced);
        self.selection = Selection::point(0);
        Ok(count)
    }

    /// Find the next (`forward`) or previous literal occurrence of `needle`,
    /// wrapping around, and select it. Matching is case-insensitive.
    pub fn search(&mut self, needle: &str, forward: bool) -> bool {
        self.search_with(needle, forward, false)
            .is_ok_and(|count| count > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::EditorState;
    use crate::{mode::Mode, selection::Selection};

    #[test]
    fn undo_keeps_current_mode() {
        let mut editor = EditorState::new("a");
        editor.set_mode(Mode::Insert);
        editor.insert_text(1, "bc");
        editor.set_mode(Mode::Normal);
        assert!(editor.undo());
        assert_eq!(editor.mode, Mode::Normal);
        assert_eq!(editor.buffer.text(), "a");
    }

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

    #[test]
    fn undo_snapshots_stay_fast_on_large_buffers() {
        let text = "select id, name from users;\n".repeat(2000);
        let mut editor = EditorState::new(&text);
        let end = editor.buffer.len_chars();
        let started = std::time::Instant::now();
        for i in 0..200 {
            editor.insert_text(end + i, "x");
        }
        for _ in 0..200 {
            assert!(editor.undo());
        }
        let elapsed = started.elapsed();
        assert_eq!(editor.buffer.text(), text);
        assert!(
            elapsed < std::time::Duration::from_millis(500),
            "edits and undo took {elapsed:?}"
        );
    }

    #[test]
    fn search_selects_next_match_and_wraps() {
        let mut editor = EditorState::new("foo bar foo");
        assert!(editor.search("foo", true));
        assert_eq!(editor.selection.range(), (0, 3));
        assert!(editor.search("foo", true));
        assert_eq!(editor.selection.range(), (8, 11));
        assert!(editor.search("foo", true));
        assert_eq!(editor.selection.range(), (0, 3));
    }

    #[test]
    fn search_backward_wraps_and_ignores_case() {
        let mut editor = EditorState::new("Foo bar foo");
        assert!(editor.search("FOO", false));
        assert_eq!(editor.selection.range(), (8, 11));
        assert!(editor.search("foo", false));
        assert_eq!(editor.selection.range(), (0, 3));
    }

    #[test]
    fn search_missing_returns_false() {
        let mut editor = EditorState::new("abc");
        assert!(!editor.search("zzz", true));
        assert!(!editor.search("", true));
    }

    #[test]
    fn search_is_unicode_case_insensitive() {
        let mut editor = EditorState::new("привет мир ПРИВЕТ");
        assert!(editor.search("ПРИВЕТ", true));
        assert_eq!(editor.selection.range(), (0, 6));
        assert!(editor.search("привет", true));
        assert_eq!(editor.selection.range(), (11, 17));

        let mut editor = EditorState::new("café CAFÉ");
        assert!(editor.search("CAFÉ", true));
        assert_eq!(editor.selection.range(), (0, 4));
    }
}
