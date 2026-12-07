use crate::theme::Theme;
use pgx_db::{grid, result::ResultSet};
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};

#[derive(Debug, Clone, Default)]
pub struct GridState {
    pub row: usize,
    pub col: usize,
    pub top: usize,
    pub widths: Vec<usize>,
    pub sort: Option<(usize, bool)>,
    pub query: String,
    pub expanded: bool,
    pub frozen: bool,
    pub inspecting: bool,
}

impl GridState {
    pub fn ensure_widths(&mut self, columns: usize) {
        self.widths.resize(columns, 14);
    }

    pub fn clamp(&mut self, rows: usize, columns: usize, height: usize) {
        self.ensure_widths(columns);
        self.row = self.row.min(rows.saturating_sub(1));
        self.col = self.col.min(columns.saturating_sub(1));
        let visible = height.saturating_sub(2).max(1);
        if self.row < self.top {
            self.top = self.row;
        }
        if self.row >= self.top + visible {
            self.top = self.row - visible + 1;
        }
        self.top = self.top.min(rows.saturating_sub(visible));
    }

    pub fn cell_at_point(&self, area: Rect, x: u16, y: u16) -> Option<(usize, usize)> {
        let inner = inner_area(area);
        if y <= inner.y || x < inner.x || y >= inner.y + inner.height {
            return None;
        }
        let row = self.top + (y - inner.y - 1) as usize;
        let mut column = 0;
        let mut offset = 0usize;
        let relative = (x - inner.x) as usize;
        for (index, width) in self.widths.iter().enumerate() {
            if relative < offset + width + 1 {
                return Some((row, index));
            }
            offset += width + 1;
            column = index + 1;
        }
        Some((row, column.min(self.widths.len().saturating_sub(1))))
    }

    pub fn border_at_point(&self, area: Rect, x: u16, y: u16) -> Option<usize> {
        let inner = inner_area(area);
        if y != inner.y {
            return None;
        }
        let relative = (x - inner.x) as usize;
        let mut offset = 0;
        for (index, width) in self.widths.iter().enumerate() {
            offset += width + 1;
            if relative.abs_diff(offset) <= 1 {
                return Some(index);
            }
        }
        None
    }
}

pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    sets: &[ResultSet],
    state: &GridState,
    theme: &Theme,
    focused: bool,
) {
    let border = if focused {
        theme.accent()
    } else {
        theme.border()
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .title("results")
        .border_style(Style::new().fg(border))
        .style(Style::new().fg(theme.foreground()));
    frame.render_widget(block, area);
    let inner = inner_area(area);

    let Some(set) = sets.first() else {
        frame.render_widget(Paragraph::new("No results"), inner);
        return;
    };

    let mut widths = state.widths.clone();
    widths.resize(set.columns.len(), 14);
    let numeric: Vec<bool> = (0..set.columns.len())
        .map(|index| grid::numeric_column(&set.rows, index))
        .collect();
    let visible = inner.height.saturating_sub(1) as usize;

    if state.expanded {
        render_expanded(frame, inner, set, state, theme);
        return;
    }

    let mut lines = Vec::with_capacity(visible + 2);
    let header = build_line(&set.columns, &widths, &numeric, state, theme, true, None);
    lines.push(header);
    for offset in 0..visible {
        let index = state.top + offset;
        let Some(row) = set.rows.get(index) else {
            break;
        };
        let values: Vec<String> = row
            .iter()
            .map(|value| value.clone().unwrap_or_else(|| "null".into()))
            .collect();
        let highlight = if !state.query.is_empty()
            && values.iter().any(|value| {
                value
                    .to_ascii_lowercase()
                    .contains(&state.query.to_ascii_lowercase())
            }) {
            Some(theme.color("#E9B44C"))
        } else {
            None
        };
        lines.push(build_line(
            &values, &widths, &numeric, state, theme, false, highlight,
        ));
    }
    if set.truncated {
        lines.push(Line::from(Span::styled(
            " truncated — press space e to export all",
            Style::new().fg(theme.accent()),
        )));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

fn render_expanded(
    frame: &mut Frame<'_>,
    area: Rect,
    set: &ResultSet,
    state: &GridState,
    theme: &Theme,
) {
    let Some(row) = set.rows.get(state.row) else {
        frame.render_widget(Paragraph::new("No row"), area);
        return;
    };
    let mut lines = Vec::new();
    for (index, column) in set.columns.iter().enumerate() {
        let value = row
            .get(index)
            .and_then(|cell| cell.as_ref())
            .map(|text| grid::pretty_cell(text))
            .unwrap_or_else(|| "null".to_owned());
        lines.push(Line::from(vec![
            Span::styled(format!("{column:<12}"), Style::new().fg(theme.accent())),
            Span::styled(value, Style::new().fg(theme.foreground())),
        ]));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

pub fn render_inspector(
    frame: &mut Frame<'_>,
    area: Rect,
    set: &ResultSet,
    state: &GridState,
    theme: &Theme,
) {
    let value = set
        .rows
        .get(state.row)
        .and_then(|row| row.get(state.col))
        .and_then(|cell| cell.as_ref())
        .map(|text| grid::pretty_cell(text))
        .unwrap_or_else(|| "null".to_owned());
    let title = set
        .columns
        .get(state.col)
        .cloned()
        .unwrap_or_else(|| "cell".into());
    let widget = Paragraph::new(value).block(
        Block::default()
            .borders(Borders::ALL)
            .title(title)
            .border_style(Style::new().fg(theme.accent()))
            .style(Style::new().fg(theme.foreground())),
    );
    frame.render_widget(widget, area);
}

fn build_line(
    values: &[String],
    widths: &[usize],
    numeric: &[bool],
    state: &GridState,
    theme: &Theme,
    header: bool,
    highlight: Option<ratatui::style::Color>,
) -> Line<'static> {
    let mut spans = Vec::new();
    for (index, value) in values.iter().enumerate() {
        let width = widths.get(index).copied().unwrap_or(14);
        let is_numeric = !header && numeric.get(index).copied().unwrap_or(false);
        let text = if header || !is_numeric {
            format!("{value:<width$} ")
        } else {
            format!("{value:>width$} ")
        };
        let mut style = if header {
            Style::new().fg(theme.accent())
        } else if value == "null" {
            Style::new().fg(theme.color("#B08BD4"))
        } else {
            Style::new().fg(theme.foreground())
        };
        if let Some(color) = highlight {
            style = style.fg(color);
        }
        if !header && index == state.col {
            style = style.bg(theme.accent()).fg(theme.background());
        }
        spans.push(Span::styled(text, style));
        if state.frozen && index == 0 {
            spans.push(Span::styled("│", Style::new().fg(theme.muted())));
        }
    }
    Line::from(spans)
}

fn inner_area(area: Rect) -> Rect {
    Block::default().borders(Borders::ALL).inner(area)
}

#[cfg(test)]
mod tests {
    use super::{GridState, render, render_inspector};
    use crate::{testing::render_to_string, theme::Theme};
    use pgx_db::result::ResultSet;
    use std::time::{Duration, Instant};

    fn sample() -> ResultSet {
        let mut set = ResultSet::new("SELECT 3".into(), Duration::from_millis(18));
        set.columns = vec!["id".into(), "email".into(), "spend".into()];
        set.rows = vec![
            vec![
                Some("1042".into()),
                Some("ada@example.dev".into()),
                Some("1284.50".into()),
            ],
            vec![Some("1187".into()), None, Some("998.00".into())],
            vec![Some("1204".into()), Some("linus@example.dev".into()), None],
        ];
        set
    }

    #[test]
    fn normal_snapshot() {
        let mut state = GridState::default();
        state.ensure_widths(3);
        let rendered = render_to_string(60, 8, |frame| {
            render(
                frame,
                frame.area(),
                &[sample()],
                &state,
                &Theme::default(),
                false,
            );
        });
        insta::assert_snapshot!(rendered);
    }

    #[test]
    fn null_and_truncated_snapshot() {
        let mut set = sample();
        set.truncated = true;
        let mut state = GridState::default();
        state.ensure_widths(3);
        let rendered = render_to_string(60, 8, |frame| {
            render(
                frame,
                frame.area(),
                std::slice::from_ref(&set),
                &state,
                &Theme::default(),
                false,
            );
        });
        insta::assert_snapshot!(rendered);
    }

    #[test]
    fn expanded_and_inspector_snapshot() {
        let set = sample();
        let mut state = GridState::default();
        state.ensure_widths(3);
        state.expanded = true;
        let rendered = render_to_string(60, 8, |frame| {
            render(
                frame,
                frame.area(),
                std::slice::from_ref(&set),
                &state,
                &Theme::default(),
                false,
            );
        });
        insta::assert_snapshot!(rendered);

        state.expanded = false;
        state.inspecting = true;
        let rendered = render_to_string(40, 8, |frame| {
            render_inspector(frame, frame.area(), &set, &state, &Theme::default());
        });
        insta::assert_snapshot!(rendered);
    }

    #[test]
    fn search_sort_and_frozen_snapshots() {
        let set = sample();
        let mut state = GridState::default();
        state.ensure_widths(3);
        state.query = "ada".into();
        state.frozen = true;
        state.sort = Some((0, false));
        let rendered = render_to_string(60, 8, |frame| {
            render(
                frame,
                frame.area(),
                std::slice::from_ref(&set),
                &state,
                &Theme::default(),
                false,
            );
        });
        insta::assert_snapshot!(rendered);
    }

    #[test]
    fn renders_one_hundred_thousand_rows_without_walking_them() {
        let mut set = ResultSet::new("SELECT 100000".into(), Duration::from_millis(40));
        set.columns = vec!["id".into(), "value".into()];
        set.rows = (0..100_000)
            .map(|i| vec![Some(i.to_string()), Some(format!("row-{i}"))])
            .collect();
        let mut state = GridState::default();
        state.ensure_widths(2);
        state.top = 50_000;

        let started = Instant::now();
        let rendered = render_to_string(80, 24, |frame| {
            render(
                frame,
                frame.area(),
                std::slice::from_ref(&set),
                &state,
                &Theme::default(),
                false,
            );
        });
        let elapsed = started.elapsed();
        assert!(rendered.lines().count() <= 25);
        assert!(
            elapsed < Duration::from_millis(500),
            "render took {elapsed:?}"
        );
    }
}
