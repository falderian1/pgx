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
    widgets::{Block, Borders, Clear, Paragraph},
};
use regex::RegexBuilder;
use std::cell::Cell;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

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
    /// Treat `query` as a regular expression when true; literal text otherwise.
    pub search_regex: bool,
    /// Match search case-sensitively when true.
    pub case_sensitive: bool,
    /// Line indices matching the current query, in order.
    pub matches: Vec<usize>,
    pub status: String,
    /// Wrapped display rows of the line at `top` to skip (wrap mode only).
    visual_offset: usize,
    /// Last rendered inner width, so legacy scroll/goto can stay wrap-aware.
    last_width: Cell<usize>,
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
        self.visual_offset = 0;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.text.clear();
        self.lines = 0;
        self.visual_offset = 0;
    }

    pub fn line_count(&self) -> usize {
        self.lines
    }

    /// Scroll by `delta` lines, clamped.
    pub fn scroll(&mut self, delta: isize, visible: usize) {
        if self.wrap {
            let width = self.last_width.get();
            if width > 0 {
                self.scroll_visual(delta, visible.saturating_sub(1).max(1), width);
                return;
            }
        }
        let total = self.line_count();
        let max_top = total.saturating_sub(visible.saturating_sub(1));
        let next = (self.top as isize + delta).clamp(0, max_top as isize);
        self.top = next as usize;
        self.cursor = self.top;
        self.visual_offset = 0;
    }

    /// Jump to the first/last line.
    pub fn goto(&mut self, end: bool, visible: usize) {
        if self.wrap {
            let width = self.last_width.get();
            if width > 0 {
                self.goto_visual(end, visible.saturating_sub(1).max(1), width);
                return;
            }
        }
        let total = self.line_count();
        self.top = if end {
            total.saturating_sub(visible.saturating_sub(1))
        } else {
            0
        };
        self.cursor = self.top;
        self.visual_offset = 0;
    }

    /// Total display rows after wrapping at `width` (logical lines when unwrapped).
    pub fn visual_line_count(&self, width: usize) -> usize {
        if !self.wrap {
            return self.line_count();
        }
        self.text.lines().map(|line| wrap_count(line, width)).sum()
    }

    /// Scroll by `delta` visual rows, treating wrapped pieces as units.
    pub fn scroll_visual(&mut self, delta: isize, visible: usize, width: usize) {
        self.last_width.set(width);
        let total = self.visual_line_count(width);
        let max_top = total.saturating_sub(visible.max(1));
        let current = if self.wrap {
            self.visual_position(width)
        } else {
            self.top
        };
        let next = (current as isize + delta).clamp(0, max_top as isize) as usize;
        self.set_visual_top(next, width);
        self.cursor = self.top;
    }

    /// Jump to the first/last visual page.
    pub fn goto_visual(&mut self, end: bool, visible: usize, width: usize) {
        self.last_width.set(width);
        let total = self.visual_line_count(width);
        let target = if end {
            total.saturating_sub(visible.max(1))
        } else {
            0
        };
        self.set_visual_top(target, width);
        self.cursor = self.top;
    }

    pub fn toggle_regex(&mut self) {
        self.search_regex = !self.search_regex;
    }

    pub fn toggle_case(&mut self) {
        self.case_sensitive = !self.case_sensitive;
    }

    /// Run a line search; returns the number of matches.
    pub fn search(&mut self, query: &str) -> usize {
        self.query = query.to_owned();
        if self.search_regex {
            match RegexBuilder::new(query)
                .case_insensitive(!self.case_sensitive)
                .build()
            {
                Ok(regex) => {
                    self.matches = self
                        .text
                        .lines()
                        .enumerate()
                        .filter(|(_, line)| regex.is_match(line))
                        .map(|(index, _)| index)
                        .collect();
                }
                Err(error) => {
                    self.matches.clear();
                    let message = error.to_string();
                    let reason = message
                        .lines()
                        .rev()
                        .find_map(|line| line.strip_prefix("error: "))
                        .unwrap_or("bad pattern");
                    self.status = format!("invalid regex: {reason}");
                    return 0;
                }
            }
        } else if self.case_sensitive {
            self.matches = self
                .text
                .lines()
                .enumerate()
                .filter(|(_, line)| line.contains(query))
                .map(|(index, _)| index)
                .collect();
        } else {
            let needle = query.to_lowercase();
            self.matches = self
                .text
                .lines()
                .enumerate()
                .filter(|(_, line)| line.to_lowercase().contains(&needle))
                .map(|(index, _)| index)
                .collect();
        }
        self.status = format!("{} matches", self.matches.len());
        if let Some(first) = self.matches.first() {
            self.cursor = *first;
            self.top = *first;
            self.visual_offset = 0;
        }
        self.matches.len()
    }

    fn visual_position(&self, width: usize) -> usize {
        let mut rows_before = 0;
        for (index, line) in self.text.lines().enumerate() {
            let rows = wrap_count(line, width);
            if index < self.top {
                rows_before += rows;
            } else if index == self.top {
                return rows_before + self.visual_offset.min(rows.saturating_sub(1));
            } else {
                break;
            }
        }
        rows_before
    }

    fn set_visual_top(&mut self, target: usize, width: usize) {
        self.visual_offset = 0;
        if !self.wrap {
            self.top = target.min(self.line_count());
            return;
        }
        let mut rows_before = 0;
        for (index, line) in self.text.lines().enumerate() {
            let rows = wrap_count(line, width);
            if target < rows_before + rows {
                self.top = index;
                self.visual_offset = target - rows_before;
                return;
            }
            rows_before += rows;
        }
        self.top = self.line_count().saturating_sub(1);
    }

    /// Jump to the next/previous match, wrapping at both ends.
    pub fn next_match(&mut self, forward: bool) {
        if self.matches.is_empty() {
            return;
        }
        self.cursor = if forward {
            let position = self.matches.partition_point(|&index| index <= self.cursor);
            self.matches
                .get(position)
                .copied()
                .unwrap_or(self.matches[0])
        } else {
            let position = self.matches.partition_point(|&index| index < self.cursor);
            position
                .checked_sub(1)
                .map(|index| self.matches[index])
                .unwrap_or_else(|| *self.matches.last().unwrap_or(&self.matches[0]))
        };
        self.top = self.cursor;
        self.visual_offset = 0;
    }
}

/// Render the pager into `area`.
pub fn render(frame: &mut Frame<'_>, area: Rect, state: &PagerState, theme: &Theme) {
    let visible = area.height.saturating_sub(2) as usize;
    let width = area.width.saturating_sub(2) as usize;
    if width > 0 {
        state.last_width.set(width);
    }
    let mut lines = Vec::new();
    if state.wrap {
        let mut first = true;
        'lines: for (index, text) in state.text.lines().enumerate().skip(state.top) {
            let matched = state.matches.binary_search(&index).is_ok();
            let style = line_style(text, matched, theme);
            let pieces = wrap_line(text, width);
            let skip = if first {
                first = false;
                state.visual_offset.min(pieces.len().saturating_sub(1))
            } else {
                0
            };
            for piece in pieces.into_iter().skip(skip) {
                if lines.len() >= visible {
                    break 'lines;
                }
                lines.push(Line::from(Span::styled(piece, style)));
            }
        }
    } else {
        for (index, text) in state.text.lines().skip(state.top).take(visible).enumerate() {
            let index = state.top + index;
            let matched = state.matches.binary_search(&index).is_ok();
            let style = line_style(text, matched, theme);
            lines.push(Line::from(Span::styled(truncate(text, width), style)));
        }
    }
    let title = format!(
        "pager {}:{}{} {}",
        state.top + 1,
        state.line_count(),
        if state.wrap { " wrap" } else { "" },
        state.status
    );
    frame.render_widget(Clear, area);
    let widget = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(theme.border_type())
            .title(title)
            .style(Style::new().fg(theme.foreground()).bg(theme.background()))
            .border_style(Style::new().fg(theme.accent())),
    );
    frame.render_widget(widget, area);
    let total = if state.wrap {
        state.visual_line_count(width)
    } else {
        state.line_count()
    };
    let offset = if state.wrap {
        state.visual_position(width)
    } else {
        state.top
    };
    crate::scroll::render_vertical(frame, area, offset, visible, total, theme);
}

/// Diff-aware line style: `+` added (green), `-` removed (red),
/// `~` changed (amber/accent), headings bold; search matches win.
fn line_style(text: &str, matched: bool, theme: &Theme) -> Style {
    if matched {
        return Style::new().bg(theme.accent()).fg(theme.on_accent());
    }
    let trimmed = text.trim_start();
    if trimmed.starts_with("+ ") || trimmed == "+" || trimmed.starts_with("+ ") {
        Style::new().fg(theme.success())
    } else if trimmed.starts_with("- ") || trimmed.starts_with("- ") {
        Style::new().fg(theme.error())
    } else if trimmed.starts_with("~ ") || trimmed.starts_with("~ ") {
        Style::new().fg(theme.accent_text())
    } else if trimmed.starts_with("schema diff")
        || trimmed.starts_with("compare ")
        || trimmed.starts_with("current:")
        || trimmed.starts_with("pinned:")
        || trimmed.starts_with("row ")
    {
        Style::new()
            .fg(theme.foreground())
            .add_modifier(ratatui::style::Modifier::BOLD)
    } else {
        Style::new().fg(theme.foreground())
    }
}

fn truncate(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if UnicodeWidthStr::width(text) <= width {
        return text.to_owned();
    }
    let budget = width.saturating_sub(1);
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let ch_width = ch.width().unwrap_or(0);
        if used + ch_width > budget {
            break;
        }
        out.push(ch);
        used += ch_width;
    }
    out.push('…');
    out
}

fn wrap_count(text: &str, width: usize) -> usize {
    if width == 0 {
        return 1;
    }
    let mut rows = 1;
    let mut used = 0;
    let mut current_nonempty = false;
    for ch in text.chars() {
        let ch_width = ch.width().unwrap_or(0);
        if used + ch_width > width && current_nonempty {
            rows += 1;
            used = 0;
        }
        current_nonempty = true;
        used += ch_width;
    }
    rows
}

fn wrap_line(text: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return vec![String::new()];
    }
    let mut out = Vec::new();
    let mut current = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let ch_width = ch.width().unwrap_or(0);
        if used + ch_width > width && !current.is_empty() {
            out.push(std::mem::take(&mut current));
            used = 0;
        }
        current.push(ch);
        used += ch_width;
    }
    if !current.is_empty() || out.is_empty() {
        out.push(current);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::PagerState;
    use unicode_width::UnicodeWidthStr;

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
    fn backward_from_first_match_wraps_to_last() {
        let mut state = pager("bbb\nxxx\nbbb\nxxx\nbbb");
        assert_eq!(state.search("bbb"), 3);
        assert_eq!(state.cursor, 0);
        state.next_match(false);
        assert_eq!(state.cursor, 4);
        state.next_match(false);
        assert_eq!(state.cursor, 2);
        state.next_match(true);
        assert_eq!(state.cursor, 4);
        state.next_match(true);
        assert_eq!(state.cursor, 0);
    }

    #[test]
    fn next_match_from_between_matches_picks_nearest_direction() {
        let mut state = pager("aaa\nbbb\nxxx\nbbb");
        state.search("bbb");
        state.cursor = 2;
        state.next_match(true);
        assert_eq!(state.cursor, 3);
        state.cursor = 2;
        state.next_match(false);
        assert_eq!(state.cursor, 1);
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

    #[test]
    fn truncate_and_wrap_use_display_width() {
        let cut = super::truncate("漢字かな", 4);
        assert_eq!(UnicodeWidthStr::width(cut.as_str()), 3);
        assert!(cut.ends_with('…'));
        let wrapped = super::wrap_line("中a中", 2);
        assert_eq!(wrapped, vec!["中", "a", "中"]);
        let combined = super::wrap_line("e\u{0301}x", 1);
        assert_eq!(combined, vec!["e\u{0301}", "x"]);
    }

    #[test]
    fn search_defaults_to_case_insensitive_literal() {
        let mut state = pager("Hello\nWORLD\nhello");
        assert!(!state.search_regex);
        assert!(!state.case_sensitive);
        assert_eq!(state.search("hello"), 2);
        state.toggle_case();
        assert!(state.case_sensitive);
        assert_eq!(state.search("hello"), 1);
        assert_eq!(state.matches, vec![2]);
        state.toggle_case();
        assert!(!state.case_sensitive);
        assert_eq!(state.search("HELLO"), 2);
    }

    #[test]
    fn regex_search_and_toggles() {
        let mut state = pager("Alpha 1\nbeta\nalpha 2");
        state.toggle_regex();
        assert!(state.search_regex);
        assert_eq!(state.search("^alpha \\d+$"), 2);
        state.toggle_case();
        assert!(state.case_sensitive);
        assert_eq!(state.search("^alpha \\d+$"), 1);
        assert_eq!(state.matches, vec![2]);
        state.toggle_regex();
        assert!(!state.search_regex);
        assert_eq!(state.search("alpha"), 1);
    }

    #[test]
    fn invalid_regex_clears_matches_and_sets_status() {
        let mut state = pager("abc\ndef");
        state.toggle_regex();
        assert_eq!(state.search("a("), 0);
        assert!(state.matches.is_empty());
        assert!(state.status.contains("invalid regex"));
        assert_eq!(state.search("^a"), 1);
        assert_eq!(state.status, "1 matches");
    }

    #[test]
    fn visual_line_count_and_scroll_track_wrapped_rows() {
        let mut state = pager("abcdef\nxy\nabcdefghij");
        state.wrap = true;
        assert_eq!(state.visual_line_count(3), 7);
        state.scroll_visual(1, 2, 3);
        assert_eq!((state.top, state.visual_offset), (0, 1));
        state.scroll_visual(1, 2, 3);
        assert_eq!((state.top, state.visual_offset), (1, 0));
        state.scroll_visual(100, 2, 3);
        assert_eq!((state.top, state.visual_offset), (2, 2));
        state.scroll_visual(-100, 2, 3);
        assert_eq!((state.top, state.visual_offset), (0, 0));
        state.goto_visual(true, 2, 3);
        assert_eq!((state.top, state.visual_offset), (2, 2));
        state.goto_visual(false, 2, 3);
        assert_eq!((state.top, state.visual_offset), (0, 0));
    }

    #[test]
    fn visual_line_count_matches_display_width_wrapping() {
        let mut state = pager("漢字かな\n中a中\ne\u{0301}x");
        state.wrap = true;
        assert_eq!(state.visual_line_count(4), 5);
        assert_eq!(state.visual_line_count(0), 3);
        for width in 1..=6 {
            for line in state.text.lines() {
                assert_eq!(
                    super::wrap_count(line, width),
                    super::wrap_line(line, width).len()
                );
            }
        }
    }

    #[test]
    fn render_shows_wrapped_rows_from_visual_offset() {
        use crate::testing::render_to_string;
        use crate::theme::Theme;

        let mut state = pager("abcdefghijkl\nshort\nnext");
        state.wrap = true;
        // Backend 6x5: inner width 4, inner height 3.
        state.scroll_visual(1, 3, 4);
        let screen = render_to_string(6, 5, |frame| {
            super::render(frame, frame.area(), &state, &Theme::default());
        });
        assert!(screen.contains("efgh"));
        assert!(screen.contains("ijkl"));
        assert!(screen.contains("shor"));
        assert!(!screen.contains("abcd"));

        state.scroll_visual(2, 3, 4);
        let screen = render_to_string(6, 5, |frame| {
            super::render(frame, frame.area(), &state, &Theme::default());
        });
        assert!(screen.contains("shor"));
        assert!(screen.contains("next"));
    }
}
