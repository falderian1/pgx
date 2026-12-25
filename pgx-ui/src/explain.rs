//! EXPLAIN viewer: render a Postgres plan as an indented tree with the
//! slowest node highlighted.
//!
//! Input is the text output of `EXPLAIN (ANALYZE, ...)`; the builder is a
//! line-scan over indentation, no parser.

/// One plan node line, with depth and optional timing.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanLine {
    pub depth: usize,
    pub text: String,
    /// Actual total time in ms when the plan carries timing.
    pub time_ms: Option<f64>,
}

/// Build the plan tree from EXPLAIN text.
pub fn build(text: &str) -> Vec<PlanLine> {
    let mut lines = Vec::new();
    for raw in text.lines() {
        if raw.trim().is_empty() {
            continue;
        }
        let trimmed = raw.trim_start();
        let depth = if trimmed.starts_with("->") || trimmed.starts_with("->>") {
            raw.chars().take_while(|c| *c == ' ').count() / 2
        } else {
            0
        };
        let time_ms = extract_time(trimmed);
        lines.push(PlanLine {
            depth,
            text: trimmed.to_owned(),
            time_ms,
        });
    }
    lines
}

/// Pull `actual time=1.234..5.678` or `Execution Time: 12.345 ms` values.
fn extract_time(line: &str) -> Option<f64> {
    if let Some(rest) = line
        .find("actual time=")
        .map(|i| &line[i + "actual time=".len()..])
    {
        // `start..end rows=...`: take the end (total) time.
        if let Some(end) = rest.find("..") {
            let after = &rest[end + 2..];
            let value: String = after
                .chars()
                .skip_while(|c| !c.is_ascii_digit())
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if let Ok(total) = value.parse() {
                return Some(total);
            }
        }
    }
    if let Some(rest) = line
        .find("Execution Time:")
        .map(|i| &line[i + "Execution Time:".len()..])
    {
        let value: String = rest
            .chars()
            .skip_while(|c| !c.is_ascii_digit())
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        return value.parse().ok();
    }
    None
}

/// Index of the slowest node, for highlighting.
pub fn slowest(lines: &[PlanLine]) -> Option<usize> {
    lines
        .iter()
        .enumerate()
        .filter_map(|(index, line)| line.time_ms.map(|time| (time, index)))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, index)| index)
}

use crate::theme::Theme;
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};

/// Render the plan into `area`.
pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    lines: &[PlanLine],
    slow: Option<usize>,
    theme: &Theme,
) {
    render_scrolled(frame, area, lines, slow, theme, 0);
}

/// Render the plan starting at display line `scroll` (clamped).
pub fn render_scrolled(
    frame: &mut Frame<'_>,
    area: Rect,
    lines: &[PlanLine],
    slow: Option<usize>,
    theme: &Theme,
    scroll: usize,
) {
    let visible = area.height.saturating_sub(2) as usize;
    let max_scroll = lines.len().saturating_sub(visible);
    let scroll = scroll.min(max_scroll);
    let mut rows = Vec::new();
    for (offset, line) in lines.iter().skip(scroll).take(visible).enumerate() {
        let index = scroll + offset;
        let indent = "  ".repeat(line.depth);
        let style = if Some(index) == slow {
            Style::new().bg(theme.accent()).fg(theme.on_accent())
        } else {
            Style::new().fg(theme.foreground())
        };
        rows.push(Line::from(Span::styled(
            format!("{indent}{}", line.text),
            style,
        )));
    }
    let title = if max_scroll > 0 {
        format!("explain {}:{} · Esc close", scroll + 1, lines.len())
    } else {
        "explain · Esc close".to_owned()
    };
    frame.render_widget(Clear, area);
    let widget = Paragraph::new(rows).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(theme.border_type())
            .title(title)
            .border_style(Style::new().fg(theme.accent()))
            .style(Style::new().fg(theme.foreground()).bg(theme.background())),
    );
    frame.render_widget(widget, area);
}

#[cfg(test)]
mod tests {
    use super::{build, slowest};
    use crate::{testing::render_to_string, theme::Theme};

    const PLAN: &str = "Seq Scan on users  (cost=0.00..34.00 rows=2000 width=36) (actual time=0.010..8.123 rows=2000 loops=1)\n  ->  Index Scan using users_pkey on orders  (cost=0.29..8.30 rows=1 width=8) (actual time=0.004..0.005 rows=1 loops=2000)\nPlanning Time: 0.123 ms\nExecution Time: 9.456 ms";

    #[test]
    fn builds_tree_with_depths() {
        let lines = build(PLAN);
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].depth, 0);
        assert_eq!(lines[1].depth, 1);
        assert!(lines[1].text.starts_with("->"));
    }

    #[test]
    fn extracts_times() {
        let lines = build(PLAN);
        assert_eq!(lines[0].time_ms, Some(8.123));
        assert_eq!(lines[1].time_ms, Some(0.005));
        assert_eq!(lines[3].time_ms, Some(9.456));
    }

    #[test]
    fn slowest_node_is_the_scan() {
        let lines = build(PLAN);
        // Execution Time line (9.456) is index 3 and dominates the timed
        // plan lines; without it the seq scan (index 0, 8.123) is slowest.
        assert_eq!(slowest(&lines), Some(3));
        let without_summary = "Seq Scan on users (actual time=0.010..8.123 rows=2000 loops=1)\n  ->  Index Scan on orders (actual time=0.004..0.005 rows=1 loops=1)";
        assert_eq!(slowest(&build(without_summary)), Some(0));
    }

    #[test]
    fn render_shows_plan_and_title() {
        let lines = build(PLAN);
        let slow = slowest(&lines);
        let rendered = render_to_string(80, 8, |frame| {
            super::render(frame, frame.area(), &lines, slow, &Theme::default());
        });
        assert!(rendered.contains("explain"), "rendered:\n{rendered}");
        assert!(
            rendered.contains("Seq Scan on users"),
            "rendered:\n{rendered}"
        );
        assert!(rendered.contains("->  Index Scan"), "rendered:\n{rendered}");
    }

    #[test]
    fn plan_without_timing_has_no_slow_node() {
        let lines = build("Seq Scan on users (cost=0.00..34.00 rows=2000)");
        assert_eq!(slowest(&lines), None);
        assert_eq!(lines[0].time_ms, None);
    }

    #[test]
    fn scroll_shifts_visible_plan_lines() {
        let mut text = String::new();
        for index in 0..20 {
            text.push_str(&format!(
                "  ->  Node {index} (cost=0.00..1.00 rows=1 width=1)\n"
            ));
        }
        let lines = build(&text);
        let rendered = render_to_string(80, 6, |frame| {
            super::render_scrolled(frame, frame.area(), &lines, None, &Theme::default(), 10);
        });
        assert!(rendered.contains("explain 11:20"), "{rendered}");
        assert!(rendered.contains("Node 10"), "{rendered}");
        assert!(!rendered.contains("Node 0 "), "{rendered}");
    }

    #[test]
    fn render_clears_content_behind_popup() {
        let lines = build("Seq Scan on users  (cost=0.00..1.00 rows=1 width=4)");
        let rendered = render_to_string(40, 6, |frame| {
            frame.render_widget(ratatui::widgets::Paragraph::new("XXXX"), frame.area());
            super::render(frame, frame.area(), &lines, None, &Theme::default());
        });
        assert!(!rendered.contains("XXXX"), "{rendered}");
        assert!(rendered.contains("Seq Scan"), "{rendered}");
    }

    #[test]
    fn empty_plan() {
        assert!(build("").is_empty());
        assert!(build("\n\n").is_empty());
    }
}
