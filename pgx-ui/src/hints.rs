use crate::theme::Theme;
use ratatui::{Frame, layout::Rect, style::Style, widgets::Paragraph};
use unicode_width::UnicodeWidthStr;

/// One-line contextual key hint bar above the status line.
pub fn render(frame: &mut Frame<'_>, area: Rect, text: &str, theme: &Theme) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let style = Style::new().bg(theme.sidebar()).fg(theme.muted());
    let line = fit_hints(text, area.width as usize);
    frame.render_widget(Paragraph::new(line).style(style), area);
}

/// Fit whole hints separated by ` · `, dropping trailing ones with an ellipsis
/// instead of cutting a key hint mid-word.
fn fit_hints(text: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let full = format!(" {text} ");
    if UnicodeWidthStr::width(full.as_str()) <= max {
        return full;
    }
    let budget = max.saturating_sub(2);
    let mut out = String::new();
    let mut used = 1usize;
    for (index, part) in text.split(" · ").enumerate() {
        let separator = if index == 0 { 0 } else { 3 };
        let width = UnicodeWidthStr::width(part) + separator;
        if used + width > budget {
            break;
        }
        if index > 0 {
            out.push_str(" · ");
        }
        out.push_str(part);
        used += width;
    }
    if out.is_empty() {
        return crate::status::truncate(&format!(" {text} "), max);
    }
    let mut line = format!(" {out} …");
    let pad = max.saturating_sub(UnicodeWidthStr::width(line.as_str()));
    line.push_str(&" ".repeat(pad));
    line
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
        assert!(rendered.contains("hjkl move"), "{rendered}");
        assert!(!rendered.contains("Ent"), "{rendered}");
    }
}
