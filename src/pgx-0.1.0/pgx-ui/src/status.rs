use crate::theme::Theme;
use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// VS Code-style status bar: solid blue fill across the width, mode as a
/// dark chip on the left, position/page on the right.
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
        UnicodeWidthStr::width(right) as u16 + 2
    };
    let avail = area
        .width
        .saturating_sub(UnicodeWidthStr::width(chip.as_str()) as u16 + right_width + 1);
    let left = truncate(&left, avail as usize);
    let spans = vec![
        Span::styled(
            chip,
            Style::new()
                .bg(theme.sidebar())
                .fg(theme.foreground())
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(left, bar),
    ];
    frame.render_widget(Paragraph::new(Line::from(spans)).style(bar), area);
    if !right.is_empty() {
        let width = UnicodeWidthStr::width(right) as u16 + 2;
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

/// Cut `text` to at most `max` display cells, with an ellipsis when shortened.
pub(crate) fn truncate(text: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    if UnicodeWidthStr::width(text) <= max {
        return text.to_owned();
    }
    let budget = max.saturating_sub(1);
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let width = ch.width().unwrap_or(0);
        if used + width > budget {
            break;
        }
        out.push(ch);
        used += width;
    }
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::{render, truncate};
    use crate::{testing::render_to_string, theme::Theme};
    use unicode_width::UnicodeWidthStr;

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
    fn truncate_respects_display_width_for_cjk_and_combining() {
        let cjk = truncate("漢字かな", 5);
        assert_eq!(UnicodeWidthStr::width(cjk.as_str()), 5);
        assert!(cjk.ends_with('…'));
        let combining = truncate("e\u{0301}xyz", 2);
        assert_eq!(UnicodeWidthStr::width(combining.as_str()), 2);
        assert!(combining.starts_with("e\u{0301}"));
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
