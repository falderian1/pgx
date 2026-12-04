use crate::theme::Theme;
use pgx_db::result::ResultSet;
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};

/// Minimal results view for M3. M4 replaces this with the virtualized grid.
pub fn render(frame: &mut Frame<'_>, area: Rect, sets: &[ResultSet], theme: &Theme) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title("results")
        .border_style(Style::new().fg(theme.border()))
        .style(Style::new().fg(theme.foreground()));
    frame.render_widget(block, area);
    let inner = Block::default().borders(Borders::ALL).inner(area);

    let Some(set) = sets.first() else {
        frame.render_widget(Paragraph::new("No results"), inner);
        return;
    };

    let widths: Vec<usize> = set
        .columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            let cell_width = set
                .rows
                .iter()
                .filter_map(|row| row.get(index))
                .map(|value| value.as_ref().map_or(4, |text| text.chars().count()))
                .max()
                .unwrap_or(0);
            column.chars().count().max(cell_width).max(8)
        })
        .collect();

    let mut lines = Vec::new();
    lines.push(row_line(&set.columns, &widths, theme, true));
    for row in set
        .rows
        .iter()
        .take(inner.height.saturating_sub(1) as usize)
    {
        let values: Vec<String> = row
            .iter()
            .map(|value| value.clone().unwrap_or_else(|| "null".into()))
            .collect();
        lines.push(row_line(&values, &widths, theme, false));
    }
    if set.truncated {
        lines.push(Line::from(Span::styled(
            " truncated — press space e to export all",
            Style::new().fg(theme.accent()),
        )));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

fn row_line(values: &[String], widths: &[usize], theme: &Theme, header: bool) -> Line<'static> {
    let mut spans = Vec::new();
    for (index, value) in values.iter().enumerate() {
        let width = widths.get(index).copied().unwrap_or(8);
        let padded = format!("{value:<width$} ");
        let style = if header {
            Style::new().fg(theme.accent())
        } else if value == "null" {
            Style::new().fg(theme.color("#B08BD4"))
        } else {
            Style::new().fg(theme.foreground())
        };
        spans.push(Span::styled(padded, style));
    }
    Line::from(spans)
}
