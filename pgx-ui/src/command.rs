use crate::theme::Theme;
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::Paragraph,
};

pub fn render(frame: &mut Frame<'_>, area: Rect, active: bool, buffer: &str, theme: &Theme) {
    render_with_prompt(frame, area, active, ":", buffer, theme);
}

pub fn render_with_prompt(
    frame: &mut Frame<'_>,
    area: Rect,
    active: bool,
    prompt_text: &str,
    buffer: &str,
    theme: &Theme,
) {
    let prompt = Span::styled(
        prompt_text.to_owned(),
        Style::new()
            .fg(if active {
                theme.accent()
            } else {
                theme.muted()
            })
            .bg(theme.sidebar()),
    );
    let text = Span::styled(
        buffer.to_owned(),
        Style::new().fg(theme.foreground()).bg(theme.sidebar()),
    );
    frame.render_widget(
        Paragraph::new(Line::from(vec![prompt, text])).style(Style::new().bg(theme.sidebar())),
        area,
    );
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
