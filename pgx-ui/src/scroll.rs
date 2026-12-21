//! Horizontal scroll indicators drawn on pane bottom borders.

use crate::theme::Theme;
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::Paragraph,
};

/// Draw a one-row horizontal scrollbar on the bottom border of `area` when
/// `content` exceeds `view`. `offset` is the leftmost visible column/cell.
pub fn render_horizontal(
    frame: &mut Frame<'_>,
    area: Rect,
    offset: usize,
    view: usize,
    content: usize,
    theme: &Theme,
) {
    if content <= view || view == 0 || area.width < 5 || area.height < 2 {
        return;
    }
    let width = usize::from(area.width.saturating_sub(2));
    if width == 0 {
        return;
    }
    let max_offset = content.saturating_sub(view);
    let offset = offset.min(max_offset);
    let arrows = width >= 5;
    let track = if arrows { width - 2 } else { width };
    let thumb = ((track * view) / content).clamp(1, track);
    let max_thumb_start = track - thumb;
    let thumb_start = (max_thumb_start * offset)
        .checked_div(max_offset)
        .unwrap_or(0);
    let mut spans = Vec::with_capacity(width);
    if arrows {
        let color = if offset > 0 {
            theme.accent()
        } else {
            theme.muted()
        };
        spans.push(Span::styled("◀", Style::new().fg(color)));
    }
    for index in 0..track {
        let in_thumb = index >= thumb_start && index < thumb_start + thumb;
        let (symbol, color) = if in_thumb {
            ("━", theme.accent())
        } else {
            ("─", theme.border())
        };
        spans.push(Span::styled(symbol, Style::new().fg(color)));
    }
    if arrows {
        let color = if offset < max_offset {
            theme.accent()
        } else {
            theme.muted()
        };
        spans.push(Span::styled("▶", Style::new().fg(color)));
    }
    let row = Rect {
        x: area.x + 1,
        y: area.y + area.height - 1,
        width: area.width.saturating_sub(2),
        height: 1,
    };
    frame.render_widget(Paragraph::new(Line::from(spans)), row);
}
