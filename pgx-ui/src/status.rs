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
    let chip = format!(" {} ", mode.to_uppercase());
    let mut left = format!(" {focus} ");
    for detail in details {
        if detail.is_empty() {
            continue;
        }
        left.push_str(&format!(" {detail} "));
    }
    let right_width = if right.is_empty() {
        0
    } else {
        right.chars().count() as u16 + 2
    };
    let avail = area
        .width
        .saturating_sub(chip.chars().count() as u16 + right_width + 1);
    let left = truncate(&left, avail as usize);
    let spans = vec![
        Span::styled(
            chip,
            Style::new()
                .bg(theme.accent())
                .fg(theme.background())
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(left, bar),
    ];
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

/// Cut `text` to at most `max` chars, with an ellipsis when shortened.
fn truncate(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if max == 0 {
        return String::new();
    }
    if count <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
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

    #[test]
    fn status_truncates_the_message_before_the_right_hint() {
        let rendered = render_to_string(40, 1, |frame| {
            render(
                frame,
                frame.area(),
                "editor",
                "normal",
                &Theme::default(),
                &["connection failed — :connect <url>"],
                "Ln 1, Col 1",
            );
        });
        assert!(rendered.contains('…'), "{rendered}");
        assert!(rendered.contains("Ln 1, Col 1"), "{rendered}");
    }
}
