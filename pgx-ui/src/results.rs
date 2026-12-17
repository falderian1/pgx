use crate::theme::Theme;
use pgx_db::{grid, result::ResultSet};
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};
use unicode_width::UnicodeWidthChar;

#[derive(Debug, Clone)]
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
    pub null_text: String,
    /// `\pset border`: 0 none, 1 single (default), 2 double.
    pub border: u8,
}

impl Default for GridState {
    fn default() -> Self {
        Self {
            row: 0,
            col: 0,
            top: 0,
            widths: Vec::new(),
            sort: None,
            query: String::new(),
            expanded: false,
            frozen: false,
            inspecting: false,
            null_text: "null".into(),
            border: 1,
        }
    }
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
        let columns = visible_columns(
            &self.widths,
            self.col,
            self.frozen,
            usize::from(inner.width),
        );
        let mut offset = 0usize;
        let relative = (x - inner.x) as usize;
        for index in columns {
            let width = self.widths.get(index).copied().unwrap_or(14);
            if relative < offset + width + 1 {
                return Some((row, index));
            }
            offset += width + 1;
        }
        let last = self.widths.len().saturating_sub(1);
        Some((row, last))
    }

    pub fn border_at_point(&self, area: Rect, x: u16, y: u16) -> Option<usize> {
        let inner = inner_area(area);
        if y != inner.y {
            return None;
        }
        let relative = (x - inner.x) as usize;
        let columns = visible_columns(
            &self.widths,
            self.col,
            self.frozen,
            usize::from(inner.width),
        );
        let mut offset = 0;
        for index in columns {
            let width = self.widths.get(index).copied().unwrap_or(14);
            offset += width + 1;
            if relative.abs_diff(offset) <= 1 {
                return Some(index);
            }
        }
        None
    }
}

/// Column indices visible in a window of `available` cells, keeping the
/// active column in view and always pinning column 0 while frozen.
pub fn visible_columns(
    widths: &[usize],
    active_col: usize,
    frozen: bool,
    available: usize,
) -> Vec<usize> {
    let total = widths.len();
    if total == 0 {
        return Vec::new();
    }
    let cell_width = |index: usize| widths.get(index).copied().unwrap_or(14) + 1;
    let all_width: usize = (0..total).map(cell_width).sum();
    if all_width <= available {
        return (0..total).collect();
    }
    let floor = if frozen { 1 } else { 0 };
    if floor >= total {
        return vec![0];
    }
    let mut columns = Vec::new();
    let mut used = 0;
    if frozen {
        columns.push(0);
        used += cell_width(0);
    }
    if frozen && active_col == 0 {
        let mut next = floor;
        while next < total && used + cell_width(next) <= available {
            columns.push(next);
            used += cell_width(next);
            next += 1;
        }
        return columns;
    }
    let active = active_col.clamp(floor, total - 1);
    let mut start = active;
    let mut span = cell_width(active);
    while start > floor && used + span + cell_width(start - 1) <= available {
        start -= 1;
        span += cell_width(start);
    }
    for index in start..=active {
        columns.push(index);
    }
    used += span;
    let mut next = active + 1;
    while next < total && used + cell_width(next) <= available {
        columns.push(next);
        used += cell_width(next);
        next += 1;
    }
    columns
}

fn fit_cell(value: &str, width: usize) -> String {
    let display: usize = value.chars().map(|ch| ch.width().unwrap_or(0)).sum();
    if display <= width {
        return value.to_owned();
    }
    let mut out = String::new();
    let mut used = 0;
    let budget = width.saturating_sub(1);
    for ch in value.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w > budget {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('…');
    out
}

pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    sets: &[ResultSet],
    active: usize,
    state: &GridState,
    theme: &Theme,
    focused: bool,
) {
    let border = if focused {
        theme.accent()
    } else {
        theme.border()
    };
    let title = if sets.len() > 1 {
        format!("results {}/{} · [ ] switch", active + 1, sets.len())
    } else {
        "results".to_owned()
    };
    let (borders, border_type) = match state.border {
        0 => (Borders::NONE, ratatui::widgets::BorderType::Plain),
        2 => (Borders::ALL, ratatui::widgets::BorderType::Double),
        _ => (Borders::ALL, ratatui::widgets::BorderType::Plain),
    };
    let block = Block::default()
        .borders(borders)
        .border_type(border_type)
        .title(title)
        .border_style(Style::new().fg(border))
        .style(Style::new().fg(theme.foreground()));
    frame.render_widget(block, area);
    let inner = if state.border == 0 {
        area
    } else {
        inner_area(area)
    };

    let Some(set) = sets.get(active).or_else(|| sets.first()) else {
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
    let columns = visible_columns(&widths, state.col, state.frozen, usize::from(inner.width));
    let header = build_visible_line(
        &set.columns,
        &widths,
        &numeric,
        state,
        theme,
        true,
        None,
        &columns,
    );
    lines.push(header);
    for offset in 0..visible {
        let index = state.top + offset;
        let Some(row) = set.rows.get(index) else {
            break;
        };
        let values: Vec<String> = row
            .iter()
            .map(|value| value.clone().unwrap_or_else(|| state.null_text.clone()))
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
        lines.push(build_visible_line(
            &values, &widths, &numeric, state, theme, false, highlight, &columns,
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

const MAX_DISPLAY_BYTES: usize = 1_048_576;

/// Pretty-print a cell for popup/expanded display, capping absurdly large
/// values at 1 MB with a visible notice. The stored cell stays untouched for
/// copy and export.
fn display_cell(value: &str) -> String {
    if value.len() > MAX_DISPLAY_BYTES {
        let mut cut = MAX_DISPLAY_BYTES;
        while cut > 0 && !value.is_char_boundary(cut) {
            cut -= 1;
        }
        format!(
            "{}\n… value truncated for display ({} bytes; full value kept for copy/export)",
            &value[..cut],
            value.len()
        )
    } else {
        grid::pretty_cell(value)
    }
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
            .map(|text| display_cell(text))
            .unwrap_or_else(|| state.null_text.clone());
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
        .map(|text| display_cell(text))
        .unwrap_or_else(|| state.null_text.clone());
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

#[allow(clippy::too_many_arguments)]
fn build_visible_line(
    values: &[String],
    widths: &[usize],
    numeric: &[bool],
    state: &GridState,
    theme: &Theme,
    header: bool,
    highlight: Option<ratatui::style::Color>,
    columns: &[usize],
) -> Line<'static> {
    let mut spans = Vec::new();
    for &index in columns {
        let Some(value) = values.get(index) else {
            continue;
        };
        let width = widths.get(index).copied().unwrap_or(14);
        let is_numeric = !header && numeric.get(index).copied().unwrap_or(false);
        let text = fit_cell(value, width);
        let padded = if header || !is_numeric {
            format!("{text:<width$} ")
        } else {
            format!("{text:>width$} ")
        };
        let mut style = if header {
            Style::new().fg(theme.accent())
        } else if value == &state.null_text {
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
        spans.push(Span::styled(padded, style));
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
                0,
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
                0,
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
                0,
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
                0,
                &state,
                &Theme::default(),
                false,
            );
        });
        insta::assert_snapshot!(rendered);
    }

    #[test]
    fn visible_columns_scrolls_to_active_column() {
        let widths = vec![10; 8];
        let cols = super::visible_columns(&widths, 7, false, 40);
        assert!(cols.contains(&7));
        assert!(!cols.contains(&0));
        assert!(!cols.is_empty());
        // Frozen keeps column 0 pinned while scrolling to the active one.
        let frozen = super::visible_columns(&widths, 7, true, 40);
        assert_eq!(frozen.first(), Some(&0));
        assert!(frozen.contains(&7));
        // Everything fits: all columns returned.
        let tight = super::visible_columns(&[4, 4], 1, false, 80);
        assert_eq!(tight, vec![0, 1]);
    }

    #[test]
    fn wide_columns_do_not_hide_active_column() {
        let mut set = ResultSet::new("SELECT 8".into(), Duration::from_millis(1));
        set.columns = (1..=8).map(|i| format!("col_{i}")).collect();
        set.rows = vec![(1..=8).map(|i| Some(i.to_string())).collect()];
        let mut state = GridState::default();
        state.ensure_widths(8);
        state.col = 7;
        let rendered = render_to_string(60, 6, |frame| {
            render(
                frame,
                frame.area(),
                std::slice::from_ref(&set),
                0,
                &state,
                &Theme::default(),
                true,
            );
        });
        assert!(rendered.contains("col_8"), "rendered:\n{rendered}");
        assert!(!rendered.contains("col_1"), "rendered:\n{rendered}");
    }

    #[test]
    fn long_cells_are_truncated_with_ellipsis() {
        assert_eq!(super::fit_cell("short", 10), "short");
        assert_eq!(super::fit_cell("abcdefghijkl", 6), "abcde…");
        assert_eq!(super::fit_cell("漢字テスト漢字", 8), "漢字テ…");
    }

    #[test]
    fn cell_at_point_respects_horizontal_scroll() {
        let state = GridState {
            widths: vec![14; 8],
            col: 7,
            top: 0,
            ..GridState::default()
        };
        let area = ratatui::layout::Rect::new(0, 0, 42, 8);
        // Inner starts at x=1, y=1; row 0 is at y=2.
        let (_, col_first) = state.cell_at_point(area, 1, 2).expect("first visible cell");
        assert!(col_first > 0 && col_first < 7);
        let (_, col_last) = state.cell_at_point(area, 40, 2).expect("last visible cell");
        assert_eq!(col_last, 7);
    }

    #[test]
    fn multiple_result_sets_show_active_set_and_counter() {
        let first = sample();
        let mut second = sample();
        second.columns = vec!["second".into()];
        second.rows = vec![vec![Some("42".into())]];
        let mut state = GridState::default();
        state.ensure_widths(1);
        let sets = vec![first, second];
        let rendered = render_to_string(60, 8, |frame| {
            render(
                frame,
                frame.area(),
                &sets,
                1,
                &state,
                &Theme::default(),
                true,
            );
        });
        assert!(rendered.contains("results 2/2"), "rendered:\n{rendered}");
        assert!(rendered.contains("second"), "rendered:\n{rendered}");
        assert!(rendered.contains("42"), "rendered:\n{rendered}");
    }

    #[test]
    fn huge_cell_is_capped_for_display_only() {
        let huge = "x".repeat(1_048_577);
        let shown = super::display_cell(&huge);
        assert!(shown.contains("truncated for display"));
        assert!(shown.len() < huge.len() + 200);
        assert_eq!(super::display_cell("{\"a\":1}"), "{\n  \"a\": 1\n}");
    }

    #[test]
    fn custom_null_marker_renders_in_grid() {
        let set = sample();
        let mut state = GridState::default();
        state.ensure_widths(3);
        state.null_text = "∅".into();
        let rendered = render_to_string(60, 8, |frame| {
            render(
                frame,
                frame.area(),
                std::slice::from_ref(&set),
                0,
                &state,
                &Theme::default(),
                false,
            );
        });
        assert!(rendered.contains('∅'), "rendered:\n{rendered}");
    }

    #[test]
    fn pset_border_changes_grid_frame() {
        let set = sample();
        let mut state = GridState::default();
        state.ensure_widths(3);
        let plain = render_to_string(60, 8, |frame| {
            render(
                frame,
                frame.area(),
                std::slice::from_ref(&set),
                0,
                &state,
                &Theme::default(),
                false,
            );
        });
        assert!(plain.contains('┌'), "rendered:\n{plain}");
        state.border = 2;
        let double = render_to_string(60, 8, |frame| {
            render(
                frame,
                frame.area(),
                std::slice::from_ref(&set),
                0,
                &state,
                &Theme::default(),
                false,
            );
        });
        assert!(double.contains('╔'), "rendered:\n{double}");
        state.border = 0;
        let none = render_to_string(60, 8, |frame| {
            render(
                frame,
                frame.area(),
                std::slice::from_ref(&set),
                0,
                &state,
                &Theme::default(),
                false,
            );
        });
        assert!(!none.contains('┌'), "rendered:\n{none}");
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
                0,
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
