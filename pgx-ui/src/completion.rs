//! Completion popup: ranked candidate list with fuzzy matching.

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

/// A ranked completion candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub label: String,
    pub detail: String,
}

/// State of the completion popup.
#[derive(Debug, Clone, Default)]
pub struct CompletionState {
    /// True while the popup is visible.
    pub open: bool,
    /// Current candidates, already ranked.
    pub candidates: Vec<Candidate>,
    /// Selected index into `candidates`.
    pub selected: usize,
    /// The prefix being completed (for display and re-ranking).
    pub prefix: String,
    /// Full candidate pool for the current completion context.
    pool: Vec<Candidate>,
    /// Lowercased pool labels, prepared once per context.
    pool_lower: Vec<String>,
}

thread_local! {
    static MATCHER: std::cell::RefCell<Matcher> =
        std::cell::RefCell::new(Matcher::new(Config::DEFAULT));
}

impl CompletionState {
    /// Replace the candidate pool; callers reuse it while the context is stable.
    pub fn set_pool(&mut self, pool: Vec<Candidate>) {
        self.pool_lower = pool
            .iter()
            .map(|candidate| candidate.label.to_lowercase())
            .collect();
        self.candidates = pool.clone();
        self.pool = pool;
        self.selected = 0;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.candidates.clear();
        self.selected = 0;
        self.prefix.clear();
    }

    /// Re-rank the candidate pool for `prefix` with fuzzy matching, keeping
    /// order stable for equal scores. Empty prefix keeps catalog order.
    pub fn rank(&mut self, prefix: &str) {
        self.prefix = prefix.to_owned();
        if self.pool.is_empty() {
            self.rank_direct(prefix);
            return;
        }
        if prefix.is_empty() {
            self.candidates = self.pool.clone();
            self.selected = 0;
            return;
        }
        let mut needle_buf = Vec::new();
        // Nucleo 0.3.1 asserts on mixed-case needles in its ASCII matrix
        // path, so rank on lowercased text (fuzzy matching stays
        // case-insensitive, which is what the UI promises).
        let prefix_lower = prefix.to_lowercase();
        let needle = Utf32Str::new(&prefix_lower, &mut needle_buf);
        let mut scored: Vec<(u16, usize)> = Vec::new();
        let mut buf = Vec::new();
        MATCHER.with(|matcher| {
            let mut matcher = matcher.borrow_mut();
            for (index, label) in self.pool_lower.iter().enumerate() {
                buf.clear();
                let haystack = Utf32Str::new(label, &mut buf);
                if let Some(score) = matcher.fuzzy_match(haystack, needle) {
                    scored.push((score, index));
                }
            }
        });
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        self.candidates = scored
            .into_iter()
            .map(|(_, index)| self.pool[index].clone())
            .collect();
        self.selected = 0;
    }

    /// Fallback for callers that populate `candidates` directly.
    fn rank_direct(&mut self, prefix: &str) {
        if prefix.is_empty() {
            self.selected = 0;
            return;
        }
        let mut needle_buf = Vec::new();
        let prefix_lower = prefix.to_lowercase();
        let needle = Utf32Str::new(&prefix_lower, &mut needle_buf);
        let mut buf = Vec::new();
        let mut scored: Vec<(u16, usize)> = Vec::new();
        MATCHER.with(|matcher| {
            let mut matcher = matcher.borrow_mut();
            for (index, candidate) in self.candidates.iter().enumerate() {
                let label_lower = candidate.label.to_lowercase();
                buf.clear();
                let haystack = Utf32Str::new(&label_lower, &mut buf);
                if let Some(score) = matcher.fuzzy_match(haystack, needle) {
                    scored.push((score, index));
                }
            }
        });
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let ranked: Vec<Candidate> = scored
            .iter()
            .filter_map(|&(_, index)| self.candidates.get(index).cloned())
            .collect();
        self.candidates = ranked;
        self.selected = 0;
    }

    pub fn move_selection(&mut self, down: bool) {
        if self.candidates.is_empty() {
            return;
        }
        if down {
            self.selected = (self.selected + 1).min(self.candidates.len() - 1);
        } else {
            self.selected = self.selected.saturating_sub(1);
        }
    }

    pub fn selected_label(&self) -> Option<&str> {
        self.candidates.get(self.selected).map(|c| c.label.as_str())
    }
}

/// Render the popup into `area`. Returns nothing; caller positions it.
pub fn render(frame: &mut Frame<'_>, area: Rect, state: &CompletionState, theme: &Theme) {
    let visible = area.height.saturating_sub(2) as usize;
    let mut lines = Vec::new();
    let start = state.selected.saturating_sub(visible.saturating_sub(1));
    for (index, candidate) in state
        .candidates
        .iter()
        .enumerate()
        .skip(start)
        .take(visible)
    {
        let selected = index == state.selected;
        let style = if selected {
            Style::new().bg(theme.accent()).fg(theme.on_accent())
        } else {
            Style::new().fg(theme.foreground())
        };
        let label = truncate(&candidate.label, 24);
        let label_cell = format!(" {} ", pad_right(&label, 24));
        let inner_width = usize::from(area.width.saturating_sub(2));
        let remaining = inner_width.saturating_sub(UnicodeWidthStr::width(label_cell.as_str()));
        let detail = if candidate.detail.is_empty() || remaining < 3 {
            String::new()
        } else {
            let cols = remaining.saturating_sub(2);
            let text = truncate(&candidate.detail, cols);
            format!(" {} ", pad_right(&text, cols))
        };
        let detail_style = if selected {
            style
        } else {
            Style::new().fg(theme.muted())
        };
        lines.push(Line::from(vec![
            Span::styled(label_cell, style),
            Span::styled(detail, detail_style),
        ]));
    }

    frame.render_widget(Clear, area);
    let title = format!("complete {} ({})", state.prefix, state.candidates.len());
    let widget = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(theme.border_type())
            .title(title)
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
    use super::{Candidate, CompletionState};
    use crate::{testing::render_to_string, theme::Theme};

    fn state(labels: &[&str]) -> CompletionState {
        CompletionState {
            open: true,
            candidates: labels
                .iter()
                .map(|label| Candidate {
                    label: (*label).to_owned(),
                    detail: String::new(),
                })
                .collect(),
            ..CompletionState::default()
        }
    }

    #[test]
    fn empty_prefix_keeps_order() {
        let mut state = state(&["users", "orders", "users_backup"]);
        state.rank("");
        assert_eq!(state.candidates.len(), 3);
        assert_eq!(state.candidates[0].label, "users");
    }

    #[test]
    fn fuzzy_ranks_prefix_first() {
        let mut state = state(&["user_id", "username", "userversion", "orders"]);
        state.rank("user");
        let labels: Vec<&str> = state.candidates.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, vec!["user_id", "username", "userversion"]);
    }

    #[test]
    fn uppercase_prefix_does_not_panic() {
        let mut state = state(&["SELECT", "select", "set", "show"]);
        state.rank("SEL");
        assert!(state.candidates.iter().any(|c| c.label == "SELECT"));
    }

    #[test]
    fn no_matches_empties_list() {
        let mut state = state(&["users", "orders"]);
        state.rank("zzzzz");
        assert!(state.candidates.is_empty());
    }

    #[test]
    fn selection_moves_and_clamps() {
        let mut state = state(&["a", "b", "c"]);
        state.move_selection(true);
        assert_eq!(state.selected, 1);
        state.move_selection(true);
        state.move_selection(true);
        assert_eq!(state.selected, 2);
        state.move_selection(false);
        assert_eq!(state.selected, 1);
        state.move_selection(false);
        state.move_selection(false);
        assert_eq!(state.selected, 0);
    }

    #[test]
    fn render_shows_candidates_and_title() {
        let mut state = CompletionState {
            open: true,
            candidates: vec![
                Candidate {
                    label: "SELECT".into(),
                    detail: "keyword".into(),
                },
                Candidate {
                    label: "users".into(),
                    detail: "table".into(),
                },
            ],
            ..CompletionState::default()
        };
        state.prefix = "u".into();
        let rendered = render_to_string(40, 5, |frame| {
            super::render(frame, frame.area(), &state, &Theme::default());
        });
        assert!(rendered.contains("complete u (2)"), "rendered:\n{rendered}");
        assert!(rendered.contains("SELECT"), "rendered:\n{rendered}");
        assert!(rendered.contains("table"), "rendered:\n{rendered}");
    }

    #[test]
    fn close_resets() {
        let mut state = state(&["a"]);
        state.rank("a");
        state.close();
        assert!(!state.open);
        assert!(state.candidates.is_empty());
        assert_eq!(state.selected_label(), None);
    }

    #[test]
    fn ranks_five_thousand_candidates_within_one_frame() {
        let mut state = CompletionState {
            candidates: (0..5_000)
                .map(|i| Candidate {
                    label: format!("table_{i}"),
                    detail: "table".into(),
                })
                .collect(),
            ..CompletionState::default()
        };
        let started = std::time::Instant::now();
        state.rank("table_4");
        let elapsed = started.elapsed();
        assert!(!state.candidates.is_empty());
        let budget = if cfg!(debug_assertions) { 200 } else { 16 };
        assert!(
            elapsed < std::time::Duration::from_millis(budget),
            "rank took {elapsed:?}, over budget {budget}ms"
        );
    }
}
