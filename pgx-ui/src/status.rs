use crate::theme::Theme;
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::Paragraph,
};

pub fn render(frame: &mut Frame<'_>, area: Rect, focus: &str, mode: &str, theme: &Theme) {
    let line = Line::from(vec![
        Span::styled(format!(" {mode} "), Style::new().fg(theme.accent())),
        Span::raw("  "),
        Span::styled(focus, Style::new().fg(theme.foreground())),
        Span::styled("   idle", Style::new().fg(theme.muted())),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

#[cfg(test)]
mod tests {
    use super::render;
    use crate::{testing::render_to_string, theme::Theme};

    #[test]
    fn status_snapshot() {
        let rendered = render_to_string(40, 1, |frame| {
            render(frame, frame.area(), "editor", "normal", &Theme::default());
        });
        insta::assert_snapshot!(rendered);
    }
}
