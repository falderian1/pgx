//! Editor buffer tabs: create, switch, close, without losing buffers.

use crate::theme::Theme;
use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};

/// One editor buffer behind a tab.
#[derive(Debug, Clone, Default)]
pub struct BufferTab {
    pub name: String,
    pub text: String,
    /// Cursor character index, saved per buffer.
    pub cursor: usize,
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

    pub fn active_text(&self) -> Option<&str> {
        self.active_tab().map(|tab| tab.text.as_str())
    }

    /// Create a new unnamed tab and switch to it.
    pub fn create(&mut self) -> usize {
        let index = self.tabs.len();
        self.tabs.push(BufferTab {
            name: format!("buffer {}", index + 1),
            text: String::new(),
            cursor: 0,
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
                tab.text.clear();
                tab.cursor = 0;
                tab.name = "buffer 1".into();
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

/// Render the tab bar as a single line of `name` spans; the active tab is
/// highlighted. Returns the rendered line content for tests.
pub fn bar_labels(state: &TabsState) -> Vec<String> {
    state.tabs.iter().map(|tab| tab.name.clone()).collect()
}

/// Render the editor tab bar: one cell per buffer, active highlighted,
/// unsaved buffers (non-empty text) dotted; `hint` right-aligned.
pub fn render_bar(frame: &mut Frame<'_>, area: Rect, state: &TabsState, hint: &str, theme: &Theme) {
    let mut spans = Vec::new();
    let mut left = 0u16;
    for (index, tab) in state.tabs.iter().enumerate() {
        let dot = if tab.text.is_empty() { "" } else { " ●" };
        let bracket = if index == state.active { "▌" } else { " " };
        let text = format!(" {bracket} {}{dot} ", tab.name);
        left += text.chars().count() as u16;
        let style = if index == state.active {
            Style::new()
                .fg(theme.foreground())
                .bg(theme.background())
                .add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(theme.muted()).bg(theme.sidebar())
        };
        spans.push(Span::styled(text, style));
    }
    spans.push(Span::styled(
        " + ",
        Style::new().fg(theme.muted()).bg(theme.sidebar()),
    ));
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::new().bg(theme.sidebar())),
        area,
    );
    let width = hint.chars().count() as u16 + 2;
    if area.width > left + width + 4 {
        let rect = Rect {
            x: area.x + area.width - width,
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
    if y != area.y || x < area.x || state.tabs.is_empty() {
        return None;
    }
    let mut start = area.x;
    for (index, tab) in state.tabs.iter().enumerate() {
        let dot = if tab.text.is_empty() { 0 } else { 2 };
        let width = 4 + tab.name.chars().count() as u16 + dot;
        if x >= start && x < start + width {
            return Some(index);
        }
        start += width;
    }
    if x >= start && x < start + 3 {
        return Some(state.tabs.len());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{TabsState, bar_labels};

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
        assert_eq!(tabs.active_text(), Some(""));
    }

    #[test]
    fn sync_preserves_text_and_cursor() {
        let mut tabs = TabsState::default();
        tabs.create();
        tabs.sync_active("select 1", 5);
        tabs.create();
        tabs.sync_active("select 2", 2);
        tabs.switch(0);
        assert_eq!(tabs.active_text(), Some("select 1"));
        assert_eq!(tabs.active_tab().map(|t| t.cursor), Some(5));
    }

    #[test]
    fn buffer_labels() {
        let mut tabs = TabsState::default();
        tabs.create();
        tabs.create();
        assert_eq!(bar_labels(&tabs), vec!["buffer 1", "buffer 2"]);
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
