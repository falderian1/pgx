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
    let term_width = usize::from(area.width);
    let prompt_width = unicode_width::UnicodeWidthStr::width(prompt_text);
    let budget = term_width.saturating_sub(prompt_width);
    let text = if unicode_width::UnicodeWidthStr::width(buffer) <= budget {
        buffer.to_owned()
    } else {
        let budget = budget.saturating_sub(1);
        let chars: Vec<char> = buffer.chars().collect();
        let mut used = 0usize;
        let mut start = chars.len();
        while start > 0 {
            let width = unicode_width::UnicodeWidthChar::width(chars[start - 1]).unwrap_or(0);
            if used + width > budget {
                break;
            }
            used += width;
            start -= 1;
        }
        let mut out = String::from("…");
        out.extend(chars[start..].iter());
        out
    };
    let text = Span::styled(
        text,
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
    fn long_command_line_keeps_the_tail_visible() {
        let rendered = render_to_string(20, 1, |frame| {
            render(
                frame,
                frame.area(),
                true,
                "012345678901234567890123456789",
                &Theme::default(),
            );
        });
        assert!(rendered.contains('…'), "{rendered}");
        assert!(rendered.contains("6789"), "{rendered}");
    }

    #[test]
    fn empty_command_line_snapshot() {
        let rendered = render_to_string(30, 1, |frame| {
            render(frame, frame.area(), false, "", &Theme::default());
        });
        insta::assert_snapshot!(rendered);
    }
}
