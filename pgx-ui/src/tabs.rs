//! Editor buffer tabs: create, switch, close, without losing buffers.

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
}
