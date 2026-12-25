use ratatui::layout::{Constraint, Direction, Layout, Rect};

/// Minimum and maximum fractions for the sidebar and editor split.
pub const TREE_WIDTH_MIN: f32 = 0.12;
pub const TREE_WIDTH_MAX: f32 = 0.45;
pub const EDITOR_HEIGHT_MIN: f32 = 0.25;
pub const EDITOR_HEIGHT_MAX: f32 = 0.75;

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

/// Draggable split divider on the query page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Divider {
    Tree,
    Editor,
}

#[derive(Debug, Clone, Copy)]
pub struct LayoutState {
    pub tree_width: f32,
    /// Editor share of the height to the right of the sidebar; the rest is results.
    pub editor_height: f32,
    /// Temporarily show only the focused SQL pane; cleared on page switch.
    pub maximized: Option<Pane>,
    /// Hide the contextual hint bar to give the work area an extra row.
    pub compact: bool,
    /// Hide the schema sidebar to give the work area full width.
    pub tree_hidden: bool,
}

impl Default for LayoutState {
    fn default() -> Self {
        Self {
            tree_width: 0.20,
            editor_height: 0.50,
            maximized: None,
            compact: false,
            tree_hidden: false,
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

/// Split the terminal VS Code-style: page tabs on top, sidebar + stacked editor/results,
/// then hint, status bar and command line.
pub fn compute(area: Rect, state: &LayoutState) -> LayoutRects {
    let hint_height = if state.compact { 0 } else { 1 };
    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(3),
            Constraint::Length(hint_height),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(area);
    let body = outer[1];
    if let Some(pane) = state.maximized {
        let zero = Rect::new(area.x, area.y, 0, 0);
        let tab_row = |area: Rect| Rect {
            x: area.x,
            y: area.y,
            width: area.width,
            height: 1.min(area.height),
        };
        let rest = |area: Rect| Rect {
            x: area.x,
            y: area.y.saturating_add(1),
            width: area.width,
            height: area.height.saturating_sub(1),
        };
        let (tree, editor_tabs, editor, panel_tabs, results, main) = match pane {
            Pane::Tree => (body, zero, zero, zero, zero, zero),
            Pane::Editor => (zero, tab_row(body), rest(body), zero, zero, body),
            Pane::Results => (zero, zero, zero, tab_row(body), rest(body), body),
        };
        return LayoutRects {
            tabs: clip(outer[0], area),
            tree: clip(tree, area),
            editor_tabs: clip(editor_tabs, area),
            editor: clip(editor, area),
            panel_tabs: clip(panel_tabs, area),
            results: clip(results, area),
            main: clip(main, area),
            hint: clip(outer[2], area),
            status: clip(outer[3], area),
            command: clip(outer[4], area),
        };
    }

    let tree_w = if state.tree_hidden {
        0
    } else {
        ((f32::from(outer[1].width) * state.tree_width.clamp(TREE_WIDTH_MIN, TREE_WIDTH_MAX))
            .round() as u16)
            .min(outer[1].width.saturating_sub(1))
    };
    let columns = if state.tree_hidden {
        vec![
            Rect {
                x: outer[1].x,
                y: outer[1].y,
                width: 0,
                height: outer[1].height,
            },
            outer[1],
        ]
    } else {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(tree_w), Constraint::Min(1)])
            .split(outer[1])
            .to_vec()
    };
    let columns = [columns[0], columns[1]];

    let work_h = columns[1].height;
    let editor_h = ((f32::from(work_h)
        * state
            .editor_height
            .clamp(EDITOR_HEIGHT_MIN, EDITOR_HEIGHT_MAX))
    .round() as u16)
        .min(work_h.saturating_sub(1));
    let work = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(editor_h), Constraint::Min(1)])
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
        width: work[0].width,
        height: work[0].height + work[1].height,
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

/// Union of sidebar + work columns used as the full page surface by the
/// non-SQL pages (History, Connections, Settings, Schema).
pub fn content_area(rects: &LayoutRects) -> Rect {
    Rect {
        x: rects.tree.x,
        y: rects.tree.y,
        width: rects.tree.width + rects.main.width,
        height: rects.tree.height.max(rects.main.height),
    }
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
    use super::{LayoutRects, LayoutState, Pane, compute, content_area, pane_at};
    use ratatui::layout::Rect;

    #[test]
    fn produces_stacked_query_panes_and_footer_rows() {
        let rects: LayoutRects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        assert!(rects.tabs.height == 2);
        assert!(rects.tree.width > 0);
        assert!(rects.editor_tabs.height == 1);
        assert!(rects.editor.height > 0);
        assert!(rects.panel_tabs.height == 1);
        assert!(rects.results.height > 0);
        assert_eq!(rects.editor_tabs.width, rects.panel_tabs.width);
        assert_eq!(rects.editor.x, rects.results.x);
        assert!(rects.results.y >= rects.editor.y + rects.editor.height);
        assert_eq!(rects.main.y, rects.editor_tabs.y);
        assert_eq!(rects.main.x, rects.editor_tabs.x);
        assert_eq!(rects.main.width, rects.editor_tabs.width);
        assert_eq!(
            rects.main.height,
            rects.editor_tabs.height
                + rects.editor.height
                + rects.panel_tabs.height
                + rects.results.height
        );
        assert_eq!(rects.hint.height, 1);
        assert_eq!(rects.status.height, 1);
        assert_eq!(rects.command.height, 1);
    }

    #[test]
    fn compact_hides_hint_and_expands_the_work_area() {
        let area = Rect::new(0, 0, 100, 40);
        let normal = compute(area, &LayoutState::default());
        let compact = compute(
            area,
            &LayoutState {
                compact: true,
                ..Default::default()
            },
        );
        assert_eq!(compact.hint.height, 0);
        assert_eq!(compact.main.height, normal.main.height + 1);
        assert_eq!(compact.status.height, 1);
        assert_eq!(compact.command.height, 1);
    }

    #[test]
    fn editor_split_moves_in_single_row_steps() {
        let area = Rect::new(0, 0, 100, 40);
        let mut state = LayoutState::default();
        let base = compute(area, &state);
        state.editor_height = 19.0 / f32::from(base.main.height);
        let rects = compute(area, &state);
        assert_eq!(rects.panel_tabs.y, base.main.y + 19);
        assert_eq!(rects.editor_tabs.y, base.main.y);
        assert_eq!(rects.results.y, rects.panel_tabs.y + 1);
        assert!(rects.editor.width < 100);
    }

    #[test]
    fn maximized_pane_fills_body_and_zeroes_hidden_panes() {
        let area = Rect::new(0, 0, 100, 40);
        let mut state = LayoutState {
            maximized: Some(Pane::Tree),
            ..Default::default()
        };
        let rects = compute(area, &state);
        assert_eq!(rects.tree.width, 100);
        assert_eq!(rects.tree.height, 35);
        assert_eq!(rects.editor.width, 0);
        assert_eq!(rects.results.width, 0);
        assert_eq!(content_area(&rects), rects.tree);

        state.maximized = Some(Pane::Editor);
        let rects = compute(area, &state);
        assert_eq!(rects.tree.width, 0);
        assert_eq!(rects.editor.width, 100);
        assert_eq!(rects.editor_tabs.width, 100);
        assert_eq!(rects.results.width, 0);
        assert_eq!(rects.editor.y, rects.tabs.bottom() + 1);

        state.maximized = Some(Pane::Results);
        let rects = compute(area, &state);
        assert_eq!(rects.tree.width, 0);
        assert_eq!(rects.results.width, 100);
        assert_eq!(rects.panel_tabs.width, 100);
        assert_eq!(rects.editor.width, 0);
        assert_eq!(rects.results.y, rects.tabs.bottom() + 1);
    }

    #[test]
    fn maps_cells_to_panes() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        assert_eq!(pane_at(&rects, 1, rects.tree.y + 1), Some(Pane::Tree));
        assert_eq!(pane_at(&rects, 50, rects.editor.y + 2), Some(Pane::Editor));
        assert_eq!(
            pane_at(&rects, 50, rects.results.y + 2),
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

    #[test]
    fn hidden_sidebar_gives_full_width_to_main() {
        let layout = LayoutState {
            tree_hidden: true,
            ..Default::default()
        };
        let rects = compute(Rect::new(0, 0, 120, 40), &layout);
        assert_eq!(rects.tree.width, 0);
        assert!(rects.main.width >= 118);
        assert_eq!(rects.editor_tabs.x, rects.main.x);
    }
}
