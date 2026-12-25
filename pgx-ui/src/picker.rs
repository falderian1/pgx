//! Fuzzy picker: a list of entries filtered by a query with nucleo,
//! rendered as a small popup with the selected entry previewed.

use crate::theme::Theme;
use nucleo_matcher::{Config, Matcher, Utf32Str};
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// One picker row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerItem {
    /// Display label (left column).
    pub label: String,
    /// Full text inserted on accept (never truncated for display).
    pub value: String,
    /// Preview/detail shown under the list (right column or second line).
    pub preview: String,
    /// Optional key hint shown on the right of the row.
    pub hint: String,
}

/// Picker state: query, ranked items, selection.
#[derive(Debug, Clone, Default)]
pub struct PickerState {
    pub open: bool,
    pub query: String,
    /// All items in source order.
    pub items: Vec<PickerItem>,
    /// Lowercased labels, rebuilt with the item list.
    lower_labels: Vec<String>,
    /// Filtered, ranked items.
    pub matches: Vec<usize>,
    pub selected: usize,
    pub title: String,
}

impl PickerState {
    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.matches.clear();
        self.selected = 0;
    }

    /// Set the item list and re-filter with the current query.
    pub fn set_items(&mut self, items: Vec<PickerItem>, title: &str) {
        self.lower_labels = items.iter().map(|item| item.label.to_lowercase()).collect();
        self.items = items;
        self.title = title.to_owned();
        self.filter();
    }

    /// Append a character to the query and re-filter.
    pub fn push(&mut self, ch: char) {
        self.query.push(ch);
        self.filter();
    }

    pub fn pop(&mut self) {
        self.query.pop();
        self.filter();
    }

    /// Re-rank `items` against `query`; empty query keeps source order.
    pub fn filter(&mut self) {
        if self.query.is_empty() {
            self.matches = (0..self.items.len()).collect();
            self.selected = 0;
            return;
        }
        // Cheap substring scan first, then subsequence fallback over the full
        // set (precomputed lowercase labels). Nucleo scoring is reserved for
        // the top candidates to keep 100k-entry filtering within one frame.
        let lower_query = self.query.to_lowercase();
        let mut scored: Vec<(u8, u32, usize)> = self
            .lower_labels
            .iter()
            .enumerate()
            .filter_map(|(index, label_lower)| {
                if let Some(position) = label_lower.find(&lower_query) {
                    Some((0, position as u32, index))
                } else if is_subsequence(label_lower, &lower_query) {
                    Some((1, 0, index))
                } else {
                    None
                }
            })
            .collect();
        // Substring matches first by position, then fuzzy-only matches.
        scored.sort_by_key(|(group, position, index)| (*group, *position, *index));
        self.matches = scored.into_iter().map(|(_, _, index)| index).collect();
        // Fuzzy refinement over the top candidates only.
        const REFINE_CAP: usize = 512;
        if self.matches.len() > 1 {
            let candidates: Vec<usize> = self.matches.iter().copied().take(REFINE_CAP).collect();
            let mut matcher = Matcher::new(Config::DEFAULT);
            let mut needle_buf = Vec::new();
            // Lowercase the needle: nucleo 0.3.1 asserts on mixed-case
            // ASCII needles, and matching is meant to be case-insensitive.
            let needle = Utf32Str::new(&lower_query, &mut needle_buf);
            let mut refined: Vec<(u16, usize)> = candidates
                .iter()
                .copied()
                .map(|index| {
                    let mut buf = Vec::new();
                    let label_lower = &self.lower_labels[index];
                    let haystack = Utf32Str::new(label_lower, &mut buf);
                    let score = matcher.fuzzy_match(haystack, needle).unwrap_or(0);
                    (score, index)
                })
                .collect();
            refined.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            let mut refined_matches: Vec<usize> =
                refined.into_iter().map(|(_, index)| index).collect();
            // Keep the unrefined tail so no candidate disappears.
            refined_matches.extend(self.matches.iter().copied().skip(REFINE_CAP));
            self.matches = refined_matches;
        }
        self.selected = 0;
    }

    pub fn move_selection(&mut self, down: bool) {
        if self.matches.is_empty() {
            return;
        }
        if down {
            self.selected = (self.selected + 1).min(self.matches.len() - 1);
        } else {
            self.selected = self.selected.saturating_sub(1);
        }
    }

    /// The selected item, if any.
    pub fn selected_item(&self) -> Option<&PickerItem> {
        self.matches
            .get(self.selected)
            .map(|index| &self.items[*index])
    }
}

/// Render the picker popup.
pub fn render(frame: &mut Frame<'_>, area: Rect, state: &PickerState, theme: &Theme) {
    let visible = area.height.saturating_sub(4) as usize;
    let mut lines = Vec::new();
    let start = state.selected.saturating_sub(visible.saturating_sub(1));
    for (position, index) in state.matches.iter().enumerate().skip(start).take(visible) {
        let item = &state.items[*index];
        let selected = position == state.selected;
        let style = if selected {
            Style::new().bg(theme.accent()).fg(theme.on_accent())
        } else {
            Style::new().fg(theme.foreground())
        };
        let label = format!(" {}", pad_right(&truncate(&item.label, 30), 30));
        let available = usize::from(area.width.saturating_sub(2));
        let line = if item.hint.is_empty() || available < 36 {
            format!("{label} ")
        } else {
            let hint_w = UnicodeWidthStr::width(item.hint.as_str()).min(available);
            let left_w = available.saturating_sub(hint_w + 2).min(label.len());
            format!(
                "{} {} ",
                truncate(&label, left_w),
                truncate(&item.hint, hint_w)
            )
        };
        lines.push(Line::from(Span::styled(line, style)));
    }
    if let Some(item) = state.selected_item() {
        lines.push(Line::from(Span::styled(
            format!(
                " {}",
                truncate(&item.preview, area.width.saturating_sub(2) as usize)
            ),
            Style::new().fg(theme.muted()),
        )));
    }
    lines.push(Line::from(Span::styled(
        " ↑/↓ move · Enter accept · Esc cancel",
        Style::new().fg(theme.muted()),
    )));

    frame.render_widget(Clear, area);
    let widget = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(theme.border_type())
            .title(format!("{}: {}", state.title, state.query))
            .style(Style::new().fg(theme.foreground()).bg(theme.background()))
            .border_style(Style::new().fg(theme.accent())),
    );
    frame.render_widget(widget, area);
}

fn truncate(text: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    if UnicodeWidthStr::width(text) <= max {
        return text.to_owned();
    }
    let budget = max.saturating_sub(1);
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let width = ch.width().unwrap_or(0);
        if used + width > budget {
            break;
        }
        out.push(ch);
        used += width;
    }
    out.push('…');
    out
}

fn is_subsequence(haystack: &str, needle: &str) -> bool {
    let mut chars = haystack.chars();
    needle.chars().all(|wanted| chars.any(|ch| ch == wanted))
}

fn pad_right(text: &str, width: usize) -> String {
    let mut out = text.to_owned();
    let used = UnicodeWidthStr::width(text);
    if used < width {
        out.push_str(&" ".repeat(width - used));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{PickerItem, PickerState};
    use crate::{testing::render_to_string, theme::Theme};
    use unicode_width::UnicodeWidthStr;

    fn state(labels: &[&str]) -> PickerState {
        let mut state = PickerState::default();
        state.set_items(
            labels
                .iter()
                .map(|label| PickerItem {
                    label: (*label).to_owned(),
                    value: (*label).to_owned(),
                    preview: format!("preview of {label}"),
                    hint: String::new(),
                })
                .collect(),
            "history",
        );
        state
    }

    #[test]
    fn hint_renders_on_the_right_of_a_row() {
        let mut state = super::PickerState::default();
        state.set_items(
            vec![super::PickerItem {
                label: "run buffer".into(),
                value: "run_buffer".into(),
                preview: "Space R · run whole buffer".into(),
                hint: "Space R".into(),
            }],
            "commands",
        );
        let rendered = crate::testing::render_to_string(40, 8, |frame| {
            super::render(frame, frame.area(), &state, &crate::theme::Theme::default());
        });
        let row = rendered
            .lines()
            .find(|line| line.contains("run buffer"))
            .unwrap_or("");
        assert!(row.contains("run buffer"), "{rendered}");
        assert!(row.contains("Space R"), "{rendered}");
    }

    #[test]
    fn empty_query_keeps_source_order() {
        let state = state(&["b", "a", "c"]);
        assert_eq!(state.matches, vec![0, 1, 2]);
    }

    #[test]
    fn query_filters_and_ranks() {
        let mut state = state(&["select 1", "insert into t", "select 2"]);
        state.push('s');
        let labels: Vec<&str> = state
            .matches
            .iter()
            .map(|index| state.items[*index].label.as_str())
            .collect();
        assert_eq!(labels, vec!["select 1", "select 2", "insert into t"]);
        for ch in "elect".chars() {
            state.push(ch);
        }
        let labels: Vec<&str> = state
            .matches
            .iter()
            .map(|index| state.items[*index].label.as_str())
            .collect();
        assert_eq!(labels, vec!["select 1", "select 2"]);
    }

    #[test]
    fn fuzzy_matches_non_contiguous_subsequence_queries() {
        let mut state = state(&["select * from users", "insert into users"]);
        for ch in "slct".chars() {
            state.push(ch);
        }
        assert_eq!(state.matches, vec![0]);
    }

    #[test]
    fn substring_matches_rank_ahead_of_subsequence_only_matches() {
        let mut state = state(&["sxelect", "select"]);
        for ch in "select".chars() {
            state.push(ch);
        }
        assert_eq!(state.matches, vec![1, 0]);
    }

    #[test]
    fn no_match_empties() {
        let mut state = state(&["abc"]);
        state.push('z');
        state.push('z');
        state.push('z');
        assert!(state.matches.is_empty());
        assert!(state.selected_item().is_none());
    }

    #[test]
    fn selection_moves_within_bounds() {
        let mut state = state(&["a", "b", "c"]);
        state.move_selection(true);
        assert_eq!(state.selected, 1);
        for _ in 0..10 {
            state.move_selection(true);
        }
        assert_eq!(state.selected, 2);
        state.move_selection(false);
        assert_eq!(state.selected, 1);
    }

    #[test]
    fn uppercase_query_is_case_insensitive() {
        let mut state = state(&["select one", "update two"]);
        for ch in "SEL".chars() {
            state.push(ch);
        }
        assert_eq!(state.matches.len(), 1);
    }

    #[test]
    fn preview_follows_selection() {
        let mut state = state(&["x", "y"]);
        assert!(state.selected_item().unwrap().preview.contains('x'));
        state.move_selection(true);
        assert!(state.selected_item().unwrap().preview.contains('y'));
    }

    #[test]
    fn truncate_adds_ellipsis() {
        assert_eq!(super::truncate("hello", 10), "hello");
        assert_eq!(super::truncate("hello world", 6), "hello…");
        let cjk = super::truncate("漢字かな", 5);
        assert_eq!(UnicodeWidthStr::width(cjk.as_str()), 5);
        let combining = super::truncate("e\u{0301}xyz", 2);
        assert_eq!(combining, "e\u{0301}…");
        assert_eq!(super::pad_right("漢字", 6), "漢字  ");
    }

    #[test]
    fn render_shows_title_rows_and_selected_preview() {
        let mut state = state(&["select 1", "select 2"]);
        state.open = true;
        state.push('2');
        let rendered = render_to_string(40, 6, |frame| {
            super::render(frame, frame.area(), &state, &Theme::default());
        });
        assert!(rendered.contains("history: 2"), "rendered:\n{rendered}");
        assert!(rendered.contains("select 2"), "rendered:\n{rendered}");
        assert!(
            rendered.contains("preview of select 2"),
            "rendered:\n{rendered}"
        );
    }

    #[test]
    fn hundred_thousand_filter_is_fast() {
        let items: Vec<PickerItem> = (0..100_000)
            .map(|i| PickerItem {
                label: format!("select * from table_{i} where id = {i}"),
                value: format!("select * from table_{i} where id = {i}"),
                preview: format!("entry {i}"),
                hint: String::new(),
            })
            .collect();
        let mut state = PickerState::default();
        let started = std::time::Instant::now();
        state.set_items(items, "history");
        let load = started.elapsed();
        let started = std::time::Instant::now();
        state.push('t');
        state.push('a');
        state.push('b');
        state.push('l');
        state.push('e');
        state.push('_');
        state.push('9');
        let filter = started.elapsed();
        assert!(!state.matches.is_empty());
        // Acceptance: 100k entries load and filter interactively. Each
        // keystroke re-filters the full set; a few hundred microseconds per
        // keystroke in release, a few ms in debug, is interactive.
        assert!(
            load < std::time::Duration::from_millis(500),
            "load {load:?}"
        );
        assert!(
            filter < std::time::Duration::from_millis(500),
            "filter {filter:?}"
        );
    }
}
