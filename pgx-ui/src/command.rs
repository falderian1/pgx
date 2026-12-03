use crate::theme::Theme;
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::Paragraph,
};

pub fn render(frame: &mut Frame<'_>, area: Rect, active: bool, buffer: &str, theme: &Theme) {
    let prompt = Span::styled(
        ":",
        Style::new().fg(if active {
            theme.accent()
        } else {
            theme.muted()
        }),
    );
    let text = Span::styled(buffer.to_owned(), Style::new().fg(theme.foreground()));
    frame.render_widget(Paragraph::new(Line::from(vec![prompt, text])), area);
}

#[cfg(test)]
mod tests {
    use super::render;
    use crate::{testing::render_to_string, theme::Theme};

    #[test]
    fn command_line_snapshot() {
        let rendered = render_to_string(30, 1, |frame| {
            render(
                frame,
                frame.area(),
                true,
                "export csv out.csv",
                &Theme::default(),
            );
        });
        insta::assert_snapshot!(rendered);
    }

    #[test]
    fn empty_command_line_snapshot() {
        let rendered = render_to_string(30, 1, |frame| {
            render(frame, frame.area(), false, "", &Theme::default());
        });
        insta::assert_snapshot!(rendered);
    }
}
