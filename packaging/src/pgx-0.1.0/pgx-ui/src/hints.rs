use crate::theme::Theme;
use ratatui::{Frame, layout::Rect, style::Style, widgets::Paragraph};

/// One-line contextual key hint bar above the status line.
pub fn render(frame: &mut Frame<'_>, area: Rect, text: &str, theme: &Theme) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let style = Style::new().bg(theme.sidebar()).fg(theme.muted());
    let line = crate::status::truncate(&format!(" {text} "), area.width as usize);
    frame.render_widget(Paragraph::new(line).style(style), area);
}

#[cfg(test)]
mod tests {
    use super::render;
    use crate::{testing::render_to_string, theme::Theme};

    #[test]
    fn hint_snapshot() {
        let rendered = render_to_string(60, 1, |frame| {
            render(
                frame,
                frame.area(),
                "i insert · Alt-Enter run · : cmd",
                &Theme::default(),
            );
        });
        insta::assert_snapshot!(rendered);
    }

    #[test]
    fn hint_truncates_to_width() {
        let rendered = render_to_string(16, 1, |frame| {
            render(
                frame,
                frame.area(),
                "hjkl move · Enter inspect",
                &Theme::default(),
            );
        });
        assert!(rendered.contains('…'), "{rendered}");
        assert_eq!(rendered.trim_end_matches('\n').chars().count(), 16);
    }
}
