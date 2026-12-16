use crate::theme::Theme;
use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};

/// VS Code-style status bar: solid blue fill across the width, mode as an
/// amber chip on the left, position/page on the right.
pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    focus: &str,
    mode: &str,
    theme: &Theme,
    details: &[&str],
    right: &str,
) {
    let bar = Style::new()
        .bg(theme.status())
        .fg(ratatui::style::Color::White);
    let mut spans = vec![
        Span::styled(
            format!(" {} ", mode.to_uppercase()),
            Style::new()
                .bg(theme.accent())
                .fg(theme.background())
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!(" {focus} "), bar),
    ];
    for detail in details {
        if detail.is_empty() {
            continue;
        }
        spans.push(Span::styled(format!(" {detail} "), bar));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)).style(bar), area);
    if !right.is_empty() {
        let width = right.chars().count() as u16 + 2;
        if area.width > width {
            let rect = Rect {
                x: area.x + area.width - width,
                y: area.y,
                width,
                height: 1,
            };
            frame.render_widget(
                Paragraph::new(format!("{right} "))
                    .style(bar)
                    .alignment(Alignment::Right),
                rect,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::render;
    use crate::{testing::render_to_string, theme::Theme};

    #[test]
    fn status_snapshot() {
        let rendered = render_to_string(40, 1, |frame| {
            render(
                frame,
                frame.area(),
                "editor",
                "normal",
                &Theme::default(),
                &["idle"],
                "Ln 1, Col 1",
            );
        });
        insta::assert_snapshot!(rendered);
    }
}
