use ratatui::layout::{Constraint, Direction, Layout, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Tree,
    Editor,
    Results,
}

impl Pane {
    pub fn label(self) -> &'static str {
        match self {
            Pane::Tree => "sidebar",
            Pane::Editor => "editor",
            Pane::Results => "results",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LayoutState {
    pub tree_width: f32,
    /// Editor share of the width to the right of the sidebar; the rest is results.
    pub editor_width: f32,
}

impl Default for LayoutState {
    fn default() -> Self {
        Self {
            tree_width: 0.20,
            editor_width: 0.50,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LayoutRects {
    /// Top page-tab bar (Query / History / Connections / Settings).
    pub tabs: Rect,
    pub tree: Rect,
    /// Editor buffer tab bar (first row above the editor body).
    pub editor_tabs: Rect,
    pub editor: Rect,
    /// Results panel tab bar (first row above the results body).
    pub panel_tabs: Rect,
    pub results: Rect,
    /// Editor + results columns; used whole by the non-SQL pages.
    pub main: Rect,
    /// Contextual hotkey hint bar above the status line.
    pub hint: Rect,
    pub status: Rect,
    pub command: Rect,
}

/// Split the terminal VS Code-style: page tabs on top, three columns
/// (sidebar | editor | results), then hint, status bar and command line.
pub fn compute(area: Rect, state: &LayoutState) -> LayoutRects {
    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(3),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(area);

    let tree_pct = (state.tree_width.clamp(0.12, 0.45) * 100.0) as u16;
    let columns = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(tree_pct), Constraint::Min(1)])
        .split(outer[1]);

    let editor_pct = (state.editor_width.clamp(0.25, 0.75) * 100.0) as u16;
    let work = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(editor_pct), Constraint::Min(1)])
        .split(columns[1]);

    let editor_split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(work[0]);
    let results_split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(work[1]);

    let main = Rect {
        x: work[0].x,
        y: work[0].y,
        width: work[0].width + work[1].width,
        height: work[0].height,
    };

    LayoutRects {
        tabs: clip(outer[0], area),
        tree: clip(columns[0], area),
        editor_tabs: clip(editor_split[0], area),
        editor: clip(editor_split[1], area),
        panel_tabs: clip(results_split[0], area),
        results: clip(results_split[1], area),
        main: clip(main, area),
        hint: clip(outer[2], area),
        status: clip(outer[3], area),
        command: clip(outer[4], area),
    }
}

/// Constrain a layout rect to the terminal area. Cassowary can return rects
/// outside the area when constraints exceed a tiny terminal; widgets must
/// never write outside the buffer.
fn clip(rect: Rect, area: Rect) -> Rect {
    let x = rect.x.max(area.x).min(area.right());
    let y = rect.y.max(area.y).min(area.bottom());
    let right = rect.right().min(area.right());
    let bottom = rect.bottom().min(area.bottom());
    Rect::new(x, y, right.saturating_sub(x), bottom.saturating_sub(y))
}

/// Which pane contains a terminal cell, if any.
pub fn pane_at(rects: &LayoutRects, x: u16, y: u16) -> Option<Pane> {
    for (pane, rect) in [
        (Pane::Tree, rects.tree),
        (Pane::Editor, rects.editor_tabs),
        (Pane::Editor, rects.editor),
        (Pane::Results, rects.panel_tabs),
        (Pane::Results, rects.results),
    ] {
        if x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height {
            return Some(pane);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{LayoutRects, LayoutState, Pane, compute, pane_at};
    use ratatui::layout::Rect;

    #[test]
    fn produces_side_by_side_panes_and_footer_rows() {
        let rects: LayoutRects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        assert!(rects.tabs.height == 2);
        assert!(rects.tree.width > 0);
        assert!(rects.editor_tabs.height == 1);
        assert!(rects.editor.height > 0);
        assert!(rects.panel_tabs.height == 1);
        assert!(rects.results.height > 0);
        assert_eq!(rects.editor_tabs.y, rects.panel_tabs.y);
        assert_eq!(rects.editor.y, rects.results.y);
        assert!(rects.results.x >= rects.editor.x + rects.editor.width);
        assert_eq!(rects.main.y, rects.editor_tabs.y);
        assert_eq!(rects.main.x, rects.editor_tabs.x);
        assert_eq!(
            rects.main.width,
            rects.editor_tabs.width + rects.panel_tabs.width
        );
        assert_eq!(
            rects.main.height,
            rects.editor_tabs.height + rects.editor.height
        );
        assert_eq!(rects.hint.height, 1);
        assert_eq!(rects.status.height, 1);
        assert_eq!(rects.command.height, 1);
    }

    #[test]
    fn maps_cells_to_panes() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        assert_eq!(pane_at(&rects, 1, rects.tree.y + 1), Some(Pane::Tree));
        assert_eq!(pane_at(&rects, 50, rects.editor.y + 2), Some(Pane::Editor));
        assert_eq!(
            pane_at(&rects, 70, rects.results.y + 2),
            Some(Pane::Results)
        );
        assert_eq!(pane_at(&rects, 50, 38), None);
        assert_eq!(pane_at(&rects, 50, 0), None);
    }

    #[test]
    fn layout_snapshot() {
        use crate::testing::render_to_string;
        use ratatui::widgets::{Block, Borders};

        let rendered = render_to_string(40, 12, |frame| {
            let rects = compute(frame.area(), &LayoutState::default());
            for (rect, title) in [
                (rects.tabs, "pages"),
                (rects.tree, "tree"),
                (rects.editor_tabs, "tabs"),
                (rects.editor, "editor"),
                (rects.panel_tabs, "panel"),
                (rects.results, "results"),
                (rects.hint, "hint"),
                (rects.status, "status"),
                (rects.command, "command"),
            ] {
                frame.render_widget(Block::default().borders(Borders::ALL).title(title), rect);
            }
        });
        insta::assert_snapshot!(rendered);
    }
}
