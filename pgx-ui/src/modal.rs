//! Centered modal panel shared by dialogs, managers and confirmations.

use crate::theme::Theme;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};
use unicode_width::UnicodeWidthStr;

/// Compute the centered modal rect without rendering it.
pub fn rect_for(
    area: Rect,
    line_count: usize,
    preferred_width: u16,
    preferred_height: u16,
    has_hint: bool,
) -> Rect {
    let width = preferred_width
        .min(area.width.saturating_sub(2))
        .max(20.min(area.width));
    let inner_height = line_count.min(usize::from(area.height.saturating_sub(6))) as u16;
    let height = (inner_height + 4 + u16::from(has_hint))
        .min(preferred_height.max(3))
        .min(area.height)
        .max(3.min(area.height));
    let x = area.x + (area.width.saturating_sub(width)) / 2;
    let y = area.y + (area.height.saturating_sub(height)) / 2;
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// Render a centered modal and return the inner content area.
#[allow(clippy::too_many_arguments)]
pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    hint: &str,
    lines: Vec<Line<'static>>,
    preferred_width: u16,
    preferred_height: u16,
    theme: &Theme,
) -> Rect {
    let rect = rect_for(
        area,
        lines.len(),
        preferred_width,
        preferred_height,
        !hint.is_empty(),
    );
    frame.render_widget(Clear, rect);
    let mut block = Block::default()
        .borders(Borders::ALL)
        .border_type(theme.border_type())
        .title(format!(" {title} "))
        .border_style(Style::new().fg(theme.accent()))
        .style(Style::new().fg(theme.foreground()).bg(theme.background()));
    if !hint.is_empty() {
        block = block.title_bottom(Line::from(Span::styled(
            format!(" {hint} "),
            Style::new().fg(theme.muted()),
        )));
    }
    frame.render_widget(block, rect);
    let inner = Rect {
        x: rect.x + 1,
        y: rect.y + 1,
        width: rect.width.saturating_sub(2),
        height: rect.height.saturating_sub(3 + u16::from(!hint.is_empty())),
    };
    frame.render_widget(Paragraph::new(lines), inner);
    inner
}

/// Build a selectable modal row with truncation to `width`.
pub fn selectable_line(
    marker: &str,
    text: &str,
    selected: bool,
    width: usize,
    theme: &Theme,
) -> Line<'static> {
    let prefix = format!("{marker} ");
    let budget = width.saturating_sub(UnicodeWidthStr::width(prefix.as_str()));
    let mut clipped = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let ch_width = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + ch_width > budget.saturating_sub(1).max(1) {
            clipped.push('…');
            break;
        }
        clipped.push(ch);
        used += ch_width;
    }
    let style = if selected {
        Style::new()
            .bg(theme.accent())
            .fg(theme.on_accent())
            .add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(theme.foreground())
    };
    Line::from(Span::styled(format!("{prefix}{clipped}"), style))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_centered_and_clipped() {
        let theme = Theme::default();
        let rendered = crate::testing::render_to_string(60, 16, |frame| {
            render(
                frame,
                frame.area(),
                "dialog",
                "Enter ok · Esc cancel",
                vec![selectable_line(
                    ">",
                    "a very long line that should clip",
                    true,
                    30,
                    &theme,
                )],
                40,
                8,
                &theme,
            );
        });
        assert!(rendered.contains("dialog"));
        assert!(rendered.contains("Enter ok"));
        assert!(rendered.contains("very long line"));
    }
}
