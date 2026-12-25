//! Right-click context menu: a small list anchored at the click point.

use crate::theme::Theme;
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};

/// One menu entry. `id` is resolved to an app action when accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: &'static str,
    pub label: &'static str,
}

#[derive(Debug, Clone, Default)]
pub struct ContextMenu {
    pub open: bool,
    /// Anchor, in terminal cells.
    pub x: u16,
    pub y: u16,
    pub items: Vec<Item>,
    pub selected: usize,
}

impl ContextMenu {
    pub fn show(&mut self, x: u16, y: u16, items: Vec<Item>) {
        self.open = true;
        self.x = x;
        self.y = y;
        self.selected = 0;
        self.items = items;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.items.clear();
        self.selected = 0;
    }

    pub fn move_selection(&mut self, down: bool) {
        if self.items.is_empty() {
            return;
        }
        self.selected = if down {
            (self.selected + 1).min(self.items.len() - 1)
        } else {
            self.selected.saturating_sub(1)
        };
    }

    pub fn selected_id(&self) -> Option<&'static str> {
        self.items.get(self.selected).map(|item| item.id)
    }
}

/// Widest menu label measured in terminal display cells.
pub fn label_width(items: &[Item]) -> usize {
    items
        .iter()
        .map(|item| unicode_width::UnicodeWidthStr::width(item.label))
        .max()
        .unwrap_or(0)
}

/// Render the menu, clamped so it always stays inside `area`.
pub fn render(frame: &mut Frame<'_>, area: Rect, menu: &ContextMenu, theme: &Theme) {
    if !menu.open || menu.items.is_empty() {
        return;
    }
    let label_width = label_width(&menu.items);
    let width = (label_width as u16 + 4).min(area.width);
    let height = (menu.items.len() as u16 + 2).min(area.height);
    if width == 0 || height == 0 {
        return;
    }
    let max_x = area.x + area.width.saturating_sub(width);
    let max_y = area.y + area.height.saturating_sub(height);
    let x = menu.x.clamp(area.x, max_x);
    let y = menu.y.clamp(area.y, max_y);
    let rect = Rect {
        x,
        y,
        width,
        height,
    };

    let lines: Vec<Line> = menu
        .items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let style = if index == menu.selected {
                Style::new().bg(theme.accent()).fg(theme.on_accent())
            } else {
                Style::new().fg(theme.foreground())
            };
            Line::from(Span::styled(format!(" {} ", item.label), style))
        })
        .collect();

    frame.render_widget(Clear, rect);
    let widget = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(theme.border_type())
            .border_style(Style::new().fg(theme.accent()))
            .style(Style::new().fg(theme.foreground()).bg(theme.background())),
    );
    frame.render_widget(widget, rect);
}

#[cfg(test)]
mod tests {
    use super::{ContextMenu, Item, render};

    fn menu() -> ContextMenu {
        let mut menu = ContextMenu::default();
        menu.show(
            10,
            5,
            vec![
                Item {
                    id: "copy_cell",
                    label: "copy cell",
                },
                Item {
                    id: "copy_row",
                    label: "copy row",
                },
            ],
        );
        menu
    }

    #[test]
    fn selection_clamps_at_both_ends() {
        let mut menu = menu();
        menu.move_selection(false);
        assert_eq!(menu.selected, 0);
        menu.move_selection(true);
        menu.move_selection(true);
        assert_eq!(menu.selected, 1);
        assert_eq!(menu.selected_id(), Some("copy_row"));
    }

    #[test]
    fn close_clears_items() {
        let mut menu = menu();
        menu.close();
        assert!(!menu.open);
        assert!(menu.items.is_empty());
        assert!(menu.selected_id().is_none());
    }

    #[test]
    fn clears_text_behind_menu() {
        use crate::theme::Theme;
        use ratatui::{Terminal, backend::TestBackend, widgets::Paragraph};
        let mut menu = menu();
        menu.x = 2;
        menu.y = 1;
        let mut terminal = Terminal::new(TestBackend::new(20, 8)).expect("test backend");
        terminal
            .draw(|frame| {
                frame.render_widget(
                    Paragraph::new("XXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX"),
                    frame.area(),
                );
                render(frame, frame.area(), &menu, &Theme::default());
            })
            .expect("draw");
        let cell = &terminal.backend().buffer()[(3, 3)];
        assert_eq!(cell.symbol(), " ");
        assert_eq!(cell.bg, Theme::default().background());
    }

    #[test]
    fn renders_inside_the_frame() {
        let mut menu = menu();
        menu.x = 95;
        menu.y = 19;
        let rendered = crate::testing::render_to_string(20, 6, |frame| {
            render(frame, frame.area(), &menu, &crate::theme::Theme::default());
        });
        insta::assert_snapshot!(rendered);
    }
}
