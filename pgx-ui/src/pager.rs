//! Built-in pager for long text: scroll, search, wrap toggle.
//!
//! The pager renders from the full text but only walks the visible window,
//! so 10 MB of text scrolls smoothly.

use crate::theme::Theme;
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};

/// Pager state over one text document.
#[derive(Debug, Clone, Default)]
pub struct PagerState {
    pub open: bool,
    /// Full document text.
    pub text: String,
    /// Cached line count; recomputed only when the text changes.
    lines: usize,
    /// First visible line index.
    pub top: usize,
    /// Cursor line for search anchors.
    pub cursor: usize,
    pub wrap: bool,
    pub searching: bool,
    pub query: String,
    /// Line indices matching the current query, in order.
    pub matches: Vec<usize>,
    pub status: String,
}

impl PagerState {
    /// Open the pager with `text`.
    pub fn open(&mut self, text: &str) {
        self.text = text.to_owned();
        self.lines = text.lines().count();
        self.open = true;
        self.top = 0;
        self.cursor = 0;
        self.matches.clear();
        self.query.clear();
        self.searching = false;
        self.status.clear();
    }

    pub fn close(&mut self) {
        self.open = false;
        self.text.clear();
        self.lines = 0;
    }

    pub fn line_count(&self) -> usize {
        self.lines
    }

    /// Scroll by `delta` lines, clamped.
    pub fn scroll(&mut self, delta: isize, visible: usize) {
        let total = self.line_count();
        let max_top = total.saturating_sub(visible.saturating_sub(1));
        let next = (self.top as isize + delta).clamp(0, max_top as isize);
        self.top = next as usize;
        self.cursor = self.top;
    }

    /// Jump to the first/last line.
    pub fn goto(&mut self, end: bool, visible: usize) {
        let total = self.line_count();
        self.top = if end {
            total.saturating_sub(visible.saturating_sub(1))
        } else {
            0
        };
        self.cursor = self.top;
    }

    /// Run a line search; returns the number of matches.
    pub fn search(&mut self, query: &str) -> usize {
        self.query = query.to_owned();
        self.matches = self
            .text
            .lines()
            .enumerate()
            .filter(|(_, line)| line.contains(query))
            .map(|(index, _)| index)
            .collect();
        if let Some(first) = self.matches.first() {
            self.cursor = *first;
            self.top = *first;
        }
        self.matches.len()
    }

    /// Jump to the next/previous match.
    pub fn next_match(&mut self, forward: bool) {
        if self.matches.is_empty() {
            return;
        }
        let position = self
            .matches
            .iter()
            .position(|index| *index >= self.cursor)
            .unwrap_or(0);
        self.cursor = if forward {
            self.matches[(position + 1) % self.matches.len()]
        } else {
            self.matches[position.saturating_sub(1)]
        };
        self.top = self.cursor;
    }
}

/// Render the pager into `area`.
pub fn render(frame: &mut Frame<'_>, area: Rect, state: &PagerState, theme: &Theme) {
    let visible = area.height.saturating_sub(2) as usize;
    let width = area.width.saturating_sub(2) as usize;
    let mut lines = Vec::new();
    for (index, text) in state.text.lines().skip(state.top).take(visible).enumerate() {
        let index = state.top + index;
        let matched = state.matches.contains(&index);
        let style = if matched {
            Style::new().bg(theme.accent()).fg(theme.background())
        } else {
            Style::new().fg(theme.foreground())
        };
        let rendered = if state.wrap {
            wrap_line(text, width)
        } else {
            vec![truncate(text, width)]
        };
        for piece in rendered {
            lines.push(Line::from(Span::styled(piece, style)));
        }
    }
    let title = format!(
        "pager {}:{}{} {}",
        state.top + 1,
        state.line_count(),
        if state.wrap { " wrap" } else { "" },
        state.status
    );
    let widget = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .title(title)
            .border_style(Style::new().fg(theme.accent())),
    );
    frame.render_widget(widget, area);
}

fn truncate(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(width.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn wrap_line(text: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return vec![String::new()];
    }
    let mut out = Vec::new();
    let mut current = String::new();
    let mut count = 0;
    for ch in text.chars() {
        if count == width {
            out.push(std::mem::take(&mut current));
            count = 0;
        }
        current.push(ch);
        count += 1;
    }
    if !current.is_empty() || out.is_empty() {
        out.push(current);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::PagerState;

    fn pager(text: &str) -> PagerState {
        let mut state = PagerState::default();
        state.open(text);
        state
    }

    #[test]
    fn scroll_clamps() {
        let mut state = pager("a\nb\nc\nd\ne");
        state.scroll(10, 3);
        assert_eq!(state.top, 3);
        state.scroll(-100, 3);
        assert_eq!(state.top, 0);
    }

    #[test]
    fn goto_ends() {
        let text = (0..100)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut state = pager(&text);
        state.goto(true, 10);
        assert!(state.top > 90);
        state.goto(false, 10);
        assert_eq!(state.top, 0);
    }

    #[test]
    fn search_finds_and_jumps() {
        let mut state = pager("aaa\nbbb\nccc\nbbb");
        let count = state.search("bbb");
        assert_eq!(count, 2);
        assert_eq!(state.cursor, 1);
        state.next_match(true);
        assert_eq!(state.cursor, 3);
        state.next_match(false);
        assert_eq!(state.cursor, 1);
    }

    #[test]
    fn search_no_match() {
        let mut state = pager("aaa");
        assert_eq!(state.search("zzz"), 0);
        state.next_match(true); // must not panic
    }

    #[test]
    fn ten_million_bytes_scroll_fast() {
        // 10 MB of text: ~250k lines.
        let line = "x".repeat(40);
        let text = std::iter::repeat_n(line.as_str(), 250_000)
            .collect::<Vec<_>>()
            .join("\n");
        let mut state = PagerState::default();
        let started = std::time::Instant::now();
        state.open(&text);
        let open = started.elapsed();
        let started = std::time::Instant::now();
        for _ in 0..1000 {
            state.scroll(137, 40);
        }
        let scroll = started.elapsed();
        assert!(
            open < std::time::Duration::from_millis(200),
            "open {open:?}"
        );
        assert!(
            scroll < std::time::Duration::from_millis(100),
            "1000 scrolls over 10MB took {scroll:?}"
        );
    }

    #[test]
    fn wrap_breaks_long_lines() {
        let wrapped = super::wrap_line("abcdef", 3);
        assert_eq!(wrapped, vec!["abc", "def"]);
        let wrapped = super::wrap_line(&"ab".repeat(10), 5);
        assert_eq!(wrapped, vec!["ababa", "babab", "ababa", "babab"]);
    }
}
