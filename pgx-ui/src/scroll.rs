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

/// Draw a one-column vertical scrollbar on the right border of `area` when
/// `content` exceeds `view`. `offset` is the first visible line/row.
pub fn render_vertical(
    frame: &mut Frame<'_>,
    area: Rect,
    offset: usize,
    view: usize,
    content: usize,
    theme: &Theme,
) {
    if content <= view || view == 0 || area.width < 3 || area.height < 4 {
        return;
    }
    let track = usize::from(area.height.saturating_sub(2));
    if track == 0 {
        return;
    }
    let max_offset = content.saturating_sub(view);
    let offset = offset.min(max_offset);
    let thumb = ((track * view) / content).clamp(1, track);
    let max_thumb_start = track - thumb;
    let thumb_start = (max_thumb_start * offset)
        .checked_div(max_offset)
        .unwrap_or(0);
    let mut spans = Vec::with_capacity(track);
    for index in 0..track {
        let in_thumb = index >= thumb_start && index < thumb_start + thumb;
        let (symbol, color) = if in_thumb {
            ("┃", theme.accent())
        } else {
            ("│", theme.border())
        };
        spans.push(Span::styled(symbol, Style::new().fg(color)));
    }
    let rect = Rect {
        x: area.x + area.width - 1,
        y: area.y + 1,
        width: 1,
        height: track as u16,
    };
    frame.render_widget(
        Paragraph::new(spans.into_iter().map(Line::from).collect::<Vec<_>>()),
        rect,
    );
}

#[cfg(test)]
mod tests {
    use super::render_vertical;
    use crate::testing::render_to_string;
    use crate::theme::Theme;

    #[test]
    fn renders_thumb_on_right_border() {
        let rendered = render_to_string(8, 6, |frame| {
            render_vertical(frame, frame.area(), 4, 4, 20, &Theme::default());
        });
        assert!(rendered.contains('┃'), "{rendered}");
        assert!(rendered.contains('│'), "{rendered}");
    }

    #[test]
    fn hidden_when_content_fits() {
        let rendered = render_to_string(8, 6, |frame| {
            render_vertical(frame, frame.area(), 0, 4, 4, &Theme::default());
        });
        assert!(!rendered.contains('┃'), "{rendered}");
    }
}
