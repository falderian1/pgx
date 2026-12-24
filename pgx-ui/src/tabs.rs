//! Editor buffer tabs: create, switch, close, without losing buffers.

use crate::theme::Theme;
use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};
use unicode_width::UnicodeWidthStr;

/// One editor buffer behind a tab.
#[derive(Debug, Clone, Default)]
pub struct BufferTab {
    pub name: String,
    pub text: String,
    /// Cursor character index, saved per buffer.
    pub cursor: usize,
    /// File-backed buffer path, when opened/saved from disk.
    pub path: Option<String>,
}

/// Tab bar state: ordered buffers plus the active index.
#[derive(Debug, Clone, Default)]
pub struct TabsState {
    pub tabs: Vec<BufferTab>,
    pub active: usize,
}

impl TabsState {
    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    pub fn active_tab(&self) -> Option<&BufferTab> {
        self.tabs.get(self.active)
    }

    /// Create a new unnamed tab and switch to it.
    pub fn create(&mut self) -> usize {
        let index = self.tabs.len();
        self.tabs.push(BufferTab {
            name: format!("buffer {}", index + 1),
            text: String::new(),
            cursor: 0,
            path: None,
        });
        self.active = index;
        index
    }

    /// Switch to tab `index`; clamped into range.
    pub fn switch(&mut self, index: usize) {
        if !self.tabs.is_empty() {
            self.active = index.min(self.tabs.len() - 1);
        }
    }

    /// Close the active tab; returns the new active index. Refuses to close
    /// the last tab (renames it instead) so there is always an editor.
    pub fn close_active(&mut self) -> usize {
        if self.tabs.len() <= 1 {
            if let Some(tab) = self.tabs.first_mut() {
                tab.name = "buffer 1".into();
                tab.path = None;
            }
            return 0;
        }
        self.tabs.remove(self.active);
        self.active = self.active.min(self.tabs.len() - 1);
        self.active
    }

    /// Save the current editor text and cursor into the active tab.
    pub fn sync_active(&mut self, text: &str, cursor: usize) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.text = text.to_owned();
            tab.cursor = cursor;
        }
    }
}

fn tab_width(tab: &BufferTab) -> u16 {
    let dot = if tab.text.is_empty() { 0 } else { 2 };
    4 + UnicodeWidthStr::width(tab.name.as_str()) as u16 + dot
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TabWindow {
    start: usize,
    end: usize,
    overflow: bool,
}

fn tab_window(state: &TabsState, width: u16) -> TabWindow {
    let len = state.tabs.len();
    if len == 0 {
        return TabWindow {
            start: 0,
            end: 0,
            overflow: false,
        };
    }
    let total: u16 = state.tabs.iter().map(tab_width).sum();
    if total <= width.saturating_sub(3) {
        return TabWindow {
            start: 0,
            end: len,
            overflow: false,
        };
    }
    let available = width.saturating_sub(5);
    let active = state.active.min(len - 1);
    let mut start = active;
    let mut end = active + 1;
    let mut used = tab_width(&state.tabs[active]);
    loop {
        let mut expanded = false;
        if start > 0 {
            let candidate = tab_width(&state.tabs[start - 1]);
            if used + candidate <= available {
                start -= 1;
                used += candidate;
                expanded = true;
            }
        }
        if end < len {
            let candidate = tab_width(&state.tabs[end]);
            if used + candidate <= available {
                end += 1;
                used += candidate;
                expanded = true;
            }
        }
        if !expanded {
            break;
        }
    }
    TabWindow {
        start,
        end,
        overflow: true,
    }
}

fn tab_spans(
    tab: &BufferTab,
    index: usize,
    state: &TabsState,
    theme: &Theme,
) -> Vec<Span<'static>> {
    let bracket = if index == state.active { "▌" } else { " " };
    let active = index == state.active;
    let style = if active {
        Style::new()
            .fg(theme.foreground())
            .bg(theme.background())
            .add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(theme.muted()).bg(theme.sidebar())
    };
    let mut spans = vec![Span::styled(format!(" {bracket} {}", tab.name), style)];
    if !tab.text.is_empty() {
        spans.push(Span::styled(
            " ●",
            if active {
                Style::new()
                    .fg(theme.accent_text())
                    .bg(theme.background())
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::new().fg(theme.accent_text()).bg(theme.sidebar())
            },
        ));
    }
    spans.push(Span::styled(" ", style));
    spans
}

/// Render the editor tab bar: one cell per buffer, active highlighted,
/// non-empty buffers dotted; long tab lists scroll around the active tab;
/// `hint` is right-aligned when there is room.
pub fn render_bar(frame: &mut Frame<'_>, area: Rect, state: &TabsState, hint: &str, theme: &Theme) {
    let window = tab_window(state, area.width);
    let mut spans = Vec::new();
    let mut left = 0u16;
    if window.overflow {
        let indicator_style = Style::new().fg(theme.muted()).bg(theme.sidebar());
        if window.start > 0 {
            spans.push(Span::styled("‹", indicator_style));
        } else {
            spans.push(Span::styled(" ", indicator_style));
        }
        left += 1;
    }
    for (index, tab) in state
        .tabs
        .iter()
        .enumerate()
        .skip(window.start)
        .take(window.end.saturating_sub(window.start))
    {
        left += tab_width(tab);
        spans.extend(tab_spans(tab, index, state, theme));
    }
    if window.overflow {
        let indicator_style = Style::new().fg(theme.muted()).bg(theme.sidebar());
        if window.end < state.tabs.len() {
            spans.push(Span::styled("›", indicator_style));
        } else {
            spans.push(Span::styled(" ", indicator_style));
        }
        left += 1;
    }
    spans.push(Span::styled(
        " + ",
        Style::new().fg(theme.muted()).bg(theme.sidebar()),
    ));
    left = left.saturating_add(3);
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::new().bg(theme.sidebar())),
        area,
    );
    let width = UnicodeWidthStr::width(hint) as u16 + 2;
    if !window.overflow && area.width > left + width + 4 {
        let rect = Rect {
            x: area.x + area.width.saturating_sub(width.saturating_add(1)),
            y: area.y,
            width,
            height: 1,
        };
        frame.render_widget(
            Paragraph::new(hint.to_owned())
                .style(Style::new().fg(theme.muted()).bg(theme.sidebar()))
                .alignment(Alignment::Right),
            rect,
        );
    }
}

/// Which buffer tab contains `x` on the tab-bar row, if any. The trailing
/// `+` cell yields `tabs.len()` (create).
pub fn tab_at(state: &TabsState, area: Rect, x: u16, y: u16) -> Option<usize> {
    if y != area.y || x < area.x || x >= area.x + area.width || state.tabs.is_empty() {
        return None;
    }
    let window = tab_window(state, area.width);
    let mut start = area.x;
    if window.overflow {
        if x == start {
            return None;
        }
        start += 1;
    }
    for (index, tab) in state
        .tabs
        .iter()
        .enumerate()
        .take(window.end)
        .skip(window.start)
    {
        let width = tab_width(tab);
        if x >= start && x < start + width {
            return Some(index);
        }
        start += width;
    }
    if window.overflow {
        if x == start {
            return None;
        }
        start += 1;
    }
    if x >= start && x < start + 3 {
        return Some(state.tabs.len());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::TabsState;

    #[test]
    fn create_switches_to_new_tab() {
        let mut tabs = TabsState::default();
        tabs.create();
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs.active, 0);
        tabs.create();
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs.active, 1);
    }

    #[test]
    fn switch_clamps() {
        let mut tabs = TabsState::default();
        tabs.create();
        tabs.create();
        tabs.switch(99);
        assert_eq!(tabs.active, 1);
        tabs.switch(0);
        assert_eq!(tabs.active, 0);
    }

    #[test]
    fn close_removes_and_moves_active() {
        let mut tabs = TabsState::default();
        tabs.create();
        tabs.create();
        tabs.create();
        tabs.switch(1);
        tabs.close_active();
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs.active, 1);
    }

    #[test]
    fn close_last_tab_renames_instead() {
        let mut tabs = TabsState::default();
        tabs.create();
        tabs.sync_active("select 1", 3);
        tabs.close_active();
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs.active_tab().map(|t| t.name.as_str()), Some("buffer 1"));
        assert_eq!(tabs.active_tab().map(|t| t.text.as_str()), Some("select 1"));
        assert_eq!(tabs.active_tab().map(|t| t.cursor), Some(3));
    }

    #[test]
    fn sync_preserves_text_and_cursor() {
        let mut tabs = TabsState::default();
        tabs.create();
        tabs.sync_active("select 1", 5);
        tabs.create();
        tabs.sync_active("select 2", 2);
        tabs.switch(0);
        assert_eq!(tabs.active_tab().map(|t| t.text.as_str()), Some("select 1"));
        assert_eq!(tabs.active_tab().map(|t| t.cursor), Some(5));
    }

    #[test]
    fn buffer_labels() {
        let mut tabs = TabsState::default();
        tabs.create();
        tabs.create();
        let names: Vec<&str> = tabs.tabs.iter().map(|tab| tab.name.as_str()).collect();
        assert_eq!(names, vec!["buffer 1", "buffer 2"]);
    }

    #[test]
    fn overflow_windows_around_active_tab() {
        use super::render_bar;
        use crate::testing::render_to_string;
        use crate::theme::Theme;
        use ratatui::layout::Rect;
        let mut tabs = TabsState::default();
        for _ in 0..10 {
            tabs.create();
        }
        tabs.switch(8);
        let area = Rect::new(0, 0, 24, 1);
        let rendered = render_to_string(24, 1, |frame| {
            render_bar(frame, frame.area(), &tabs, "", &Theme::default());
        });
        assert!(rendered.contains("buffer 9"), "{rendered}");
        assert!(rendered.contains('‹'), "{rendered}");
        assert!(rendered.contains('›'), "{rendered}");
        assert!(!rendered.contains("buffer 1 "), "{rendered}");
        assert_eq!(super::tab_at(&tabs, area, 0, 0), None);
        assert!(
            (1..24).any(|x| super::tab_at(&tabs, area, x, 0) == Some(8)),
            "active tab must stay clickable: {rendered}"
        );
    }

    #[test]
    fn tab_at_maps_spans_and_plus() {
        use super::tab_at;
        use ratatui::layout::Rect;
        let mut tabs = TabsState::default();
        tabs.create();
        tabs.create();
        tabs.sync_active("select 1", 0);
        let area = Rect::new(0, 0, 80, 1);
        assert_eq!(tab_at(&tabs, area, 2, 0), Some(0));
        assert_eq!(tab_at(&tabs, area, 14, 0), Some(1));
        // Second tab is empty: width 4 + 8 = 12; '+' starts at 14+12=26.
        assert_eq!(tab_at(&tabs, area, 27, 0), Some(2));
        assert_eq!(tab_at(&tabs, area, 40, 0), None);
        assert_eq!(tab_at(&tabs, area, 2, 1), None);
    }
}
