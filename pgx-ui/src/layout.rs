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
            Pane::Tree => "tree",
            Pane::Editor => "editor",
            Pane::Results => "results",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LayoutState {
    pub tree_width: f32,
    pub editor_height: f32,
}

impl Default for LayoutState {
    fn default() -> Self {
        Self {
            tree_width: 0.20,
            editor_height: 0.45,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LayoutRects {
    pub tree: Rect,
    pub editor: Rect,
    pub results: Rect,
    pub status: Rect,
    pub command: Rect,
}

/// Split the terminal into the five regions used by the shell.
pub fn compute(area: Rect, state: &LayoutState) -> LayoutRects {
    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(3),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(area);

    let tree_pct = (state.tree_width.clamp(0.12, 0.45) * 100.0) as u16;
    let columns = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(tree_pct), Constraint::Min(1)])
        .split(outer[0]);

    let editor_pct = (state.editor_height.clamp(0.20, 0.70) * 100.0) as u16;
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(editor_pct), Constraint::Min(1)])
        .split(columns[1]);

    LayoutRects {
        tree: columns[0],
        editor: rows[0],
        results: rows[1],
        status: outer[1],
        command: outer[2],
    }
}

/// Which pane contains a terminal cell, if any.
pub fn pane_at(rects: &LayoutRects, x: u16, y: u16) -> Option<Pane> {
    for (pane, rect) in [
        (Pane::Tree, rects.tree),
        (Pane::Editor, rects.editor),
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
    fn produces_five_non_empty_regions() {
        let rects: LayoutRects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        assert!(rects.tree.width > 0);
        assert!(rects.editor.height > 0);
        assert!(rects.results.height > 0);
        assert_eq!(rects.status.height, 1);
        assert_eq!(rects.command.height, 1);
    }

    #[test]
    fn maps_cells_to_panes() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        assert_eq!(pane_at(&rects, 1, 1), Some(Pane::Tree));
        assert_eq!(pane_at(&rects, 50, 2), Some(Pane::Editor));
        assert_eq!(pane_at(&rects, 50, 30), Some(Pane::Results));
        assert_eq!(pane_at(&rects, 50, 38), None);
    }

    #[test]
    fn layout_snapshot() {
        use crate::testing::render_to_string;
        use ratatui::widgets::{Block, Borders};

        let rendered = render_to_string(40, 12, |frame| {
            let rects = compute(frame.area(), &LayoutState::default());
            for (rect, title) in [
                (rects.tree, "tree"),
                (rects.editor, "editor"),
                (rects.results, "results"),
                (rects.status, "status"),
                (rects.command, "command"),
            ] {
                frame.render_widget(Block::default().borders(Borders::ALL).title(title), rect);
            }
        });
        insta::assert_snapshot!(rendered);
    }
}
