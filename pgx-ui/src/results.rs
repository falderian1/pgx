use crate::theme::Theme;
use pgx_db::{grid, result::ResultSet};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Debug, Clone)]
pub struct GridState {
    pub row: usize,
    pub col: usize,
    pub top: usize,
    pub widths: Vec<usize>,
    pub sort: Option<(usize, bool)>,
    pub zebra: bool,
    pub query: String,
    pub expanded: bool,
    pub frozen: bool,
    pub inspecting: bool,
    pub null_text: String,
    /// `\pset border`: 0 none, 1 single (default), 2 double.
    pub border: u8,
    /// Catalog detail lines render wrapped inside the results pane, not as a grid.
    pub detail_mode: bool,
}

impl Default for GridState {
    fn default() -> Self {
        Self {
            row: 0,
            col: 0,
            top: 0,
            widths: Vec::new(),
            sort: None,
            zebra: false,
            query: String::new(),
            expanded: false,
            frozen: false,
            inspecting: false,
            null_text: "null".into(),
            border: 1,
            detail_mode: false,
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
        let inner = grid_inner(area, self.border);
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
            let span = column_span(&self.widths, index, self.frozen);
            if relative < offset + span {
                return Some((row, index));
            }
            offset += span;
        }
        let last = self.widths.len().saturating_sub(1);
        Some((row, last))
    }

    pub fn border_at_point(&self, area: Rect, x: u16, y: u16) -> Option<usize> {
        let inner = grid_inner(area, self.border);
        if y != inner.y || x < inner.x || inner.width == 0 || x >= inner.x + inner.width {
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
            let span = column_span(&self.widths, index, self.frozen);
            let separator = offset + span - 1;
            if relative.abs_diff(separator) <= 1 {
                return Some(index);
            }
            offset += span;
        }
        None
    }
}

/// Cells occupied by one column, including its separator and the frozen divider.
fn column_span(widths: &[usize], index: usize, frozen: bool) -> usize {
    widths.get(index).copied().unwrap_or(14) + 1 + usize::from(frozen && index == 0)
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
    let cell_width = |index: usize| column_span(widths, index, frozen);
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

fn pad_cell(text: &str, width: usize, right_align: bool) -> String {
    let padding = width.saturating_sub(UnicodeWidthStr::width(text));
    let mut out = String::with_capacity(text.len() + padding + 1);
    if right_align {
        out.push_str(&" ".repeat(padding));
        out.push_str(text);
    } else {
        out.push_str(text);
        out.push_str(&" ".repeat(padding));
    }
    out.push(' ');
    out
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
    let title = if state.detail_mode {
        "detail".to_owned()
    } else if sets.len() > 1 {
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
        .style(Style::new().fg(theme.foreground()).bg(theme.background()));
    frame.render_widget(block, area);
    let inner = grid_inner(area, state.border);

    let Some(set) = sets.get(active).or_else(|| sets.first()) else {
        let lines = vec![
            Line::from(Span::styled("No results", Style::new().fg(theme.muted()))),
            Line::from(""),
            Line::from(Span::styled(
                "connect  :connect <url>",
                Style::new().fg(theme.foreground()),
            )),
            Line::from(Span::styled(
                "run      Alt-Enter / Space r",
                Style::new().fg(theme.foreground()),
            )),
            Line::from(Span::styled(
                "schema   Alt-5 / :schema",
                Style::new().fg(theme.foreground()),
            )),
            Line::from(Span::styled(
                "menu     Space   help ?",
                Style::new().fg(theme.muted()),
            )),
        ];
        frame.render_widget(Paragraph::new(lines), inner);
        return;
    };

    let mut widths = state.widths.clone();
    widths.resize(set.columns.len(), 14);
    if state.detail_mode {
        let lines: Vec<ratatui::text::Line> = set
            .rows
            .iter()
            .skip(state.top)
            .filter_map(|row| row.first().and_then(|cell| cell.as_deref()))
            .map(ratatui::text::Line::from)
            .collect();
        let paragraph = Paragraph::new(lines).wrap(ratatui::widgets::Wrap { trim: false });
        frame.render_widget(paragraph, inner);
        return;
    }
    if state.expanded {
        render_expanded(frame, inner, set, state, theme);
        return;
    }
    let notice_rows = usize::from(set.truncated);
    let visible = (inner.height as usize).saturating_sub(1 + notice_rows);
    let mut lines = Vec::with_capacity(visible + 2);
    let columns = visible_columns(&widths, state.col, state.frozen, usize::from(inner.width));
    // Only visible columns need numeric alignment; this is recomputed from
    // the current rows every frame so mutated result sets can never go stale.
    let mut numeric = vec![false; widths.len()];
    for &index in &columns {
        if index < set.columns.len() {
            numeric[index] = grid::numeric_column(&set.rows, index);
        }
    }
    let header = build_visible_line(
        &set.columns,
        &[],
        &widths,
        &numeric,
        state,
        theme,
        true,
        None,
        &columns,
        None,
    );
    lines.push(header);
    for offset in 0..visible {
        let index = state.top + offset;
        let Some(row) = set.rows.get(index) else {
            break;
        };
        let mut values = Vec::with_capacity(row.len());
        let mut nulls = Vec::with_capacity(row.len());
        for value in row {
            match value {
                Some(value) => {
                    values.push(value.clone());
                    nulls.push(false);
                }
                None => {
                    values.push(state.null_text.clone());
                    nulls.push(true);
                }
            }
        }
        let highlight = if !state.query.is_empty()
            && values.iter().any(|value| {
                value
                    .to_ascii_lowercase()
                    .contains(&state.query.to_ascii_lowercase())
            }) {
            Some(theme.highlight())
        } else {
            None
        };
        lines.push(build_visible_line(
            &values,
            &nulls,
            &widths,
            &numeric,
            state,
            theme,
            false,
            highlight,
            &columns,
            Some(index),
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
            Span::styled(format!("{column:<12}"), Style::new().fg(theme.keyword())),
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
            .style(Style::new().fg(theme.foreground()).bg(theme.background())),
    );
    frame.render_widget(widget, area);
}

#[allow(clippy::too_many_arguments)]
fn build_visible_line(
    values: &[String],
    nulls: &[bool],
    widths: &[usize],
    numeric: &[bool],
    state: &GridState,
    theme: &Theme,
    header: bool,
    highlight: Option<ratatui::style::Color>,
    columns: &[usize],
    row_index: Option<usize>,
) -> Line<'static> {
    let mut spans = Vec::new();
    for &index in columns {
        let Some(value) = values.get(index) else {
            continue;
        };
        let width = widths.get(index).copied().unwrap_or(14);
        let is_numeric = !header && numeric.get(index).copied().unwrap_or(false);
        let display_value = if header && state.sort.is_some_and(|(column, _)| column == index) {
            let arrow = if state.sort.is_some_and(|(_, desc)| desc) {
                "▼"
            } else {
                "▲"
            };
            format!("{value} {arrow}")
        } else {
            value.clone()
        };
        let text = fit_cell(&display_value, width);
        let padded = pad_cell(&text, width, !header && is_numeric);
        let mut style = if header {
            let mut style = Style::new()
                .fg(if index == state.col {
                    theme.accent()
                } else {
                    theme.foreground()
                })
                .add_modifier(Modifier::BOLD);
            if index == state.col {
                style = style.bg(theme.sidebar());
            }
            style
        } else if nulls.get(index).copied().unwrap_or(false) {
            Style::new().fg(theme.null_value())
        } else {
            Style::new().fg(theme.foreground())
        };
        if let Some(color) = highlight {
            style = style.fg(color);
        }
        if !header && index == state.col {
            style = style
                .bg(theme.accent())
                .fg(theme.on_accent())
                .add_modifier(Modifier::BOLD);
        } else if !header && row_index == Some(state.row) {
            style = style.bg(theme.border()).add_modifier(Modifier::BOLD);
        } else if !header && state.zebra && row_index.is_some_and(|row| row % 2 == 1) {
            style = style.bg(theme.sidebar());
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

fn grid_inner(area: Rect, border: u8) -> Rect {
    if border == 0 { area } else { inner_area(area) }
}

#[cfg(test)]
mod tests {
    use super::{GridState, render, render_inspector};
    use crate::{testing::render_to_string, theme::Theme};
    use pgx_db::result::ResultSet;
    use std::time::{Duration, Instant};
    use unicode_width::UnicodeWidthStr;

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

    #[test]
    fn cell_padding_uses_unicode_display_width() {
        assert_eq!(super::pad_cell("漢字", 6, false), "漢字   ");
        assert_eq!(super::pad_cell("漢字", 6, true), "  漢字 ");
        assert_eq!(
            UnicodeWidthStr::width(super::pad_cell("漢字", 6, false).as_str()),
            7
        );
        let mut set = ResultSet::new("SELECT 2".into(), Duration::from_millis(1));
        set.columns = vec!["名前".into(), "id".into()];
        set.rows = vec![vec![Some("漢字".into()), Some("42".into())]];
        let state = GridState {
            widths: vec![4, 4],
            ..GridState::default()
        };
        let backend = ratatui::backend::TestBackend::new(20, 4);
        let mut terminal = ratatui::Terminal::new(backend).expect("test backend");
        terminal
            .draw(|frame| {
                render(
                    frame,
                    frame.area(),
                    std::slice::from_ref(&set),
                    0,
                    &state,
                    &Theme::default(),
                    false,
                );
            })
            .expect("draw");
        let buffer = terminal.backend().buffer();
        // Inner starts at (1,1): column 0 occupies 5 cells (width 4 + separator),
        // so column 1 starts at x=6 on both the header and the data row.
        assert_eq!(buffer[(6, 1)].symbol(), "i");
        assert_eq!(buffer[(6, 2)].symbol(), " ");
        assert_eq!(buffer[(8, 2)].symbol(), "4");
        assert_eq!(buffer[(9, 2)].symbol(), "2");
    }

    #[test]
    fn frozen_divider_is_accounted_for_in_hit_testing() {
        let state = GridState {
            widths: vec![4, 4],
            frozen: true,
            ..GridState::default()
        };
        let area = ratatui::layout::Rect::new(0, 0, 30, 5);
        // Inner starts at x=1: col 0 at x=1..4, space at 5, divider at 6,
        // col 1 at x=7..10.
        assert_eq!(state.cell_at_point(area, 5, 2), Some((0, 0)));
        assert_eq!(state.cell_at_point(area, 6, 2), Some((0, 0)));
        assert_eq!(state.cell_at_point(area, 7, 2), Some((0, 1)));
        assert_eq!(state.border_at_point(area, 6, 1), Some(0));
        assert_eq!(state.border_at_point(area, 0, 1), None);
    }

    #[test]
    fn border_hit_test_outside_area_does_not_underflow() {
        let state = GridState {
            widths: vec![14; 3],
            ..GridState::default()
        };
        let area = ratatui::layout::Rect::new(0, 0, 40, 8);
        assert_eq!(state.border_at_point(area, 0, 1), None);
        assert_eq!(state.border_at_point(area, 100, 1), None);
        assert_eq!(state.border_at_point(area, 5, 0), None);
    }

    #[test]
    fn truncated_notice_visible_when_rows_fill_pane() {
        let mut set = ResultSet::new("SELECT many".into(), Duration::from_millis(1));
        set.columns = vec!["id".into()];
        set.rows = (0..20).map(|i| vec![Some(i.to_string())]).collect();
        set.truncated = true;
        let mut state = GridState::default();
        state.ensure_widths(1);
        let rendered = render_to_string(40, 6, |frame| {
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
        assert!(rendered.contains("truncated"), "rendered:\n{rendered}");
    }

    #[test]
    fn borderless_hit_testing_uses_full_area() {
        let state = GridState {
            widths: vec![4, 4],
            border: 0,
            ..GridState::default()
        };
        let area = ratatui::layout::Rect::new(0, 0, 30, 5);
        assert_eq!(state.cell_at_point(area, 0, 1), Some((0, 0)));
        assert_eq!(state.cell_at_point(area, 5, 1), Some((0, 1)));
        assert_eq!(state.border_at_point(area, 4, 0), Some(0));
    }

    #[test]
    fn null_style_is_based_on_option_not_marker_text() {
        let mut set = ResultSet::new("SELECT 2".into(), Duration::from_millis(1));
        set.columns = vec!["a".into(), "b".into()];
        set.rows = vec![
            vec![Some("null".into()), None],
            vec![None, Some("x".into())],
        ];
        let state = GridState {
            widths: vec![6, 6],
            col: 1,
            ..GridState::default()
        };
        let backend = ratatui::backend::TestBackend::new(20, 5);
        let mut terminal = ratatui::Terminal::new(backend).expect("test backend");
        terminal
            .draw(|frame| {
                render(
                    frame,
                    frame.area(),
                    std::slice::from_ref(&set),
                    0,
                    &state,
                    &Theme::default(),
                    false,
                );
            })
            .expect("draw");
        let buffer = terminal.backend().buffer();
        let theme = Theme::default();
        // Row 0 cell 0 is the literal string "null": normal foreground.
        assert_eq!(buffer[(1, 2)].symbol(), "n");
        assert_eq!(buffer[(1, 2)].fg, theme.foreground());
        // Row 1 cell 0 is SQL NULL: null color despite same marker text.
        assert_eq!(buffer[(1, 3)].symbol(), "n");
        assert_eq!(buffer[(1, 3)].fg, theme.null_value());
    }

    #[test]
    fn same_shaped_result_set_flips_numeric_alignment_without_staling() {
        let mut set = ResultSet::new("SELECT 2".into(), Duration::from_millis(1));
        set.columns = vec!["n".into()];
        set.rows = vec![vec![Some("1".into())], vec![Some("2".into())]];
        let state = GridState {
            widths: vec![6],
            ..GridState::default()
        };
        let render_once = |set: &ResultSet, state: &GridState| {
            let backend = ratatui::backend::TestBackend::new(16, 5);
            let mut terminal = ratatui::Terminal::new(backend).expect("test backend");
            terminal
                .draw(|frame| {
                    render(
                        frame,
                        frame.area(),
                        std::slice::from_ref(set),
                        0,
                        state,
                        &Theme::default(),
                        false,
                    );
                })
                .expect("draw");
            terminal.backend().buffer().clone()
        };
        let numeric = render_once(&set, &state);
        // Numeric column is right-aligned within width 6 starting at x=1:
        // "1" lands at x=6 (columns 1..=9? width=6 means x=6 is the digit).
        assert_eq!(numeric[(6, 2)].symbol(), "1");
        assert_eq!(numeric[(1, 2)].symbol(), " ");

        // Mutate values in place, keeping identical set/row shapes and pointers.
        set.rows[0][0] = Some("1".into());
        set.rows[1][0] = Some("x".into());
        let text = render_once(&set, &state);
        assert_eq!(text[(1, 2)].symbol(), "1");
        assert_eq!(text[(6, 2)].symbol(), " ");
        assert_eq!(text[(1, 3)].symbol(), "x");
    }
}
